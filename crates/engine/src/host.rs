//! Looks after up to three engines: the quick one, the strong one, and one with the human network.
//! Each starts when first needed and is started again if it stops, up to a limit.
use crate::assets::{About, Assets, EngineAsset, Included, Role, probe};
use crate::download::Cancel;
use crate::pace::{Judging, Pace, Paces};
use crate::process::{LARGEST, Launch, Process, Stage, Tune};
use crate::{Error, Result, analysis};
use serde::{Deserialize, Serialize};
use sidestone_core::types::Depth;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const MAX_CRASHES: usize = 3;
const CRASH_WINDOW: Duration = Duration::from_secs(600);
/// Running engines are looked after once in this time. The limits below count these looks and not
/// the clock, so that a computer that slept does not wake up to an engine that seems stuck.
const LOOK_AFTER: Duration = Duration::from_secs(5);
/// Looks without any answer, although one is due, before an engine counts as stuck: two minutes. A
/// long search tells how far it is all the time, so only one that is broken is quiet for so long.
const STUCK: u32 = 24;
/// Looks without a question before an engine is stopped: ten minutes. The two large ones take half a
/// gigabyte each, and are back in seconds.
const IDLE: u32 = 120;
/// The same for the human-like one when no game needs it: a minute.
const NO_GAME: u32 = 12;
/// No engine is made for a smaller board than this: nearly nobody plays there.
const SMALLEST: u8 = 9;
/// The light way asks for fewer visits first. With so few to begin with there is nothing to save.
const LEAST_VISITS: u32 = 10;

/// The engine part of the app's settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EngineSettings {
    /// The user's own KataGo, its configuration file and networks. None means what Sidestone installed.
    pub path: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub quick_network: Option<PathBuf>,
    pub strong_network: Option<PathBuf>,
    pub human_network: Option<PathBuf>,
    pub checked_visits: u32,
    /// How moves are checked.
    pub judging: Judging,
    /// Processor threads; 0 picks a number that leaves the computer usable.
    pub threads: usize,
}

impl Default for EngineSettings {
    fn default() -> Self {
        EngineSettings { path: None, config: None, quick_network: None, strong_network: None, human_network: None, checked_visits: 40, judging: Judging::Automatic, threads: 0 }
    }
}

impl EngineSettings {
    fn network(&self, role: Role) -> Option<&Path> {
        match role {
            Role::Quick => self.quick_network.as_deref(),
            Role::Strong => self.strong_network.as_deref(),
            Role::Human => self.human_network.as_deref(),
            Role::Engine => None,
        }
    }

    /// The visits of a check.
    pub fn visits(&self) -> u32 { self.checked_visits.clamp(2, 100_000) }

