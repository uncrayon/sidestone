//! Looks after up to three engines: the quick one, the strong one, and one with the human network.
//! Each starts when first needed and is started again if it stops, up to a limit.
use crate::assets::{About, Assets, EngineAsset, Included, Role, probe};
use crate::download::Cancel;
use crate::process::{Launch, Process, Stage, Tune};
use crate::{Error, Result, analysis};
use serde::{Deserialize, Serialize};
use sidestone_core::types::Depth;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const MAX_CRASHES: usize = 3;
const CRASH_WINDOW: Duration = Duration::from_secs(600);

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
    /// Processor threads; 0 picks a number that leaves the computer usable.
    pub threads: usize,
}

impl Default for EngineSettings {
    fn default() -> Self {
        EngineSettings { path: None, config: None, quick_network: None, strong_network: None, human_network: None, checked_visits: 40, threads: 0 }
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

    fn threads(&self) -> usize {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        // One core stays free for the window.
        if self.threads == 0 { (cores - 1).clamp(1, 16) } else { self.threads.min(cores * 2) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineState { Missing, Starting, Tuning, Ready, Failed }

/// `checked_available` and `human_available` are extra to `EngineStatus` in types.ts.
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
    fn from(d: Depth) -> Self { match d { Depth::Quick => Slot::Quick, Depth::Checked => Slot::Strong } }
}

#[derive(Default)]
struct Seat { process: Option<Arc<Process>>, crashes: Vec<Instant> }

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
        let blank = EngineStatus { state: EngineState::Missing, version: None, backend: None, message: None, assets: vec![], checked_available: false, human_available: false };
        let inner = Inner {
            data: app_data.to_path_buf(), assets, settings: Mutex::new(settings), about: Mutex::default(), publishing: Mutex::default(), seats: Default::default(),
            news: Default::default(), status: watch::channel(blank).0, downloads: Mutex::default(), desk: Default::default(),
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

    pub fn checked_visits(&self) -> u32 { self.0.settings.lock().unwrap().checked_visits.clamp(2, 100_000) }

    /// Takes new settings; the engines stop only if something they were started with changed.
    pub async fn configure(&self, settings: EngineSettings) {
        let old = std::mem::replace(&mut *self.0.settings.lock().unwrap(), settings.clone());
        if (EngineSettings { checked_visits: 0, ..old }) != (EngineSettings { checked_visits: 0, ..settings }) { self.restart().await; } else { self.0.publish(); }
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
            if let Some(p) = seat.process.take() { p.stop().await; }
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

    async fn about(&self) -> Result<About> {
        let program = self.assets.program(self.settings.lock().unwrap().path.as_deref())?;
        if let Some((exe, about)) = &*self.about.lock().unwrap() && *exe == program.exe { return about.clone().map_err(Error::Failed); }
        let about = probe(&program).await.map_err(|e| e.to_string());
        *self.about.lock().unwrap() = Some((program.exe, about.clone()));
        if about.is_err() { self.publish(); }
        about.map_err(Error::Failed)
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
        };
        self.status.send_if_modified(|s| if *s != new { *s = new; true } else { false });
    }

    /// The running engine for a slot, started if need be.
    pub async fn process(self: &Arc<Self>, slot: Slot) -> Result<Arc<Process>> {
        let at = slot as usize;
        let mut seat = self.seats[at].lock().await;
        let failed = self.news.lock().unwrap()[at].failed.clone();
        if let Some(why) = failed {
            // `follow` may have noted the failure and not told of it yet: the state must not lag behind the answer.
            self.publish();
            return Err(Error::Failed(why));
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
        let launch = self.launch(slot).await?;
        let process = Arc::new(Process::start(&launch).map_err(|e| self.fail(at, e.to_string()))?);
        seat.process = Some(process.clone());
        let run = {
            let mut news = self.news.lock().unwrap();
            news[at].run += 1;
            news[at].stage = Some(Stage::Starting);
            news[at].run
        };
        self.publish();
        tokio::spawn(follow(Arc::downgrade(self), at, run, process.stage.clone()));
        Ok(process)
    }

    fn fail(&self, at: usize, why: String) -> Error {
        self.news.lock().unwrap()[at].failed = Some(why.clone());
        self.publish();
        Error::Failed(why)
    }

    async fn launch(&self, slot: Slot) -> Result<Launch> {
        let settings = self.settings.lock().unwrap().clone();
        let program = self.assets.program(settings.path.as_deref())?;
        let model = self.network(if slot == Slot::Strong { Role::Strong } else { Role::Quick })?;
        let cpu = self.about().await?.on_cpu();
        let n = settings.threads();
        let tune = match (slot, cpu) {
            // Many positions side by side for the graph, one thread on each.
            (Slot::Quick, true) => Tune { searches: n, threads: 1, batch: 4, cpu: Some(n) },
            // One position at a time with every thread on it: the position on the board comes first.
            // More than six threads would spoil a search of forty visits.
            (Slot::Strong, true) => Tune { searches: 1, threads: n.min(6), batch: 4, cpu: Some(n) },
            (Slot::Human, true) => Tune { searches: 1, threads: n.min(4), batch: 4, cpu: Some(n) },
            (Slot::Human, false) => Tune { searches: 1, threads: 4, batch: 4, cpu: None },
            (Slot::Quick, false) => Tune { searches: 16, threads: 1, batch: 16, cpu: None },
            (Slot::Strong, false) => Tune { searches: 4, threads: 4, batch: 16, cpu: None },
        };
        let (name, human) = match slot {
            Slot::Quick => ("quick", None),
            Slot::Strong => ("strong", None),
            Slot::Human => ("human", Some(self.network(Role::Human)?)),
        };
        Ok(Launch { program, config: settings.config, model, human, name, home: self.data.join("engine").join("home"), tune })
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
