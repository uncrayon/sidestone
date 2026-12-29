//! Asking about positions: one, a whole game, or a move somebody played.
use crate::assets::Role;
use crate::host::{Engine, Inner, Slot};
use crate::process::{Died, NextError, Process, Reply, Ticket};
use crate::{Error, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sidestone_core::types::{Analysis, Candidate, Color, Depth, Line, Play, Rules};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::{Semaphore, watch};

pub const QUICK_VISITS: u32 = 16;
/// For a first look by the strong network. It decides which moves are looked at again.
pub const FIRST_VISITS: u32 = 4;
/// About 4 KB each with its ownership map.
const CACHE_SIZE: usize = 4000;
/// How often one question may meet a dying engine before it gives up.
const TRIES: usize = 3;

/// Higher ones go first. Background work on the strong network is interrupted for the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority { Background, Hint, Current }

#[derive(Debug, Clone, Copy)]
pub struct Ask {
    pub depth: Depth,
    pub priority: Priority,
    /// None: 16 for Quick, 4 for First, the setting for Checked.
    pub visits: Option<u32>,
}

impl Ask {
    pub fn new(depth: Depth, priority: Priority) -> Self { Ask { depth, priority, visits: None } }
}

/// A move and what it cost, from two searches by the same network with the same visits.
#[derive(Debug, Clone, PartialEq)]
pub struct Judged {
    pub before: Analysis,
    pub after: Analysis,
    /// Points lost by the side that moved. Never negative.
    pub loss: f64,
}

/// What a move cost the side that played it, in points: the best move's score in the search before
/// it, against the score of the position after it.
///
/// Two searches with the same network and visits, not one. On 16 moves of a real game, at 40
/// visits against a reference of 400, this was off by 1.1 points on average. Comparing the two
/// positions' own scores was off by 1.2 (the first one is dragged down by the poor moves it tried).
/// Forcing the played move into the search before it was off by 1.3: that search spends its visits
/// on the move itself and sees less of the reply that punishes it. It would also cost a third
/// search, where the position after the move is needed anyway.
pub fn move_loss(before: &Analysis, after: &Analysis, played: &Play) -> f64 {
    let Some(best) = before.candidates.first() else { return 0.0 };
    // The engine's own choice loses nothing; any difference is the noise between two searches.
    if best.point.eq_ignore_ascii_case(&played.point) { return 0.0; }
    ((best.score - after.score) * played.color.sign()).max(0.0)
}

type Key = [u8; 32];

/// The answers so far, and the background searches that others may interrupt.
pub(crate) struct Desk {
    cache: Mutex<Cache>,
    background: Semaphore,
    interruptible: Mutex<Vec<Interruptible>>,
    traffic: watch::Sender<Traffic>,
    pub visits: AtomicU64,
    pub searches: AtomicU64,
}

/// The searches that go on for each engine, without the strong one's background work, and how many
/// have begun. A check is timed only when it had the computer to itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Traffic { open: [usize; 3], begun: u64 }

impl Traffic { fn all(&self) -> usize { self.open.iter().sum() } }

/// Counts a search for as long as it lives.
struct Passing<'a>(&'a Desk, Slot);

impl<'a> Passing<'a> {
    fn new(desk: &'a Desk, slot: Slot) -> Self {
        desk.traffic.send_modify(|t| { t.open[slot as usize] += 1; t.begun += 1; });
        Passing(desk, slot)
    }
}

impl Drop for Passing<'_> {
    fn drop(&mut self) { self.0.traffic.send_modify(|t| t.open[self.1 as usize] -= 1); }
}

struct Interruptible { process: Arc<Process>, id: String, stopped: Arc<AtomicBool> }

impl Default for Desk {
    fn default() -> Self {
        Desk { cache: Mutex::default(), background: Semaphore::new(1), interruptible: Mutex::default(), traffic: watch::channel(Traffic::default()).0, visits: AtomicU64::new(0), searches: AtomicU64::new(0) }
    }
}