    fn threads(&self) -> usize {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        // One core stays free for the window.
        if self.threads == 0 { (cores - 1).clamp(1, 16) } else { self.threads.min(cores * 2) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineState { Missing, Starting, Tuning, Ready, Failed }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub state: EngineState,
    pub version: Option<String>,
    pub backend: Option<String>,
    pub message: Option<String>,
    pub assets: Vec<EngineAsset>,
    /// Whether moves can be judged at all: the strong network is there and runs.
    pub checked_available: bool,
    /// Whether an opponent of a chosen rank can play: the human network is there and runs.
    pub human_available: bool,
    /// How moves of the open game are checked now.
    pub judging: Pace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadState { Running, Done, Failed, Cancelled }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress { pub id: String, pub done: u64, pub total: Option<u64>, pub state: DownloadState, pub error: Option<String> }

/// Which running engine answers. The human network has its own: it takes three seconds and half a
/// gigabyte to load, and the graph of a game shouldn't wait for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Slot { Quick, Strong, Human }

impl From<Depth> for Slot {
    fn from(d: Depth) -> Self { match d { Depth::Quick => Slot::Quick, Depth::First | Depth::Checked => Slot::Strong } }
}

#[derive(Default)]
struct Seat { process: Option<Arc<Process>>, shape: Shape, crashes: Vec<Instant> }

/// What a running engine was started for, besides the settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Shape {
    /// Several positions side by side. Only the strong engine on a processor differs in this.
    light: bool,
    /// The number of the game it was started in.
    game: u64,
}

/// The board of the open game. An engine keeps to it, and one that is made for a larger board is
/// started again when another game is opened, but not in the middle of one.
#[derive(Debug, Clone, Copy)]
struct Table { size: u8, game: u64 }

/// What the interface may know about a seat, readable without waiting. `run` tells a stopped
/// engine's last words from the news of the one that replaced it.
#[derive(Default)]
struct News { run: u64, stage: Option<Stage>, failed: Option<String> }

pub(crate) struct Inner {
    data: PathBuf,
    assets: Assets,
    settings: Mutex<EngineSettings>,
    /// What the program said about itself, or why it does not run.
    about: Mutex<Option<(PathBuf, Result<About, String>)>>,
    seats: [tokio::sync::Mutex<Seat>; 3],
    news: Mutex<[News; 3]>,
    status: watch::Sender<EngineStatus>,
    /// One picture at a time, so that an older one is never told after a newer one.
    publishing: Mutex<()>,
    downloads: Mutex<HashMap<String, Cancel>>,
    table: Mutex<Table>,
    /// A game against a rank goes on.
    opponent: AtomicBool,
    paces: Mutex<Paces>,
    /// `LOOK_AFTER`, shorter in tests.
    look_after: Mutex<Duration>,
    pub(crate) desk: analysis::Desk,
}

/// The engine as the app sees it. Clones share everything; dropping the last one stops KataGo.
#[derive(Clone)]
pub struct Engine(pub(crate) Arc<Inner>);

impl Engine {
    /// Nothing starts until the first question. `app_data` is the app's own folder for its data.
    pub fn new(app_data: &Path, included: Included, settings: EngineSettings) -> Self {
        let assets = Assets::new(app_data, included);
        // Unless the person chose a file, which may be that very one.
        if settings.quick_network.is_none() { assets.tidy(); }
        let blank = EngineStatus { state: EngineState::Missing, version: None, backend: None, message: None, assets: vec![], checked_available: false, human_available: false, judging: Pace::default() };
        let inner = Inner {
            data: app_data.to_path_buf(), assets, settings: Mutex::new(settings), about: Mutex::default(), publishing: Mutex::default(), seats: Default::default(),
            news: Default::default(), status: watch::channel(blank).0, downloads: Mutex::default(), desk: Default::default(),
            table: Mutex::new(Table { size: LARGEST, game: 0 }), opponent: AtomicBool::new(false), paces: Mutex::new(Paces::open(app_data.join("engine").join("pace.json"))),
            look_after: Mutex::new(LOOK_AFTER),
        };
        inner.publish();
        Engine(Arc::new(inner))
    }

    /// Starts KataGo's "version" command if its version isn't known yet.
    pub async fn status(&self) -> EngineStatus {
        let _ = self.0.about().await;
        self.0.publish();
        self.0.status.borrow().clone()
    }

    /// Every change of state, for the `engine://status` event.
    pub fn watch(&self) -> watch::Receiver<EngineStatus> { self.0.status.subscribe() }

    pub fn has(&self, role: Role) -> bool { self.0.network(role).is_ok() }

    /// Whether the strong network is there and did not fail.
    pub(crate) fn strong_runs(&self) -> bool { self.has(Role::Strong) && self.0.news.lock().unwrap()[Slot::Strong as usize].failed.is_none() }

    pub fn checked_visits(&self) -> u32 { self.0.checked_visits() }

    /// How moves are checked now on the board of the open game.
    pub fn pace(&self) -> Pace { self.0.pace() }

    /// How many first looks go side by side: one for each thread, since four visits can't share more.
    pub fn side_by_side(&self) -> usize { self.0.settings.lock().unwrap().threads() }

    /// Tells which board is in front of the person, and whether a game against a rank goes on.
    pub fn open_board(&self, size: u8, opponent: bool) {
        self.0.set_table(size);
        self.expect_opponent(opponent);
        self.0.publish();
    }

    /// Whether the human-like network will be needed. If not, it soon makes room.
    pub fn expect_opponent(&self, yes: bool) { self.0.opponent.store(yes, Relaxed); }

    /// Loads the human-like network before the game starts, so that the first reply does not wait
    /// for it. Without a game it is stopped again after a moment.
    pub async fn prepare_opponent(&self, size: u8) -> Result<()> {
        self.0.process(Slot::Human, size).await.map(drop)
    }

    /// Stops the human-like network at once, unless a game needs it.
    pub async fn dismiss_opponent(&self) {
        let at = Slot::Human as usize;
        let mut seat = self.0.seats[at].lock().await;
        if self.0.opponent.load(Relaxed) { return }
        if let Some(p) = seat.process.take() {
            self.0.retire(at, &p).await;
            self.0.publish();
        }
    }

    /// For tests: looks after the engines more often.
    #[doc(hidden)]
    pub fn look_after_every(&self, time: Duration) { *self.0.look_after.lock().unwrap() = time; }

    /// For tests: the visits the strong network has made, and in how many searches.
    #[doc(hidden)]
    pub fn work(&self) -> (u64, u64) { (self.0.desk.visits.load(Relaxed), self.0.desk.searches.load(Relaxed)) }

    /// Takes new settings; the engines stop only if something they were started with changed.
    pub async fn configure(&self, settings: EngineSettings) {
        let old = std::mem::replace(&mut *self.0.settings.lock().unwrap(), settings.clone());
        let start = |s: EngineSettings| EngineSettings { checked_visits: 0, judging: Judging::Automatic, ..s };
        if start(old) != start(settings) { self.restart().await; } else { self.0.publish(); }
    }

    /// Stops the engines and forgets their failures. They start again with the next question.
    pub async fn restart(&self) {
        drop(self.stop().await);
        self.0.publish();
    }

    /// Stops the engines. None starts again while the caller keeps what this returns.
    async fn stop(&self) -> Vec<tokio::sync::MutexGuard<'_, Seat>> {
        *self.0.about.lock().unwrap() = None;
        let mut held = vec![];
        for (at, seat) in self.0.seats.iter().enumerate() {
            let mut seat = seat.lock().await;
            seat.crashes.clear();
            if let Some(p) = seat.process.take() { p.retire().await; }
            let mut news = self.0.news.lock().unwrap();
            news[at] = News { run: news[at].run + 1, stage: None, failed: None };
            held.push(seat);
        }
        held
    }

    /// Installs one item of the catalogue. `progress` gets every step, the last one included.
    pub async fn install(&self, id: &str, progress: impl Fn(DownloadProgress) + Send + Sync) -> Result<()> {
        let cancel = Cancel::default();
        {
            let mut running = self.0.downloads.lock().unwrap();
            if running.contains_key(id) { return Err(Error::Other("This is already being downloaded.".into())); }
            running.insert(id.into(), cancel.clone());
        }
        // Also runs when the caller drops this future half way.
        struct Done<'a>(&'a Inner, &'a str);
        impl Drop for Done<'_> { fn drop(&mut self) { self.0.downloads.lock().unwrap().remove(self.1); } }
        let _done = Done(&self.0, id);

        let total = self.0.assets.list().into_iter().find(|a| a.id == id).map(|a| a.bytes).filter(|b| *b > 0);
        let so_far = AtomicU64::new(0);
        let say = |state, error| progress(DownloadProgress { id: id.into(), done: so_far.load(Relaxed), total, state, error });
        let result = self.0.assets.install(id, &cancel, |n| { so_far.store(n, Relaxed); say(DownloadState::Running, None) }).await;
        match &result {
            Ok(()) => { self.restart().await; say(DownloadState::Done, None) }
            Err(Error::Cancelled) => say(DownloadState::Cancelled, None),
            Err(e) => say(DownloadState::Failed, Some(e.to_string())),
        }
        result
    }

    pub fn cancel_install(&self, id: &str) {
        if let Some(c) = self.0.downloads.lock().unwrap().get(id) { c.cancel(); }
    }

    pub async fn remove(&self, id: &str) -> Result<()> {
        if self.0.downloads.lock().unwrap().contains_key(id) { return Err(Error::Other("Stop the download first.".into())); }
        // Windows doesn't delete a program that is running.
        let stopped = self.stop().await;
        let result = self.0.assets.remove(id);
        drop(stopped);
        self.0.publish();
        result
    }
}

impl Inner {
    /// The network file for a role: the user's own, else the installed one.
    pub fn network(&self, role: Role) -> Result<PathBuf> {
        if let Some(own) = self.settings.lock().unwrap().network(role) {
            return if own.is_file() { Ok(own.into()) } else { Err(Error::Missing(format!("There is no network at {}. Choose it again in the settings.", own.display()))) };
        }
        self.assets.network(role).ok_or_else(|| Error::Missing(match role {
            Role::Strong => "Judging moves needs the strong network. Install it in the settings.",
            Role::Human => "Playing against a rank needs the human network. Install it in the settings.",
            _ => "The quick network isn't installed yet. Install it in the settings.",
        }.into()))
    }

