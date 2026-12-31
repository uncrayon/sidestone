//! The running app: the open game and the work around it. Commands change the game at once and
//! return; the engine, the opponent and the model answer later. Every late answer names the game
//! it was asked for (`generation`) and the node, so it can never land on another move.
//!
//! The game's lock is never held while waiting for anything.
use crate::game::{Able, AnswerStatus, Game, GameView, Job, Notebook, Player, ThreadEntry, compact, name};
use crate::host::{Evidence, Host};
use crate::settings::{Settings, Store};
use crate::update::{DOWNLOAD, Resume, Updates};
use serde::Deserialize;
use serde_json::{Value, json};
use sidestone_ai::{Ai, AnswerEvent, Cancel, Question, RecentMove, Turn};
use sidestone_core::coach::{CoachMode, Hint, HintStep, Review, better_move, hint};
use sidestone_core::sgf::{NodeId, Tree};
use sidestone_core::types::{Analysis, Color, Depth, GameInfo, MoveFacts, Note, Play, Rules, Source, SourceKind, Verdict};
use sidestone_engine::{Action, Ask, Engine, EngineState, Error, Included, Level, Priority, Role};
use sidestone_library::{Library, Sidecar, ogs::Ogs};
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{OnceCell, Semaphore, watch};

/// Changes that nobody asked for just now are gathered for this long before the interface hears of them.
const GATHER: Duration = Duration::from_millis(250);
/// Moves are written soon after they are played. Analyses alone can wait: they are large, and only cost time.
const SAVE_EVERY: Duration = Duration::from_secs(2);
const SAVE_ANALYSES_EVERY: Duration = Duration::from_secs(30);
/// How long a hint or an answer waits for the strong network before it takes what is there.
const CHECK_LIMIT: Duration = Duration::from_secs(12);
/// How the notice starts that a finished game still waits for its count.
const UNCOUNTED: &str = "It could not be counted yet.";
const MAX_QUESTION: usize = 4000;
/// Longer names fit nowhere on the screen.
const MAX_NAME: usize = 30;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewGame {
    pub size: u8,
    /// "black", "white" or "random".
    pub you: String,
    pub opponent_rank: String,
    pub handicap: u32,
    pub komi: f64,
    pub rules: Rules,
    pub coach: CoachMode,
    /// Set when two people play each other here. Then `you` and the rank count for nothing.
    #[serde(default)]
    pub names: Option<Names>,
}

/// What the two players typed, as they typed it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Names { pub black: String, pub white: String }

pub type Emit = Box<dyn Fn(&str, Value) + Send + Sync>;

pub struct App {
    emit: Emit,
    pub engine: Engine,
    pub ai: Ai,
    pub settings: Store,
    pub updates: Updates,
    library: OnceCell<Arc<Library>>,
    library_dir: PathBuf,
    ogs: OnceCell<Ogs>,
    pub downloads: Mutex<HashMap<String, Arc<AtomicBool>>>,
    game: Mutex<Option<Game>>,
    /// Counts up whenever there may be something new to do or to wait for.
    pulse: watch::Sender<u64>,
    /// Numbers for games, replies and revisions.
    count: AtomicU64,
    /// The engine failed. Nothing is asked until its state changes.
    down: AtomicBool,
    telling: AtomicBool,
    /// One note at a time goes to the model for better words.
    wording: Semaphore,
    /// The person was told that the game could not be saved, and it still can't.
    save_failed: AtomicBool,
    /// The window for a new game asks for an opponent of a rank.
    expecting: AtomicBool,
    opening: tokio::sync::Mutex<()>,
    saving: tokio::sync::Mutex<Option<Instant>>,
}

impl App {
    pub fn new(config_dir: &Path, data_dir: &Path, included: Included, emit: Emit) -> Arc<App> {
        Self::with_ai(config_dir, data_dir, included, emit, Ai::new(config_dir.to_path_buf()))
    }

    pub fn with_ai(config_dir: &Path, data_dir: &Path, included: Included, emit: Emit, ai: Ai) -> Arc<App> {
        let settings = Store::open(config_dir);
        Arc::new(App {
            emit,
            engine: Engine::new(data_dir, included, settings.get().engine),
            ai,
            settings,
            updates: Updates::open(config_dir, data_dir),
            library: OnceCell::new(),
            library_dir: data_dir.join("library"),
            ogs: OnceCell::new(),
            downloads: Mutex::default(),
            game: Mutex::new(None),
            pulse: watch::channel(0).0,
            count: AtomicU64::new(1),
            down: AtomicBool::new(false),
            telling: AtomicBool::new(false),
            wording: Semaphore::new(1),
            save_failed: AtomicBool::new(false),
            expecting: AtomicBool::new(false),
            opening: tokio::sync::Mutex::default(),
            saving: tokio::sync::Mutex::default(),
        })
    }

    /// The work that goes on for as long as the app runs.
    pub async fn run(self: Arc<Self>) {
        let app = self.clone();
        tokio::spawn(async move {
            // An index that has to be rebuilt takes a while: better now than at the first click.
            let _ = app.library().await;
        });
        tokio::join!(self.clone().follow_engine(), self.clone().look_for_updates(), self.save_now_and_then());
    }

    /// Asks once a day for a newer version. A failure is not worth a word: it tries again in an hour.
    async fn look_for_updates(self: Arc<Self>) {
        // The start has enough to do.
        tokio::time::sleep(Duration::from_secs(10)).await;
        loop {
            if self.settings.get().look_for_updates && self.updates.due() && !self.updating() && self.updates.look().await.is_ok() { self.tell_update() }
            tokio::time::sleep(Duration::from_secs(60 * 60)).await;
        }
    }

    /// News of yet another version would leave this download without a use.
    fn updating(&self) -> bool { self.downloads.lock().unwrap().contains_key(DOWNLOAD) }

    pub fn tell_update(&self) {
        self.tell("update://changed", json!(self.updates.status()));
    }