#[derive(Default)]
struct Cache { answers: HashMap<Key, (u64, Analysis)>, clock: u64 }

impl Cache {
    fn get(&mut self, key: &Key) -> Option<Analysis> {
        self.clock += 1;
        let (used, a) = self.answers.get_mut(key)?;
        *used = self.clock;
        Some(a.clone())
    }

    fn put(&mut self, key: Key, a: Analysis) {
        self.clock += 1;
        self.answers.insert(key, (self.clock, a));
        if self.answers.len() > CACHE_SIZE {
            let mut ages: Vec<u64> = self.answers.values().map(|v| v.0).collect();
            let (_, middle, _) = ages.select_nth_unstable(CACHE_SIZE / 4);
            let middle = *middle;
            self.answers.retain(|_, v| v.0 > middle);
        }
    }
}

impl Engine {
    /// Asks about the position at the end of a line. Dropping the future cancels the work.
    ///
    /// `Checked` fails with `Error::Missing` when the strong network isn't installed: a quick
    /// answer never stands in for it.
    pub async fn analyse(&self, line: &Line, depth: Depth, priority: Priority) -> Result<Analysis> {
        self.analyse_with(line, Ask::new(depth, priority), |_| {}).await
    }

    /// As `analyse`, with `partial` getting the search so far twice a second. Those have fewer
    /// visits than asked for: show them, but rest no verdict on them.
    pub async fn analyse_with(&self, line: &Line, ask: Ask, partial: impl Fn(Analysis) + Send + Sync) -> Result<Analysis> {
        let (network, visits, slot) = self.plan(ask)?;
        let key = key(line, line.moves.len(), &network, visits);
        if let Some(a) = self.0.desk.cache.lock().unwrap().get(&key) { return Ok(a); }
        let mut query = query(line, visits, ask)?;
        query["reportDuringSearchEvery"] = json!(0.5);
        let read = |r: &Reply| to_analysis(r, line.to_play, ask.depth, &network);
        let reply = self.0.search(slot, query, ask.priority, |r| if let Some(a) = read(r) { partial(a) }).await?;
        // The network was changed while this ran, and the new one may have answered under the old name.
        if self.plan(ask)?.0 != network { return Err(Error::Cancelled); }
        let a = read(&reply).ok_or_else(no_answer)?;
        self.0.desk.cache.lock().unwrap().put(key, a.clone());
        Ok(a)
    }

    /// An answer that is already known, without asking the engine.
    pub fn known(&self, line: &Line, depth: Depth) -> Option<Analysis> {
        let (network, visits, _) = self.plan(Ask::new(depth, Priority::Current)).ok()?;
        self.0.desk.cache.lock().unwrap().get(&key(line, line.moves.len(), &network, visits))
    }

    /// Asks about every position of a game, from before the first move (0) to after the last.
    /// `each` gets them as they are ready, in no fixed order. Dropping the future cancels the rest.
    pub async fn analyse_game(&self, line: &Line, depth: Depth, priority: Priority, each: impl Fn(usize, Analysis) + Send + Sync) -> Result<()> {
        let ask = Ask::new(depth, priority);
        let (network, visits, slot) = self.plan(ask)?;
        let mut together = vec![];
        let mut alone = vec![];
        for turn in 0..=line.moves.len() {
            let known = self.0.desk.cache.lock().unwrap().get(&key(line, turn, &network, visits));
            match known {
                Some(a) => each(turn, a),
                // After two moves in a row by one side KataGo would think the wrong side is to move.
                None if depth == Depth::Quick && follows_on(line, turn) => together.push(turn),
                None => alone.push(turn),
            }
        }
        if !together.is_empty() {
            self.0.together(slot, line, visits, ask, together, |turn, reply| {
                if let Some(a) = to_analysis(reply, to_play(line, turn), depth, &network) {
                    self.0.desk.cache.lock().unwrap().put(key(line, turn, &network, visits), a.clone());
                    each(turn, a);
                }
            }).await?;
        }
        // One by one, so that a question about the position on the board can go in between.
        for turn in alone {
            each(turn, self.analyse_with(&cut(line, turn), ask, |_| {}).await?);
        }
        Ok(())
    }