    pub(crate) async fn about(&self) -> Result<About> {
        let program = self.assets.program(self.settings.lock().unwrap().path.as_deref())?;
        if let Some((exe, about)) = &*self.about.lock().unwrap() && *exe == program.exe { return about.clone().map_err(Error::Failed); }
        let about = probe(&program).await.map_err(|e| e.to_string());
        *self.about.lock().unwrap() = Some((program.exe, about.clone()));
        if about.is_err() { self.publish(); }
        about.map_err(Error::Failed)
    }

    pub(crate) fn checked_visits(&self) -> u32 { self.settings.lock().unwrap().visits() }

    pub(crate) fn pace(&self) -> Pace {
        let size = self.table.lock().unwrap().size;
        let pace = self.paced().map_or(Pace::default(), |what| self.paces.lock().unwrap().get(&what, size));
        let (chosen, visits) = { let s = self.settings.lock().unwrap(); (s.judging, s.checked_visits) };
        let light = match chosen { Judging::Automatic => pace.light, Judging::Thorough => false, Judging::Light => true };
        Pace { light: light && visits >= LEAST_VISITS, ..pace }
    }

    /// What the time of a check depends on, besides the board.
    fn paced(&self) -> Option<String> {
        let settings = self.settings.lock().unwrap().clone();
        let network = self.network(Role::Strong).ok()?;
        // Without asking the program what it is: the answer must be the same while it starts again.
        let exe = self.assets.program(settings.path.as_deref()).ok()?.exe;
        let bytes = std::fs::metadata(&exe).ok()?.len();
        let own = settings.config.as_ref().map(|c| c.display().to_string()).unwrap_or_default();
        Some(format!("{}|{bytes}|{own}|{}|{}|{}", exe.display(), network.file_name()?.display(), settings.checked_visits, settings.threads()))
    }