    /// Writes the open game down before the app restarts, and where it was.
    pub async fn before_update(&self) -> Result<(), String> {
        self.save(false).await.map_err(|e| format!("The open game could not be saved, so nothing was installed. {e}"))?;
        let game = self.game.lock().unwrap().as_ref().and_then(|g| Some(Resume { id: g.library_id.clone()?, node: g.saved_place() }));
        self.updates.remember(game);
        // On Windows the installer ends this program at once. The app of a model would go on alone, and
        // its way back to the board is this program too, so the file would be in use.
        self.stop_answer();
        for _ in 0..30 {
            if self.game.lock().unwrap().as_ref().is_none_or(|g| g.chat.is_none()) { break }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(())
    }

    /// The game that was open when the app restarted for an update.
    pub async fn resume(self: &Arc<Self>) -> Option<GameView> {
        let Resume { id, node } = self.updates.take_resume()?;
        let view = self.open_game(id).await.ok()?;
        Some(node.and_then(|n| self.goto(n).ok()).unwrap_or(view))
    }

    pub fn tell(&self, event: &str, payload: Value) {
        (self.emit)(event, payload);
    }

    pub async fn library(&self) -> Result<Arc<Library>, String> {
        let open = || {
            let dir = self.library_dir.clone();
            blocking(move || Library::open(&dir).map(Arc::new))
        };
        self.library.get_or_try_init(open).await.cloned()
    }

    pub async fn ogs(&self) -> Result<&Ogs, String> {
        self.ogs.get_or_try_init(|| async { Ogs::new() }).await
    }

    fn next(&self) -> u64 {
        self.count.fetch_add(1, Ordering::SeqCst)
    }

    fn wake(&self) {
        self.pulse.send_modify(|n| *n += 1);
    }

    /// Runs something on the game of this generation, if it is still the open one.
    pub fn with<T>(&self, generation: u64, run: impl FnOnce(&mut Game) -> T) -> Option<T> {
        self.game.lock().unwrap().as_mut().filter(|g| g.generation == generation).map(run)
    }

    /// Runs something on the open game.
    fn open<T>(&self, run: impl FnOnce(&mut Game) -> Result<T, String>) -> Result<T, String> {
        self.game.lock().unwrap().as_mut().map_or_else(|| Err("There is no open game. Start a new one first.".into()), run)
    }

    pub fn able(&self) -> Able {
        let status = self.engine.watch();
        let status = status.borrow();
        let quick = !self.down.load(Ordering::SeqCst) && !matches!(status.state, EngineState::Missing | EngineState::Failed);
        Able { quick, checked: quick && status.checked_available }
    }

    // --- Telling the interface -----------------------------------------------------------------

    pub fn current(&self) -> Option<GameView> {
        let settings = self.settings.get();
        // Counted while the game is locked, so that a higher number is always a newer picture.
        self.game.lock().unwrap().as_mut().map(|g| g.view(&settings, self.next()))
    }

    fn view(&self) -> Result<GameView, String> {
        self.current().ok_or_else(|| "There is no open game. Start a new one first.".into())
    }

    fn tell_now(&self) {
        if let Some(view) = self.current() {
            self.tell("game://changed", json!(view));
        }
    }

    fn tell_soon(self: &Arc<Self>) {
        if self.telling.swap(true, Ordering::SeqCst) { return }
        let app = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(GATHER).await;
            app.telling.store(false, Ordering::SeqCst);
            app.tell_now();
        });
    }

    // --- Opening and starting ------------------------------------------------------------------

    pub async fn new_game(self: &Arc<Self>, o: NewGame) -> Result<GameView, String> {
        let _turn = self.opening.lock().await;
        // The open game must be safe on the disk before it makes room for another.
        self.save(false).await.map_err(|e| format!("The open game could not be saved, so no new one was started. {e}"))?;
        // Two people need no engine to play. What it adds comes as soon as it is there.
        if o.names.is_none() { self.has_opponent(&o.opponent_rank).await? }
        let mut settings = self.settings.get();
        if settings.coach != o.coach {
            settings.coach = o.coach;
            settings = self.settings.set(settings)?;
        }
        let you = match o.you.as_str() {
            "black" => Color::Black,
            "white" => Color::White,
            _ if self.next().wrapping_add(now_nanos()).is_multiple_of(2) => Color::Black,
            _ => Color::White,
        };
        if !(-150.0..=150.0).contains(&o.komi) { return Err("That komi is not possible.".into()) }
        let (player, (black, black_rank), (white, white_rank)) = if let Some(names) = o.names {
            let of = |typed: &str, color| (clean_name(typed).unwrap_or_else(|| name(color).into()), String::new());
            (Player::two_people(), of(&names.black, Color::Black), of(&names.white, Color::White))
        } else {
            let their_rank = if o.opponent_rank == "max" { String::new() } else { o.opponent_rank.clone() };
            let (me, them) = (("You".to_string(), settings.level.clone()), ("Sidestone".to_string(), their_rank));
            let (black, white) = if you == Color::Black { (me, them) } else { (them, me) };
            (Player { you: Some(you), rank: o.opponent_rank }, black, white)
        };
        let stones = handicap_points(o.size, o.handicap)?;
        let info = GameInfo {
            black, white, black_rank, white_rank, date: sidestone_library::today(), rules: o.rules, komi: o.komi, size: o.size,
            handicap: stones.len() as u32, ..Default::default()
        };
        let mut tree = Tree::new(&info).map_err(|e| e.to_string())?;
        tree.set_start(&stones).map_err(|e| e.to_string())?;
        let game = Game::start(self.next(), tree, player, &settings);
        let two_people = game.two_people();
        self.close().await;
        self.take_in(game);
        if two_people { self.prepare_opponent(None) }
        self.view()
    }

    /// Whether the engine can play at this rank.
    async fn has_opponent(&self, rank: &str) -> Result<(), String> {
        let rank: Level = rank.parse().map_err(|e: Error| e.to_string())?;
        let status = self.engine.status().await;
        match status.state {
            EngineState::Missing => Err("There is no opponent yet: the engine is not installed. Install it in Settings, under Engine.".into()),
            EngineState::Failed => Err(format!("The engine does not run, so there is no opponent. {}", status.message.unwrap_or_default())),
            _ if rank != Level::Max && !status.human_available => Err(match status.message {
                Some(why) if self.engine.has(Role::Human) => why,
                _ => "Playing against a rank needs the human-like network. Install it in Settings, or choose full strength.".into(),
            }),
            _ => Ok(()),
        }
    }

    pub async fn open_game(self: &Arc<Self>, id: String) -> Result<GameView, String> {
        let _turn = self.opening.lock().await;
        if self.game.lock().unwrap().as_ref().is_some_and(|g| g.library_id.as_ref() == Some(&id)) {
            return self.view();
        }
        let library = self.library().await?;
        // First, so that a game that was just played and is opened again under its library id is whole.
        self.save(false).await?;
        let settings = self.settings.get();
        let generation = self.next();
        let game = blocking(move || {
            let tree = library.load(&id)?;
            let sidecar = library.sidecar(&id)?.unwrap_or_default();
            let notebook = serde_json::from_value::<Notebook>(sidecar.thread).unwrap_or_default();
            let analyses = serde_json::from_value::<HashMap<NodeId, Analysis>>(sidecar.analyses).unwrap_or_default();
            Game::restore(generation, id, tree, notebook, analyses, &settings)
        }).await?;
        self.close().await;
        self.take_in(game);
        self.view()
    }

    /// The window for a new game is open. The human-like network takes seconds to load, so it starts
    /// now, unless a game that goes on needs it as it is. Without a size it makes room at once: two
    /// people are going to play, and their computer may be a small one.
    pub fn prepare_opponent(self: &Arc<Self>, size: Option<u8>) {
        if self.game.lock().unwrap().as_ref().is_some_and(plays_a_rank) { return }
        let app = self.clone();
        self.expecting.store(size.is_some(), Ordering::SeqCst);
        tokio::spawn(async move {
            // If it fails, the game itself will say so.
            if let Some(size) = size { let _ = app.engine.prepare_opponent(size).await; }
            // The choice may have changed while it started.
            if !app.expecting.load(Ordering::SeqCst) { app.engine.dismiss_opponent().await }
        });
    }

    /// Ends the open game's work and writes it down.
    pub async fn close(&self) {
        if let Err(e) = self.save(false).await {
            eprintln!("The game could not be saved: {e}");
        }
        // Dropping the game ends its tasks, and with them the questions to the engine.
        let old = self.game.lock().unwrap().take();
        if let Some((_, cancel)) = old.and_then(|mut g| g.chat.take()) {
            cancel.cancel();
        }
        self.engine.expect_opponent(false);
    }

    fn take_in(self: &Arc<Self>, mut game: Game) {
        let generation = game.generation;
        self.engine.open_board(game.tree.size(), plays_a_rank(&game));
        game.check_lightly(self.engine.pace().light);
        *self.game.lock().unwrap() = Some(game);
        self.spawn(generation, self.clone().watch_the_board(generation));
        self.spawn(generation, self.clone().work_behind(generation, false));
        for _ in 1..self.engine.side_by_side() {
            self.spawn(generation, self.clone().work_behind(generation, true));
        }
        self.after_change(generation);
    }

    /// Starts work that ends when this game is closed.
    fn spawn(&self, generation: u64, work: impl Future<Output = ()> + Send + 'static) {
        let task = tokio::spawn(work);
        if self.with(generation, |g| g.tasks.add(task.abort_handle())).is_none() {
            task.abort();
        }
    }

    // --- What the person does ------------------------------------------------------------------

    pub fn play(self: &Arc<Self>, point: &str) -> Result<GameView, String> { self.play_after(point, None) }

    /// `last` is the newest move the person saw.
    pub fn play_after(self: &Arc<Self>, point: &str, last: Option<NodeId>) -> Result<GameView, String> {
        let generation = self.open(|g| g.nothing_since(last).and_then(|()| g.play(point)).map(|()| g.generation))?;
        self.after_change(generation);
        self.view()
    }

    pub fn undo(self: &Arc<Self>, wanted: Option<(NodeId, NodeId)>) -> Result<GameView, String> {
        let generation = self.open(|g| g.undo(wanted).map(|()| g.generation))?;
        self.after_change(generation);
        self.view()
    }

    pub fn resign(self: &Arc<Self>) -> Result<GameView, String> {
        let generation = self.open(|g| {
            if !g.live() { return Err("There is no game to resign.".into()) }
            // Of two people, the one whose turn it is gives up.
            let loser = g.you().unwrap_or_else(|| g.position(g.tip()).to_play());
            g.end(format!("{}+R", if loser == Color::Black { "W" } else { "B" }));
            Ok(g.generation)
        })?;
        self.after_change(generation);
        self.view()
    }

    pub fn goto(self: &Arc<Self>, node: NodeId) -> Result<GameView, String> {
        let generation = self.open(|g| g.go(node).map(|()| g.generation))?;
        self.after_change(generation);
        self.view()
    }

    pub fn step(self: &Arc<Self>, by: i64) -> Result<GameView, String> {
        let generation = self.open(|g| { g.step(by); Ok(g.generation) })?;
        self.after_change(generation);
        self.view()
    }

    pub fn main_line(self: &Arc<Self>) -> Result<GameView, String> {
        let generation = self.open(|g| { g.go_to_main_line(); Ok(g.generation) })?;
        self.after_change(generation);
        self.view()
    }

    pub fn sgf(&self) -> Result<String, String> {
        self.open(|g| Ok(g.tree.to_sgf()))
    }

    /// Without a side, the moves of both.
    pub async fn review(self: &Arc<Self>, side: Option<Color>) -> Result<Review, String> {
        let app = self.clone();
        // A long game takes a moment, and only its own thread should feel it.
        blocking(move || app.open(|g| Ok(g.review(side)))).await
    }

    /// What follows from any change of the game or of the place in it.
    fn after_change(self: &Arc<Self>, generation: u64) {
        let over = self.with(generation, |g| g.live() && g.both_passed()).unwrap_or(false);
        if over {
            let able = self.able().quick;
            self.with(generation, |g| {
                g.end(String::new());
                if !able {
                    let when = if g.two_people() { "It is counted as soon as the engine runs." } else { "It is counted as soon as the engine runs again." };
                    g.notice(g.tip(), "The game is over", format!("{UNCOUNTED} {when}"), vec![]);
                }
            });
        }
        self.count_if_due(generation);
        if let Some(goes_on) = self.with(generation, |g| plays_a_rank(g)) { self.engine.expect_opponent(goes_on) }
        let nodes = self.with(generation, |g| g.talked_about());
        self.comment(generation, nodes.unwrap_or_default());
        self.wake();
        self.ask_opponent(generation);
    }

    // --- The opponent --------------------------------------------------------------------------

    fn ask_opponent(self: &Arc<Self>, generation: u64) {
        let ticket = self.next();
        let asked = self.with(generation, |g| {
            let level = g.player.as_ref().filter(|_| g.needs_reply())?.rank.parse::<Level>().ok()?;
            let tip = g.tip();
            let line = g.engine_line(tip).ok()?;
            g.thinking = Some(ticket);
            Some((tip, line, level))
        });
        if let Some((tip, line, level)) = asked.flatten() {
            let app = self.clone();
            self.spawn(generation, async move {
                let choice = app.engine.choose(&line, &level).await;
                app.answer_move(generation, ticket, tip, choice.map(|c| c.action));
            });
        }
    }

    fn answer_move(self: &Arc<Self>, generation: u64, ticket: u64, tip: NodeId, action: Result<Action, Error>) {
        let done = self.with(generation, |g| {
            // The move it answers may have been taken back, or the game may be over.
            if g.thinking != Some(ticket) || g.tip() != tip || !g.live() { return false }
            g.thinking = None;
            let color = g.position(tip).to_play();
            let point = match action {
                Ok(Action::Resign) => {
                    g.end(format!("{}+R", if color == Color::Black { "W" } else { "B" }));
                    g.notice(tip, &format!("{} resigned", name(color)), "You won this game. Review it to see where it turned.".into(), vec![]);
                    return true;
                }
                Ok(Action::Pass) => "pass".to_string(),
                Ok(Action::Play(p)) => p,
                Err(Error::Cancelled) => return true,
                Err(e) => {
                    g.problem = Some(e.to_string());
                    return true;
                }
            };
            let passed = point == "pass";
            match g.append(tip, color, point) {
                Ok(node) => {
                    // The person may be looking at an earlier move: then the board stays there.
                    if g.current == tip { let _ = g.go(node); }
                    if passed && !g.both_passed() {
                        let text = "Your opponent sees nothing left to play for. If you agree, pass too and the game is counted. If not, play on.";
                        g.notice(node, &format!("{} passed", name(color)), text.into(), vec![]);
                    }
                }
                Err(e) => g.problem = Some(e),
            }
            true
        });
        if done == Some(true) {
            self.after_change(generation);
            self.tell_now();
        }
    }

    /// Also counts a game that ended while the engine was not there to do it.
    fn count_if_due(self: &Arc<Self>, generation: u64) {
        if self.able().quick && self.with(generation, |g| g.uncounted() && { g.counting = true; true }) == Some(true) {
            self.spawn(generation, self.clone().count_up(generation));
        }
    }

    /// Counts the game after two passes.
    async fn count_up(self: Arc<Self>, generation: u64) {
        let Some(line) = self.with(generation, |g| g.engine_line(g.tip())) else { return };
        let Ok(line) = line else { return };
        let counted = self.engine.final_score(&line).await;
        self.with(generation, |g| {
            let node = g.tip();
            g.counting = false;
            match counted {
                Ok(s) => {
                    g.unsay(node, UNCOUNTED);
                    g.set_result(s.result.clone());
                    let n = |v: f64| if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.1}") };
                    let mut text = format!("Black has {} points and White {}, komi included.", n(s.black), n(s.white));
                    if !s.dead.is_empty() {
                        text += &format!(" {} on the board counted as captured.", if s.dead.len() == 1 { "One dead stone".into() } else { format!("{} dead stones", s.dead.len()) });
                    }
                    if !s.settled {
                        text += " Some borders were still open, so take this as an estimate.";
                    }
                    g.notice(node, "The game is over", text, vec![Source { kind: SourceKind::Engine, label: "Counted by KataGo".into() }]);
                }
                Err(e) => {
                    g.unsay(node, UNCOUNTED);
                    g.notice(node, "The game is over", format!("{UNCOUNTED} {e}"), vec![]);
                }
            }
        });
        self.wake();
        self.tell_now();
    }

    // --- The engine ----------------------------------------------------------------------------

    /// Passes the engine's state on, and tries again when it changes.
    async fn follow_engine(self: Arc<Self>) {
        let mut status = self.engine.watch();
        loop {
            let now = status.borrow_and_update().clone();
            let changed = self.game.lock().unwrap().as_mut().is_some_and(|g| g.check_lightly(now.judging.light));
            if now.state != EngineState::Failed {
                self.revive();
            }
            if changed { self.tell_now() }
            self.tell("engine://status", json!(now));
            if status.changed().await.is_err() { return }
        }
    }

    /// After a failure: asks again what was left unanswered.
    pub fn revive(self: &Arc<Self>) {
        self.down.store(false, Ordering::SeqCst);
        self.wake();
        // Only here: an opponent that can't move must not be asked again by every other change.
        let open = self.game.lock().unwrap().as_mut().map(|g| { g.problem = None; g.generation });
        if let Some(generation) = open {
            self.ask_opponent(generation);
            self.count_if_due(generation);
        }
    }

    /// Keeps the position in front of the person analysed, and the move that led to it.
    async fn watch_the_board(self: Arc<Self>, generation: u64) {
        let mut pulse = self.pulse.subscribe();
        loop {
            pulse.borrow_and_update();
            let able = self.able();
            let Some(job) = self.with(generation, |g| {
                let job = g.next_in_front(able);
                g.busy = job.as_ref().map(|j| j.node);
                job
            }) else { return };
            match job {
                Some(job) => self.look(generation, job, true, &mut pulse).await,
                None if pulse.changed().await.is_err() => return,
                None => {}
            }
        }
    }

    /// Goes through the rest of the game while nothing else is asked. The light way has helpers, so
    /// that several short looks go side by side.
    async fn work_behind(self: Arc<Self>, generation: u64, helper: bool) {
        let mut pulse = self.pulse.subscribe();
        loop {
            pulse.borrow_and_update();
            let able = self.able();
            let Some(sweep) = self.with(generation, |g| (able.quick && !helper).then(|| g.sweep()).flatten()) else { return };
            if let Some((line, nodes)) = sweep {
                let took = self.engine.analyse_game(&line, Depth::Quick, Priority::Background, |turn, a| {
                    if let Some(&node) = nodes.get(turn) { self.learned(generation, node, a, false, None) }
                }).await;
                match took {
                    // One position it can't read must not keep the others back: they are asked one by one.
                    Err(Error::Position(_) | Error::Other(_)) | Ok(()) => {}
                    Err(Error::Cancelled) => continue,
                    Err(_) => {
                        self.failed(Depth::Quick);
                        continue;
                    }
                }
            }
            let Some(job) = self.with(generation, |g| g.next_behind(able, helper)) else { return };
            match job {
                Some(job) => {
                    let (node, first) = (job.node, job.depth == Depth::First);
                    self.look(generation, job, false, &mut pulse).await;
                    if first {
                        self.with(generation, |g| g.looking.remove(&node));
                        // The last one back lets the longer looks begin.
                        self.wake();
                    }
                }
                None if pulse.changed().await.is_err() => return,
                None => {}
            }
        }
    }

    /// Asks one question, and drops it as soon as nobody needs the answer.
    async fn look(self: &Arc<Self>, generation: u64, job: Job, in_front: bool, pulse: &mut watch::Receiver<u64>) {
        let priority = if in_front { Priority::Current } else { Priority::Background };
        // The number itself and not "as set": the answer is kept as one with these visits.
        let visits = (job.depth == Depth::Checked).then_some(job.asked);
        let answer = self.engine.analyse_with(&job.line, Ask { depth: job.depth, priority, visits }, |_| {});
        tokio::pin!(answer);
        let answer = loop {
            tokio::select! {
                r = &mut answer => break r,
                _ = pulse.changed() => {
                    let able = self.able();
                    if self.with(generation, |g| g.still_wanted(&job, in_front, able)) != Some(true) { return }
                }
            }
        };
        match answer {
            Ok(a) => self.learned(generation, job.node, a, in_front, Some(&job)),
            // Nothing to do with the engine's health: only this position is left out.
            Err(Error::Position(_) | Error::Other(_)) => {
                self.with(generation, |g| g.refuse(job.node));
            }
            Err(Error::Cancelled) => tokio::time::sleep(Duration::from_millis(100)).await,
            Err(_) => self.failed(job.depth),
        }
    }

    fn failed(self: &Arc<Self>, depth: Depth) {
        let status = self.engine.watch();
        // Without the strong network the quick one still draws the graph.
        let only_checks = depth != Depth::Quick && { let s = status.borrow(); s.state != EngineState::Failed && !s.checked_available };
        if !only_checks { self.down.store(true, Ordering::SeqCst) }
        let here = self.game.lock().unwrap().as_ref().map(|g| (g.generation, if g.two_people() { g.talked_about() } else { vec![g.current] }));
        // The coach stops waiting for a verdict and says what the board alone shows.
        if let Some((generation, nodes)) = here {
            self.comment(generation, nodes);
        }
        self.tell_soon();
    }

    fn learned(self: &Arc<Self>, generation: u64, node: NodeId, analysis: Analysis, in_front: bool, job: Option<&Job>) {
        let nodes = self.with(generation, |g| {
            let known = match job {
                Some(Job { visits: Some(asked), .. }) => g.learn_more(node, analysis, *asked),
                _ => g.learn(node, analysis, job.map_or(0, |j| j.asked)),
            };
            if !known { return vec![] }
            let mut nodes = g.next_moves(node);
            nodes.push(node);
            nodes
        });
        let Some(nodes) = nodes.filter(|n| !n.is_empty()) else { return };
        let spoke = self.comment(generation, nodes);
        self.wake();
        if in_front || spoke { self.tell_now() } else { self.tell_soon() }
    }

    // --- The coach -----------------------------------------------------------------------------

    /// Lets the coach speak about these moves, as far as it may. True when it did.
    fn comment(self: &Arc<Self>, generation: u64, nodes: Vec<NodeId>) -> bool {
        let settings = self.settings.get();
        let able = self.able();
        let said = self.with(generation, |g| {
            let before = g.entries.len();
            if settings.phase_notices { g.announce_phase() }
            let notes: Vec<_> = nodes.into_iter().filter_map(|n| g.comment(n, &settings, able)).collect();
            (g.entries.len() != before || !notes.is_empty(), notes)
        });
        let Some((spoke, notes)) = said else { return false };
        for (id, note, facts) in notes {
            // Every rewording costs a question: praise gets one only when the person wants to hear it.
            if facts.verdict >= Some(Verdict::Slack) || settings.coach == CoachMode::Guided {
                self.spawn(generation, self.clone().reword(generation, id, note, facts));
            }
        }
        spoke
    }

    async fn reword(self: Arc<Self>, generation: u64, id: String, note: Note, facts: MoveFacts) {
        let Ok(_turn) = self.wording.acquire().await else { return };
        // While this one waited, the person may have chosen another model, or none, or stepped on.
        let settings = self.settings.get();
        let Some(choice) = settings.model().filter(|_| settings.ai.explain_notes) else { return };
        let wanted = self.with(generation, |g| {
            let node = g.entries.iter().find(|e| e.body.id() == id).map(|e| e.node);
            node.is_some_and(|n| g.live() || g.near(n))
        });
        if wanted != Some(true) { return }
        // The points cost are in the verdict's mark; the title tells the model about them.
        let told = Note { title: verdict_text(&note, facts.loss), ..note.clone() };
        let new = self.ai.polish(&choice, &told, &facts, &settings.level, false).await;
        if new.text == note.text { return }
        // Its words go through the same check as an answer. One false sentence, and the coach's own stay.
        let holds = self.with(generation, |g| {
            let node = g.entries.iter().find(|e| e.body.id() == id)?.node;
            let mut evidence = Evidence::new(g.tree.size());
            evidence.last_move(&facts);
            evidence.text(&note.text);
            let checked = evidence.check(&new.text, &g.position(node), g.you());
            Some(checked.removed == 0 && !checked.unread)
        });
        if holds.flatten() != Some(true) { return }
        let changed = self.with(generation, |g| {
            let Some(ThreadEntry::Note { note, .. }) = g.entry(&id) else { return false };
            note.text = new.text;
            note.sources.push(Source { kind: SourceKind::Model, label: "Reworded".into() });
            true
        });
        if changed == Some(true) { self.tell_now() }
    }

    /// Waits a moment for the strong network's word on the position in front of the person. The
    /// board's own watcher is asking about it already.
    async fn settled(&self, generation: u64, node: NodeId) {
        let mut pulse = self.pulse.subscribe();
        let ready = async {
            loop {
                pulse.borrow_and_update();
                let able = self.able();
                let has = self.with(generation, |g| g.current != node || g.best(node).is_some_and(|a| a.depth == Depth::Checked || !able.checked));
                if has != Some(false) || !able.quick || pulse.changed().await.is_err() { return }
            }
        };
        let _ = tokio::time::timeout(CHECK_LIMIT, ready).await;
    }

    pub async fn hint(self: &Arc<Self>, step: HintStep) -> Result<Hint, String> {
        let (generation, node) = self.open(|g| Ok((g.generation, g.current)))?;
        self.settled(generation, node).await;
        self.with(generation, |g| {
            let facts = g.position_facts(node);
            let position = g.position(node);
            let you = g.you();
            hint(step, &position, g.best(node).map(|a| &**a), &facts, you)
        }).ok_or_else(|| "The game was closed.".into())
    }

    pub fn show_better(&self, move_number: u32) -> Result<Hint, String> {
        self.open(|g| {
            let line = g.line(g.current);
            let &node = line.get(move_number as usize).filter(|_| move_number > 0).ok_or("There is no such move.")?;
            let you = g.you();
            let better = g.facts_of(node).and_then(|f| better_move(&f, you)).ok_or("The engine has not checked this move yet. Try again in a moment.")?;
            g.shown.insert(node);
            Ok(better)
        })
    }

    // --- Questions -----------------------------------------------------------------------------

    pub fn ask(self: &Arc<Self>, text: String) -> Result<String, String> {
        let text: String = text.trim().chars().take(MAX_QUESTION).collect();
        if text.is_empty() { return Err("Type a question first.".into()) }
        let settings = self.settings.get();
        let choice = settings.model().ok_or("Choose a model first, in Settings under Models.")?;
        let model = self.ai.label(&choice);
        let cancel = Cancel::new();
        let (generation, id, node) = self.open(|g| {
            if g.chat.is_some() { return Err("The coach is still answering. Wait for it, or stop it first.".into()) }
            let node = g.current;
            g.say(node, false, |id, move_number| ThreadEntry::Question { id, move_number, text: text.clone() });
            let id = g.say(node, false, |id, move_number| ThreadEntry::Answer {
                id, move_number, text: String::new(), sources: vec![], model, status: AnswerStatus::Streaming, error: None, dropped: 0, unread: false,
            });
            g.chat = Some((id.clone(), cancel.clone()));
            Ok((g.generation, id, node))
        })?;
        let (app, entry) = (self.clone(), id.clone());
        self.spawn(generation, async move {
            // An answer that starts from a rough estimate would keep its mistakes.
            tokio::select! {
                () = app.settled(generation, node) => {}
                () = cancel.cancelled() => {}
            }
            let about = app.with(generation, |g| g.attached(node).then(|| (question_about(g, node, &text, &settings.level), g.position(node))));
            let Some(((question, evidence), position)) = about.flatten() else { return };
            let host = Arc::new(Host::new(app.clone(), generation, node, position, question.you, evidence));
            let mut on = |event| app.answered(generation, &entry, &host, event);
            app.ai.ask(&choice, &question, host.clone(), &cancel, &mut on).await;
        });
        self.tell_now();
        Ok(id)
    }

    pub fn stop_answer(&self) {
        if let Some((_, cancel)) = self.game.lock().unwrap().as_ref().and_then(|g| g.chat.as_ref()) { cancel.cancel() }
    }

    /// One step of an answer. Nothing a model wrote is shown before it was checked.
    fn answered(&self, generation: u64, id: &str, host: &Host, event: AnswerEvent) {
        let growing = match event {
            AnswerEvent::Text { text } => {
                let shown = host.check(&text, true).text;
                let changed = self.with(generation, |g| match g.entry(id) {
                    Some(ThreadEntry::Answer { text, .. }) if *text != shown => { *text = shown.clone(); true }
                    _ => false,
                });
                if changed == Some(true) { self.tell("chat://delta", json!({ "id": id, "text": shown })) }
                return;
            }
            AnswerEvent::ToolUse { .. } => return,
            end => end,
        };
        let checked = if let AnswerEvent::Done { text, .. } = &growing { Some(host.check(text, false)) } else { None };
        self.with(generation, |g| {
            if g.chat.as_ref().is_some_and(|c| c.0 == id) { g.chat = None }
            let Some(ThreadEntry::Answer { text, sources, model, status, error, dropped, unread, .. }) = g.entry(id) else { return };
            match growing {
                AnswerEvent::Done { model: by, .. } => {
                    let checked = checked.expect("made above");
                    *model = by;
                    (*dropped, *unread) = (checked.removed, checked.unread);
                    *text = checked.text.trim().to_string();
                    if text.is_empty() {
                        *status = AnswerStatus::Failed;
                        *error = Some("Nothing in this answer matched the board or the engine, so it is not shown. Ask in another way.".into());
                    } else {
                        *status = AnswerStatus::Done;
                        *sources = host.sources();
                    }
                }
                AnswerEvent::Failed { message } => (*status, *error) = (AnswerStatus::Failed, Some(message)),
                _ => *status = AnswerStatus::Stopped,
            }
        });
        self.tell_now();
    }

    // --- Settings ------------------------------------------------------------------------------

    pub async fn change_settings(self: &Arc<Self>, new: Settings) -> Result<Settings, String> {
        let old = self.settings.get();
        let new = self.settings.set(new)?;
        if let Some(g) = &mut *self.game.lock().unwrap() {
            g.configure(&new, new.level != old.level);
        }
        if new.engine != old.engine {
            self.engine.configure(new.engine.clone()).await;
            // Only now: from here on no answer by the network of before can come any more.
            if new.engine.strong_network != old.engine.strong_network && let Some(g) = &mut *self.game.lock().unwrap() { g.new_network() }
            self.revive();
        }
        let here = self.game.lock().unwrap().as_ref().map(|g| g.generation);
        if let Some(generation) = here {
            self.after_change(generation);
            self.tell_now();
        }
        Ok(new)
    }

    // --- Saving --------------------------------------------------------------------------------

    async fn save_now_and_then(self: Arc<Self>) {
        loop {
            tokio::time::sleep(SAVE_EVERY).await;
            let due = self.game.lock().unwrap().as_ref().map(|g| g.unsaved());
            let Some((moves, notes)) = due else { continue };
            let rested = self.saving.lock().await.is_none_or(|t| t.elapsed() >= SAVE_ANALYSES_EVERY);
            if moves || notes && rested {
                // Tried again next time; a full disk should not end a game.
                match self.save(false).await {
                    Ok(_) => self.save_failed.store(false, Ordering::SeqCst),
                    Err(e) if !self.save_failed.swap(true, Ordering::SeqCst) => self.tell("save://failed", json!(format!("The game could not be saved. {e}"))),
                    Err(_) => {}
                }
            }
        }
    }

    /// Writes the open game to the library. `asked` also keeps the moves tried in a record.
    pub async fn save(&self, asked: bool) -> Result<Option<String>, String> {
        let mut last = self.saving.lock().await;
        let plan = self.game.lock().unwrap().as_ref().and_then(|g| Some((g.generation, g.save_plan(asked)?)));
        let Some((generation, plan)) = plan else { return Ok(None) };
        let library = self.library().await?;
        let moves = plan.tree.is_some();
        let saved = blocking(move || {
            let id = match (&plan.tree, &plan.library_id) {
                (Some(tree), id) => library.save(id.as_deref(), tree)?,
                (None, Some(id)) => id.clone(),
                (None, None) => return Err("The game has nothing to save yet.".into()),
            };
            let analyses: HashMap<String, Value> = plan.analyses.iter().map(|(n, a)| (n.to_string(), compact(a))).collect();
            library.set_sidecar(&id, &Sidecar { thread: json!(plan.notebook), analyses: json!(analyses) })?;
            Ok(plan.done(id.clone())).map(|saved| (id, saved))
        }).await;
        // After a failure too, so that it is not tried again at once.
        *last = Some(Instant::now());
        let (id, saved) = saved?;
        let news = self.with(generation, |g| {
            let before = (g.library_id.is_some(), g.saved());
            g.was_saved(saved);
            before != (true, g.saved())
        });
        if moves { self.tell("library://changed", Value::Null) }
        if asked || news == Some(true) { self.tell_now() }
        Ok(Some(id))
    }

    pub async fn delete_games(&self, ids: Vec<String>) -> Result<(), String> {
        // No save may be half way, or it would bring the game back.
        let _saving = self.saving.lock().await;
        let library = self.library().await?;
        let gone = ids.clone();
        blocking(move || library.delete(&ids)).await?;
        if let Some(g) = self.game.lock().unwrap().as_mut().filter(|g| g.library_id.as_ref().is_some_and(|id| gone.contains(id))) {
            g.forget_file();
        }
        self.tell("library://changed", Value::Null);
        self.tell_now();
        Ok(())
    }
}