    /// What the last move of a line cost, by the strong network.
    pub async fn judge(&self, line: &Line, priority: Priority) -> Result<Judged> {
        let played = line.moves.last().ok_or_else(|| Error::Position("no move was played yet".into()))?;
        let before = self.analyse(&cut(line, line.moves.len() - 1), Depth::Checked, priority).await?;
        let after = self.analyse(line, Depth::Checked, priority).await?;
        let loss = move_loss(&before, &after, played);
        Ok(Judged { before, after, loss })
    }

    fn plan(&self, ask: Ask) -> Result<(String, u32, Slot)> {
        let (role, visits) = match ask.depth { Depth::Quick => (Role::Quick, QUICK_VISITS), Depth::First => (Role::Strong, FIRST_VISITS), Depth::Checked => (Role::Strong, self.checked_visits()) };
        let file = self.0.network(role)?;
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let name = [".bin.gz", ".txt.gz", ".gz"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(&name).to_string();
        Ok((name, ask.visits.unwrap_or(visits).max(1), ask.depth.into()))
    }
}

fn no_answer() -> Error { Error::Other("The engine gave no answer for this position.".into()) }

impl Inner {
    /// Runs one search to its end, on a new engine if this one dies.
    pub async fn search(self: &Arc<Self>, slot: Slot, mut query: Value, priority: Priority, partial: impl Fn(&Reply) + Send + Sync) -> Result<Reply> {
        query["priority"] = json!(priority as i32);
        // Even where nobody watches it grow: an engine that says nothing for long counts as stuck.
        if query["reportDuringSearchEvery"].is_null() { query["reportDuringSearchEvery"] = json!(2.0); }
        let wanted = query["maxVisits"].as_u64().unwrap_or(0);
        let size = query["boardXSize"].as_u64().unwrap_or(0) as u8;
        let background = slot == Slot::Strong && priority == Priority::Background;
        // One at a time, so that at most one search is in the way of the position on the board. First
        // looks are so short that the game may ask for several.
        let _turn = if background && wanted > FIRST_VISITS.into() { Some(self.desk.background.acquire().await.map_err(|_| Error::Cancelled)?) } else { None };
        let _passing = (!background).then(|| Passing::new(&self.desk, slot));
        let mut deaths = 0;
        let mut again = false;
        loop {
            // Side by side, a background search would take its share from the board all the time.
            if background && self.pace().light { self.desk.free().await; }
            let process = self.process(slot, size).await?;
            // Only a whole check at the normal visits, on an engine that runs, with nothing beside it.
            let normal = slot == Slot::Strong && !again && process.is_ready() && wanted == u64::from(self.checked_visits());
            let clock = normal.then(|| (Instant::now(), *self.desk.traffic.borrow())).filter(|(_, t)| t.all() == usize::from(!background));
            again = true;
            let stopped = Arc::new(AtomicBool::new(false));
            let mut ticket = match process.ask(query.clone(), 1) {
                Ok(t) => t,
                Err(Died) => { count_death(&process, &mut deaths)?; continue }
            };
            let _open = background.then(|| Open::new(&self.desk, process.clone(), &ticket, stopped.clone()));
            if slot == Slot::Strong && !background { self.desk.interrupt(); }
            match finish(&mut ticket, &partial).await {
                // Cut short to let another question through: the engine remembers most of the work.
                Ok(r) if stopped.load(Ordering::SeqCst) && (r.no_results || visits(&r) < wanted) => continue,
                Ok(r) => {
                    if slot == Slot::Strong {
                        self.desk.visits.fetch_add(visits(&r), Ordering::Relaxed);
                        self.desk.searches.fetch_add(1, Ordering::Relaxed);
                    }
                    if let Some((from, traffic)) = clock && self.desk.traffic.borrow().begun == traffic.begun && wanted == u64::from(self.checked_visits()) { self.timed(size, from.elapsed()); }
                    return Ok(r);
                }
                Err(NextError::Rejected(why)) => return Err(Error::Position(why)),
                Err(NextError::Died) => count_death(&process, &mut deaths)?,
            }
        }
    }