    /// Takes the time of one check at the normal visits.
    pub(crate) fn timed(&self, size: u8, time: Duration) {
        let Some(what) = self.paced() else { return };
        if self.paces.lock().unwrap().add(&what, size, time.as_secs_f64()) { self.publish(); }
    }

    fn set_table(&self, size: u8) {
        let mut table = self.table.lock().unwrap();
        *table = Table { size: size.clamp(2, LARGEST), game: table.game + 1 };
    }

    fn publish(&self) {
        let _one = self.publishing.lock().unwrap();
        let quick = self.network(Role::Quick);
        let program = self.assets.program(self.settings.lock().unwrap().path.as_deref());
        let about = self.about.lock().unwrap().clone().filter(|(exe, _)| program.as_ref().is_ok_and(|p| p.exe == *exe)).map(|(_, a)| a);
        let news = self.news.lock().unwrap();
        let failed = |slot: Slot| news[slot as usize].failed.clone();
        let find = |f: &dyn Fn(&News) -> Option<String>| news.iter().find_map(f);
        let (state, message) = if let Err(e) = program.and(quick) {
            (EngineState::Missing, Some(e.to_string()))
        } else if let Some(Err(m)) = &about {
            (EngineState::Failed, Some(m.clone()))
        } else if let Some(m) = failed(Slot::Quick) {
            (EngineState::Failed, Some(m))
        } else if let Some(m) = find(&|n| if let Some(Stage::Tuning(t)) = &n.stage { Some(t.clone()) } else { None }) {
            (EngineState::Tuning, Some(m))
        } else if news.iter().any(|n| n.stage == Some(Stage::Starting)) {
            (EngineState::Starting, None)
        } else {
            // One part that fails takes only its own work with it.
            let without = failed(Slot::Strong).map(|m| format!("Moves can't be judged, because the strong network does not run. {m}"));
            (EngineState::Ready, without.or_else(|| failed(Slot::Human).map(|m| format!("Only full strength can be played, because the human-like network does not run. {m}"))))
        };
        let runs = [Slot::Strong, Slot::Human].map(|s| failed(s).is_none());
        drop(news);
        let about = about.and_then(Result::ok);
        let new = EngineStatus {
            state, message, version: about.as_ref().map(|a| a.version.clone()), backend: about.map(|a| a.backend), assets: self.assets.list(),
            checked_available: runs[0] && self.network(Role::Strong).is_ok(), human_available: runs[1] && self.network(Role::Human).is_ok(),
            judging: self.pace(),
        };
        self.status.send_if_modified(|s| if *s != new { *s = new; true } else { false });
    }