/// A game that needs the human-like network.
fn plays_a_rank(g: &Game) -> bool {
    g.live() && g.player.as_ref().is_some_and(|p| p.you.is_some() && p.rank != "max")
}

/// A typed name as one short line that shows what it holds, or none when nothing is left of it.
fn clean_name(typed: &str) -> Option<String> {
    // Marks that turn the direction of the text or take no room could make one name look like another.
    let hidden = |c: char| c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}');
    let seen: String = typed.chars().take(1000).map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|&c| !hidden(c)).collect();
    let line = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = line.chars().take(MAX_NAME).collect();
    Some(short.trim_end().to_string()).filter(|s| !s.is_empty())
}

/// Runs work that blocks away from the threads that serve the interface.
pub async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|_| "Something went wrong inside Sidestone. Try again.".to_string())?
}

fn now_nanos() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| u64::from(d.subsec_nanos()) / 1000)
}

fn verdict_text(note: &Note, loss: Option<f64>) -> String {
    let word = match note.verdict {
        Some(Verdict::Best) => "Best move",
        Some(Verdict::Good) => "Good move",
        Some(Verdict::Slack) => "Small loss",
        Some(Verdict::Mistake) => "Mistake",
        Some(Verdict::Blunder) => "Blunder",
        None => return note.title.clone(),
    };
    match loss.filter(|_| note.verdict >= Some(Verdict::Slack)) {
        Some(l) => format!("{}: {word}, {l:.0} points.", note.title),
        None => format!("{}: {word}.", note.title),
    }
}