    /// Many positions of one game in one query.
    async fn together(self: &Arc<Self>, slot: Slot, line: &Line, visits: u32, ask: Ask, mut turns: Vec<usize>, each: impl Fn(usize, &Reply) + Send + Sync) -> Result<()> {
        let mut deaths = 0;
        let _passing = Passing::new(&self.desk, slot);
        while !turns.is_empty() {
            let mut q = query(&cut(line, turns.iter().copied().max().unwrap_or(0)), visits, ask)?;
            q["analyzeTurns"] = json!(turns);
            q["priority"] = json!(ask.priority as i32);
            // As in `search`: the first position may be long in coming on a slow computer.
            q["reportDuringSearchEvery"] = json!(2.0);
            let process = self.process(slot, line.size).await?;
            let Ok(mut ticket) = process.ask(q, turns.len()) else { count_death(&process, &mut deaths)?; continue };
            loop {
                match ticket.next().await {
                    None => return Ok(()),
                    Some(Ok(r)) if r.is_during_search => {}
                    Some(Ok(r)) => {
                        turns.retain(|t| *t != r.turn_number);
                        each(r.turn_number, &r);
                    }
                    Some(Err(NextError::Rejected(why))) => return Err(Error::Position(why)),
                    Some(Err(NextError::Died)) => { count_death(&process, &mut deaths)?; break }
                }
            }
        }
        Ok(())
    }
}

fn count_death(process: &Process, deaths: &mut usize) -> Result<()> {
    // Stopped on purpose while the question was on its way: the next one takes it.
    if process.is_retired() { return Ok(()); }
    *deaths += 1;
    if *deaths < TRIES { Ok(()) } else { Err(Error::Failed("The engine stopped while it was thinking. Restart it in the settings.".into())) }
}

fn visits(r: &Reply) -> u64 { r.root_info.as_ref().map_or(0, |i| i.visits as u64) }

async fn finish(ticket: &mut Ticket, partial: &(impl Fn(&Reply) + Send + Sync)) -> Result<Reply, NextError> {
    loop {
        match ticket.next().await {
            Some(Ok(r)) if r.is_during_search => partial(&r),
            Some(Ok(r)) => return Ok(r),
            Some(Err(e)) => return Err(e),
            None => return Err(NextError::Died),
        }
    }
}

/// Marks the background search as open to interruption for as long as it runs.
struct Open<'a>(&'a Desk, String);

impl<'a> Open<'a> {
    fn new(desk: &'a Desk, process: Arc<Process>, ticket: &Ticket, stopped: Arc<AtomicBool>) -> Self {
        desk.interruptible.lock().unwrap().push(Interruptible { process, id: ticket.id.clone(), stopped });
        Open(desk, ticket.id.clone())
    }
}

impl Drop for Open<'_> {
    fn drop(&mut self) { self.0.interruptible.lock().unwrap().retain(|i| i.id != self.1); }
}

impl Desk {
    /// Waits until nobody asks the strong network about the board.
    async fn free(&self) {
        let _ = self.traffic.subscribe().wait_for(|t| t.open[Slot::Strong as usize] == 0).await;
    }

    fn interrupt(&self) {
        for open in &*self.interruptible.lock().unwrap() {
            open.stopped.store(true, Ordering::SeqCst);
            open.process.hurry(&open.id);
        }
    }
}