    /// The running engine for a slot that can take a board of this size, started if need be.
    pub async fn process(self: &Arc<Self>, slot: Slot, size: u8) -> Result<Arc<Process>> {
        let at = slot as usize;
        let mut seat = self.seats[at].lock().await;
        let failed = self.news.lock().unwrap()[at].failed.clone();
        if let Some(why) = failed {
            // `follow` may have noted the failure and not told of it yet: the state must not lag behind the answer.
            self.publish();
            return Err(Error::Failed(why));
        }
        let cpu = self.about().await?.on_cpu();
        // The strong engine follows the way the open game is checked.
        let light = slot == Slot::Strong && cpu && self.pace().light;
        let table = *self.table.lock().unwrap();
        // Made for the board in use an engine is much faster on small ones, but only the processor
        // versions were measured, and the person's own configuration stays as it is. The human-like
        // one plays on one board; the others may be asked about another one in passing.
        let limited = cpu && self.settings.lock().unwrap().config.is_none();
        let board = if !limited { LARGEST } else if slot == Slot::Human { size.max(SMALLEST) } else { size.max(table.size).max(SMALLEST) };
        let kept = |shape: Shape| slot != Slot::Human && shape.game == table.game;
        let fits = |p: &Process, shape: Shape| p.board >= size && shape.light == light && (p.board <= board || kept(shape));
        if let Some(p) = seat.process.clone().filter(|p| p.is_retired() || !p.is_dead() && !fits(p, seat.shape)) {
            // On purpose, so nothing is wrong. Whoever still waits for it asks the new one.
            seat.process = None;
            self.retire(at, &p).await;
        }
        if let Some(p) = &seat.process {
            if !p.is_dead() { return Ok(p.clone()); }
            let end = p.stage.borrow().clone();
            seat.process = None;
            seat.crashes.retain(|t| t.elapsed() < CRASH_WINDOW);
            seat.crashes.push(Instant::now());
            match end {
                // It never got as far as answering: the same start would fail the same way.
                Stage::Dead { ready: false, why } => return Err(self.fail(at, why)),
                Stage::Dead { why, .. } if seat.crashes.len() > MAX_CRASHES => return Err(self.fail(at, format!("The engine keeps stopping. Restart it, or install another version. {why}"))),
                _ => tokio::time::sleep(Duration::from_millis(250 << (2 * seat.crashes.len() as u32))).await,
            }
        }
        let launch = self.launch(slot, cpu, light, limited.then_some(board))?;
        let process = Arc::new(Process::start(&launch).map_err(|e| self.fail(at, e.to_string()))?);
        (seat.process, seat.shape) = (Some(process.clone()), Shape { light, game: table.game });
        let run = {
            let mut news = self.news.lock().unwrap();
            news[at].run += 1;
            news[at].stage = Some(Stage::Starting);
            news[at].run
        };
        self.publish();
        tokio::spawn(follow(Arc::downgrade(self), at, run, process.stage.clone()));
        tokio::spawn(look_after(Arc::downgrade(self), slot, Arc::downgrade(&process)));
        Ok(process)
    }

    /// Stops an engine without a word: its end is no news, whatever it says about it.
    async fn retire(&self, at: usize, process: &Process) {
        {
            let mut news = self.news.lock().unwrap();
            (news[at].run, news[at].stage) = (news[at].run + 1, None);
        }
        process.retire().await;
    }

    fn fail(&self, at: usize, why: String) -> Error {
        self.news.lock().unwrap()[at].failed = Some(why.clone());
        self.publish();
        Error::Failed(why)
    }