/// The usual points for handicap stones, as src/lib/board.ts has them.
fn handicap_points(size: u8, count: u32) -> Result<Vec<Play>, String> {
    if count == 0 { return Ok(vec![]) }
    let most = if size >= 13 { 9 } else { 5 };
    if !matches!(size, 9 | 13 | 19) || !(2..=most).contains(&count) {
        return Err(format!("This board takes 2 to {most} handicap stones."));
    }
    let low = if size >= 13 { 3 } else { 2 };
    let (high, mid) = (size - 1 - low, size / 2);
    let mut spots = [(high, low), (low, high), (high, high), (low, low)][..count.min(4) as usize].to_vec();
    if count >= 6 { spots.extend([(low, mid), (high, mid)]) }
    if count >= 8 { spots.extend([(mid, high), (mid, low)]) }
    if count % 2 == 1 && count >= 5 { spots.push((mid, mid)) }
    Ok(spots.into_iter().map(|(x, y)| Play { color: Color::Black, point: sidestone_core::board::Point::new(x, y).gtp(size) }).collect())
}

/// Everything a model is told at once, and what an answer may therefore say.
fn question_about(g: &mut Game, node: NodeId, text: &str, level: &str) -> (Question, Evidence) {
    let position = g.position(node);
    let facts = g.position_facts(node);
    let line = g.line(node);
    let at = line.iter().position(|&n| n == node).unwrap_or(0);
    let last_move = if at > 0 { g.facts_of(node) } else { None };
    let mut evidence = Evidence::new(position.size());
    evidence.mention(text);
    evidence.position(&facts);
    if let Some(a) = g.best(node) { evidence.checked(a) }
    if let Some(m) = &last_move { evidence.last_move(m) }
    for pair in line[..=at].windows(2) { evidence.taken(&g.position(pair[0]), &g.position(pair[1])) }
    for p in position.points().filter(|&p| position.at(p).is_some()) {
        evidence.text(&p.gtp(position.size()));
    }
    let settings = Settings::default();
    let items = g.view(&settings, 0).line;
    let recent: Vec<RecentMove> = items.iter().take(at).map(|m| RecentMove { number: m.number, color: m.color, point: m.point.clone(), verdict: m.verdict, loss: m.loss }).collect();
    for m in &items { evidence.text(&m.point) }
    for m in &recent { evidence.passed(m) }
    let (mut notes, mut turns, mut asked) = (vec![], vec![], None);
    for e in g.entries.iter().filter(|e| line[..=at].contains(&e.node)) {
        match &e.body {
            ThreadEntry::Note { note, .. } => {
                let loss = items.get((note.move_number as usize).wrapping_sub(1)).and_then(|m| m.loss);
                evidence.text(&note.text);
                notes.push(Note { title: verdict_text(note, loss), ..note.clone() });
            }
            ThreadEntry::Question { text, .. } => asked = Some(text.clone()),
            ThreadEntry::Answer { text, status: AnswerStatus::Done, .. } => {
                if let Some(question) = asked.take() {
                    evidence.mention(&question);
                    turns.push(Turn { question, answer: text.clone() });
                }
            }
            ThreadEntry::Answer { .. } => {}
        }
    }
    let question = Question {
        text: text.into(),
        size: position.size(),
        board: position.board_string(),
        to_play: position.to_play(),
        you: g.you(),
        two_people: g.two_people(),
        over: g.ended,
        level: level.into(),
        move_number: at as u32,
        facts: Some(facts),
        last_move,
        moves: recent,
        notes,
        turns,
        hints_open: g.shown.contains(&node),
        // The names two people typed here stay on this computer.
        info: g.player.is_none().then(|| g.tree.info()),
    };
    (question, evidence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_name_becomes_one_short_honest_line() {
        for (typed, clean) in [
            ("  Anna   Maria ", Some("Anna Maria")),
            ("Li\u{202e}neB\nWei\u{0}", Some("LineB Wei")),
            ("王さん", Some("王さん")),
            (" \u{200b}\t\u{2066} ", None),
            ("", None),
        ] {
            assert_eq!(clean_name(typed).as_deref(), clean, "{typed:?}");
        }
        assert_eq!(clean_name(&"ab ".repeat(5000)).unwrap(), "ab ".repeat(10).trim_end());
        assert!(clean_name("](;B[aa]").is_some_and(|n| n == "](;B[aa]"), "the game file escapes these itself");
    }

    #[test]
    fn typed_names_never_reach_a_model_and_those_of_a_record_do() {
        let info = GameInfo { size: 9, komi: 6.5, black: "Annabel".into(), white: "Bertram".into(), ..Default::default() };
        let settings = Settings::default();
        let mut g = Game::start(1, Tree::new(&info).unwrap(), Player::two_people(), &settings);
        for p in ["A1", "J9", "pass"] { g.play(p).unwrap(); }
        for ended in [false, true] {
            if ended { g.end("B+R".into()) }
            let tip = g.tip();
            let (q, _) = question_about(&mut g, tip, "Who is ahead?", "10k");
            let told = json!(q).to_string();
            assert!(!told.contains("Annabel") && !told.contains("Bertram"), "{told}");
            assert_eq!((q.two_people, q.over, q.you, q.info), (true, ended, None, None));
        }
        let mut record = Game::restore(2, "g1".into(), g.tree.clone(), Notebook::default(), HashMap::new(), &settings).unwrap();
        let (q, _) = question_about(&mut record, 0, "Who is ahead?", "10k");
        assert!(!q.two_people && q.info.is_some_and(|i| i.black == "Annabel"));
    }
}