/// The first `turn` moves of a line.
pub(crate) fn cut(line: &Line, turn: usize) -> Line {
    Line { moves: line.moves[..turn].to_vec(), to_play: to_play(line, turn), ..line.clone() }
}

fn to_play(line: &Line, turn: usize) -> Color { line.moves.get(turn).map_or(line.to_play, |m| m.color) }

/// Whether KataGo's own idea of who is to move at this turn is right.
fn follows_on(line: &Line, turn: usize) -> bool { turn == 0 || line.moves[turn - 1].color != to_play(line, turn) }

fn komi(k: f64) -> f64 { if k.is_finite() { (k.clamp(-400.0, 400.0) * 2.0).round() / 2.0 } else { 0.0 } }

fn letter(c: Color) -> &'static str { match c { Color::Black => "B", Color::White => "W" } }

fn pairs(plays: &[Play]) -> Vec<(&'static str, &str)> { plays.iter().map(|p| (letter(p.color), p.point.as_str())).collect() }

fn rules(r: Rules) -> &'static str {
    match r {
        Rules::Japanese => "japanese",
        Rules::Korean => "korean",
        Rules::Chinese => "chinese",
        Rules::Aga => "aga",
        Rules::NewZealand => "new-zealand",
        Rules::TrompTaylor => "tromp-taylor",
    }
}

/// The position part of every query.
pub(crate) fn position(line: &Line) -> Result<Value> {
    if !(2..=19).contains(&line.size) { return Err(Error::Position(format!("it reads boards from 2x2 to 19x19, and this one is {0}x{0}", line.size))); }
    let mut moves = pairs(&line.moves);
    // KataGo takes the other side to be next after a move. A pass puts that right.
    if !follows_on(line, line.moves.len()) { moves.push((letter(line.to_play.other()), "pass")); }
    Ok(json!({
        "moves": moves,
        "initialStones": pairs(&line.setup),
        "initialPlayer": letter(to_play(line, 0)),
        "rules": rules(line.rules),
        "komi": komi(line.komi),
        "boardXSize": line.size,
        "boardYSize": line.size,
    }))
}

fn query(line: &Line, visits: u32, ask: Ask) -> Result<Value> {
    let mut q = position(line)?;
    q["maxVisits"] = json!(visits);
    q["includeOwnership"] = json!(true);
    if ask.depth == Depth::Checked { q["includeOwnershipStdev"] = json!(true); }
    q["analysisPVLen"] = json!(14);
    Ok(q)
}

fn key(line: &Line, turn: usize, network: &str, visits: u32) -> Key {
    let mut h = Sha256::new();
    h.update(format!("{network}|{visits}|{}|{:?}|{}|{:?}|", line.size, line.rules, komi(line.komi), to_play(line, turn)));
    for (part, plays) in [("s", &line.setup[..]), ("m", &line.moves[..turn])] {
        h.update(part);
        for p in plays { h.update(letter(p.color)); h.update(&p.point); h.update(";"); }
    }
    h.finalize().into()
}

fn to_analysis(r: &Reply, to_play: Color, depth: Depth, network: &str) -> Option<Analysis> {
    let root = r.root_info.as_ref()?;
    let mut infos: Vec<_> = r.move_infos.iter().collect();
    infos.sort_by_key(|m| m.order);
    let best = infos.first().map_or(root.score_lead, |m| m.score_lead);
    Some(Analysis {
        depth,
        network: network.into(),
        visits: root.visits,
        winrate: root.winrate,
        score: root.score_lead,
        score_stdev: root.score_stdev,
        candidates: infos.iter().map(|m| Candidate {
            point: m.r#move.clone(),
            visits: m.visits,
            winrate: m.winrate,
            score: m.score_lead,
            loss: ((best - m.score_lead) * to_play.sign()).max(0.0),
            pv: m.pv.clone(),
        }).collect(),
        ownership: r.ownership.clone(),
        ownership_stdev: r.ownership_stdev.clone(),
    })
}