    fn launch(&self, slot: Slot, cpu: bool, light: bool, board: Option<u8>) -> Result<Launch> {
        let settings = self.settings.lock().unwrap().clone();
        let program = self.assets.program(settings.path.as_deref())?;
        let model = self.network(if slot == Slot::Strong { Role::Strong } else { Role::Quick })?;
        let n = settings.threads();
        let tune = match (slot, cpu) {
            // Many positions side by side for the graph, one thread on each.
            (Slot::Quick, true) => Tune { searches: n, threads: 1, batch: 4, cache: 14, cpu: Some(n) },
            // First looks side by side. KataGo gives a search one thread for each eight visits, so one
            // at a time would leave the other cores idle. A check still gets every thread, and nothing
            // else runs beside it then.
            (Slot::Strong, true) if light => Tune { searches: n, threads: n.min(6), batch: 4, cache: 15, cpu: Some(n) },
            // One position at a time with every thread on it: the position on the board comes first.
            // More than six threads would spoil a search of forty visits.
            (Slot::Strong, true) => Tune { searches: 1, threads: n.min(6), batch: 4, cache: 15, cpu: Some(n) },
            (Slot::Human, true) => Tune { searches: 1, threads: n.min(4), batch: 4, cache: 14, cpu: Some(n) },
            (Slot::Human, false) => Tune { searches: 1, threads: 4, batch: 4, cache: 17, cpu: None },
            (Slot::Quick, false) => Tune { searches: 16, threads: 1, batch: 16, cache: 17, cpu: None },
            // Fewer threads were slower with Metal at forty visits: see docs/ENGINE-NOTES.md.
            (Slot::Strong, false) => Tune { searches: 4, threads: 4, batch: 16, cache: 17, cpu: None },
        };
        let (name, human) = match slot {
            Slot::Quick => ("quick", None),
            Slot::Strong => ("strong", None),
            Slot::Human => ("human", Some(self.network(Role::Human)?)),
        };
        Ok(Launch { program, config: settings.config, model, human, name, home: self.data.join("engine").join("home"), tune, board })
    }
}

/// Passes an engine's stages on to the interface for as long as it is the current one.
async fn follow(inner: Weak<Inner>, at: usize, run: u64, mut stage: watch::Receiver<Stage>) {
    loop {
        let now = stage.borrow_and_update().clone();
        let Some(inner) = inner.upgrade() else { return };
        {
            let mut news = inner.news.lock().unwrap();
            if news[at].run != run { return; }
            if let Stage::Dead { ready: false, why } = &now { news[at].failed = Some(why.clone()); }
            news[at].stage = Some(now);
        }
        inner.publish();
        drop(inner);
        if stage.changed().await.is_err() { return; }
    }
}

/// Stops an engine that nobody has asked for long, and ends one that does not answer any more.
async fn look_after(inner: Weak<Inner>, slot: Slot, process: Weak<Process>) {
    let (mut before, mut stuck, mut idle) = ((false, 0, 0), 0, 0);
    loop {
        let Some(every) = inner.upgrade().map(|i| *i.look_after.lock().unwrap()) else { return };
        tokio::time::sleep(every).await;
        let (Some(inner), Some(process)) = (inner.upgrade(), process.upgrade()) else { return };
        if process.is_dead() { return; }
        // Loading and tuning take the time they take.
        if !process.is_ready() { continue; }
        let now = process.signs();
        let (due, asked, answers) = now;
        stuck = if due && answers == before.2 { stuck + 1 } else { 0 };
        idle = if !due && !process.is_open() && asked == before.1 { idle + 1 } else { 0 };
        before = now;
        if stuck >= STUCK {
            process.give_up();
            return;
        }
        let limit = match slot {
            // Small, and the graph of the next game should be there at once.
            Slot::Quick => continue,
            Slot::Human if !inner.opponent.load(Relaxed) => NO_GAME,
            _ => IDLE,
        };
        if idle < limit { continue; }
        let mut seat = inner.seats[slot as usize].lock().await;
        // While the seat was busy, a question may have come after all.
        if process.is_open() || process.signs().1 != asked { continue; }
        if seat.process.as_ref().is_some_and(|p| Arc::ptr_eq(p, &process)) { seat.process = None; }
        inner.retire(slot as usize, &process).await;
        inner.publish();
        return;
    }
}
