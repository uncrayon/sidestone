//! One running KataGo, spoken to in single lines of JSON.
use crate::assets::Program;
use crate::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Notify, mpsc, watch};

/// Lines of the engine's log kept in memory, to explain a failure. Nothing is written to disk.
const LOG_LINES: usize = 60;
/// The largest board KataGo reads.
pub(crate) const LARGEST: u8 = 19;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stage { Starting, Tuning(String), Ready, Dead { ready: bool, why: String } }

/// A line from the engine. Every field may be missing: errors, warnings and answers share this shape.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Reply {
    pub id: String,
    pub error: Option<String>,
    pub warning: Option<String>,
    pub field: Option<String>,
    pub is_during_search: bool,
    pub no_results: bool,
    pub turn_number: usize,
    pub move_infos: Vec<MoveInfo>,
    pub root_info: Option<RootInfo>,
    pub ownership: Vec<f32>,
    pub ownership_stdev: Vec<f32>,
    pub human_policy: Vec<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct MoveInfo { pub r#move: String, pub order: u32, pub visits: u32, pub winrate: f64, pub score_lead: f64, pub pv: Vec<String> }

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct RootInfo { pub visits: u32, pub winrate: f64, pub score_lead: f64, pub score_stdev: f64 }

pub(crate) struct Launch {
    pub program: Program,
    /// The user's own configuration file, or None for ours.
    pub config: Option<PathBuf>,
    pub model: PathBuf,
    pub human: Option<PathBuf>,
    pub name: &'static str,
    /// A folder of ours for the configuration and the tuning results.
    pub home: PathBuf,
    pub tune: Tune,
    /// The largest board it can be asked about. Set, it is a good deal faster on small ones.
    pub board: Option<u8>,
}

/// How work is spread. `searches` positions at a time, `threads` search threads on each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tune { pub searches: usize, pub threads: usize, pub batch: usize, pub cache: u32, pub cpu: Option<usize> }

impl Launch {
    fn settings(&self) -> Vec<(&'static str, String)> {
        let t = self.tune;
        let mut all = vec![
            // The one setting everything else rests on: scores, winrates and ownership are Black's.
            ("reportAnalysisWinratesAs", "BLACK".to_string()),
            ("logToStderr", "true".into()),
            ("numAnalysisThreads", t.searches.to_string()),
            ("numSearchThreadsPerAnalysisThread", t.threads.to_string()),
            ("nnMaxBatchSize", t.batch.to_string()),
            ("nnCacheSizePowerOfTwo", t.cache.to_string()),
            ("nnMutexPoolSizePowerOfTwo", "13".into()),
            ("maxVisits", "40".into()),
        ];
        if let Some(n) = t.cpu { all.push(("numEigenThreadsPerModel", n.to_string())); }
        if let Some(n) = self.board { all.extend([("maxBoardXSizeForNNBuffer", n.to_string()), ("maxBoardYSizeForNNBuffer", n.to_string())]); }
        all
    }

    fn command(&self) -> Result<Command> {
        let saving = |e: std::io::Error| Error::Failed(format!("Couldn't write the engine's settings: {e}"));
        std::fs::create_dir_all(&self.home).map_err(saving)?;
        let mut cmd = command(&self.program);
        cmd.arg("analysis").arg("-quit-without-waiting").arg("-model").arg(&self.model);
        if let Some(human) = &self.human { cmd.arg("-human-model").arg(human); }
        if let Some(own) = &self.config {
            cmd.arg("-config").arg(own).arg("-override-config").arg("reportAnalysisWinratesAs=BLACK,logToStderr=true");
        } else {
            let mut text: String = self.settings().iter().map(|(k, v)| format!("{k} = {v}\n")).collect();
            text += &format!("homeDataDir = {}\n", quoted(&self.home)?);
            let file = self.home.join(format!("{}.cfg", self.name));
            std::fs::write(&file, text).map_err(saving)?;
            cmd.arg("-config").arg(file);
        }
        Ok(cmd)
    }
}

/// A path as KataGo's configuration files take it.
fn quoted(path: &Path) -> Result<String> {
    let text = path.to_str().filter(|t| !t.contains(['\n', '\r'])).ok_or_else(|| Error::Failed("The app's data folder has a name the engine can't read.".into()))?;
    Ok(format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// A command for KataGo that shows no window and dies with its handle.
pub(crate) fn command(program: &Program) -> Command {
    let mut cmd = Command::new(&program.exe);
    // Packaged as an AppImage, Sidestone's own library path would reach KataGo and break it.
    cmd.env_remove("LD_LIBRARY_PATH");
    if let Some(libs) = &program.libs { cmd.env("LD_LIBRARY_PATH", libs); }
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd.kill_on_drop(true);
    cmd
}

type Waiting = Arc<Mutex<Option<HashMap<String, mpsc::UnboundedSender<Reply>>>>>;

/// Dropping it stops the engine. If the whole app dies instead, KataGo sees its input close and,
/// because of `-quit-without-waiting`, leaves at once.
pub(crate) struct Process {
    to_engine: mpsc::UnboundedSender<String>,
    waiting: Waiting,
    next: AtomicU64,
    pub stage: watch::Receiver<Stage>,
    halt: Arc<Notify>,
    /// The largest board it takes. One that is larger ends its search thread without an answer, and
    /// then it stays silent for ever, so such a question must never reach it.
    pub board: u8,
    /// Stopped on purpose: no crash, and what was still asked is asked again.
    retired: AtomicBool,
    heard: Arc<Heard>,
}

/// Whether an answer is due, and how many have come.
#[derive(Default)]
struct Heard { due: AtomicBool, answers: AtomicU64 }

impl Process {
    pub fn start(launch: &Launch) -> Result<Self> {
        let mut child = launch.command()?.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
            .map_err(|e| Error::Failed(format!("The engine doesn't start: {e}")))?;
        let halt = Arc::new(Notify::new());
        let (to_engine, from_us) = mpsc::unbounded_channel();
        let (stage_tx, stage) = watch::channel(Stage::Starting);
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let heard = Arc::new(Heard::default());
        tokio::spawn(run(child_io(&mut child), child, from_us, waiting.clone(), stage_tx, halt.clone(), heard.clone()));
        Ok(Process { to_engine, waiting, halt, next: AtomicU64::new(1), stage, board: launch.board.unwrap_or(LARGEST), retired: AtomicBool::new(false), heard })
    }

    /// Sends a query for `answers` positions. `id` is filled in here.
    pub fn ask(self: &Arc<Self>, mut query: Value, answers: usize) -> Result<Ticket, Died> {
        if query["boardXSize"].as_u64() > Some(self.board.into()) { return Err(Died); }
        let id = format!("q{}", self.next.fetch_add(1, Ordering::Relaxed));
        query["id"] = json!(id);
        let (tx, replies) = mpsc::unbounded_channel();
        match self.waiting.lock().unwrap().as_mut() {
            Some(w) => w.insert(id.clone(), tx),
            None => return Err(Died),
        };
        self.heard.due.store(true, Ordering::SeqCst);
        let ticket = Ticket { process: self.clone(), id, replies, left: answers };
        self.to_engine.send(query.to_string()).map_err(|_| Died)?;
        Ok(ticket)
    }

    /// Ends a query early. Its answer still comes, with the visits it got.
    pub fn hurry(&self, id: &str) {
        let _ = self.to_engine.send(json!({"id": "stop", "action": "terminate", "terminateId": id}).to_string());
    }

    /// Stops the engine now and waits until it is gone.
    pub async fn stop(&self) {
        self.halt.notify_one();
        let _ = self.stage.clone().wait_for(|s| matches!(s, Stage::Dead { .. })).await;
    }

    /// Stops it because it is not needed as it is. Nobody has to hear of that.
    pub async fn retire(&self) {
        self.retired.store(true, Ordering::SeqCst);
        self.stop().await;
    }

    pub fn is_retired(&self) -> bool { self.retired.load(Ordering::SeqCst) }

    /// Ends one that does not answer any more. This counts as a crash.
    pub fn give_up(&self) { self.halt.notify_one(); }

    pub fn is_dead(&self) -> bool { self.waiting.lock().unwrap().is_none() }

    pub fn is_ready(&self) -> bool { *self.stage.borrow() == Stage::Ready }

    /// Whether somebody waits for an answer now.
    pub fn is_open(&self) -> bool { self.waiting.lock().unwrap().as_ref().is_some_and(|w| !w.is_empty()) }

    /// Whether an answer has to come, also to a question that was dropped, and two counts that
    /// stand still when nothing is asked and nothing is answered.
    pub fn signs(&self) -> (bool, u64, u64) {
        (self.heard.due.load(Ordering::SeqCst), self.next.load(Ordering::Relaxed), self.heard.answers.load(Ordering::SeqCst))
    }
}

/// The engine went away before it answered.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Died;

/// An open query. Dropping it tells the engine to stop working on it.
pub(crate) struct Ticket {
    process: Arc<Process>,
    pub id: String,
    replies: mpsc::UnboundedReceiver<Reply>,
    left: usize,
}

impl Ticket {
    /// The next answer, partial ones included; None when all have come.
    pub async fn next(&mut self) -> Option<Result<Reply, NextError>> {
        while self.left > 0 {
            let Some(reply) = self.replies.recv().await else {
                self.left = 0;
                return Some(Err(NextError::Died));
            };
            // Warnings (rules a network doesn't know, unused fields) don't stop the analysis.
            if reply.warning.is_some() { continue; }
            if let Some(e) = reply.error {
                self.left = 0;
                return Some(Err(NextError::Rejected(e)));
            }
            if !reply.is_during_search { self.left -= 1; }
            return Some(Ok(reply));
        }
        None
    }
}

#[derive(Debug, Clone)]
pub(crate) enum NextError { Died, Rejected(String) }

impl Drop for Ticket {
    fn drop(&mut self) {
        let mut waiting = self.process.waiting.lock().unwrap();
        let none = waiting.as_mut().is_none_or(|w| { w.remove(&self.id); w.is_empty() });
        // Answers that came and were not read any more.
        while let Ok(r) = self.replies.try_recv() { if r.warning.is_none() && !r.is_during_search { self.left = self.left.saturating_sub(1); } }
        if self.left > 0 { self.process.hurry(&self.id); } else if none { self.process.heard.due.store(false, Ordering::SeqCst); }
    }
}

type Io = (tokio::process::ChildStdin, tokio::process::ChildStdout, tokio::process::ChildStderr);

fn child_io(child: &mut Child) -> Io {
    (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"), child.stderr.take().expect("piped"))
}

async fn run((mut stdin, stdout, stderr): Io, mut child: Child, mut from_us: mpsc::UnboundedReceiver<String>, waiting: Waiting, stage: watch::Sender<Stage>, halt: Arc<Notify>, heard: Arc<Heard>) {
    let log = Arc::new(Mutex::new(VecDeque::new()));
    let stage = Arc::new(stage);
    let broken = Arc::new(Notify::new());
    let reading_log = tokio::spawn(read_log(stderr, log.clone(), stage.clone(), broken.clone()));
    let mut lines = BufReader::new(stdout).lines();
    let writer = tokio::spawn(async move {
        while let Some(mut line) = from_us.recv().await {
            line.push('\n');
            if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                // Keep taking messages: the end of the output is what reports the death.
                while from_us.recv().await.is_some() {}
            }
        }
    });
    let mut writer = std::pin::pin!(writer);
    let answering = async {
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(reply) = serde_json::from_str::<Reply>(&line) else { continue };
            let open = waiting.lock().unwrap();
            if reply.id.starts_with('q') {
                heard.answers.fetch_add(1, Ordering::SeqCst);
                if open.as_ref().is_none_or(HashMap::is_empty) { heard.due.store(false, Ordering::SeqCst); }
            }
            if let Some(tx) = open.as_ref().and_then(|w| w.get(&reply.id)) { let _ = tx.send(reply); }
        }
    };
    let abandoned = tokio::select! {
        () = answering => false,
        _ = &mut writer => true,
        () = halt.notified() => true,
        () = broken.notified() => false,
    };
    let _ = child.kill().await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), reading_log).await;
    let why = if abandoned { String::new() } else { explain(&log.lock().unwrap().iter().cloned().collect::<Vec<_>>().join("\n")) };
    let ready = *stage.borrow() == Stage::Ready;
    stage.send_replace(Stage::Dead { ready, why });
    // Last, so that whoever was waiting can already read why.
    waiting.lock().unwrap().take();
}

async fn read_log(from: impl AsyncRead + Unpin, log: Arc<Mutex<VecDeque<String>>>, stage: Arc<watch::Sender<Stage>>, broken: Arc<Notify>) {
    let mut lines = BufReader::new(from).split(b'\n');
    while let Ok(Some(line)) = lines.next_segment().await {
        let line = String::from_utf8_lossy(&line).trim_end().to_string();
        stage.send_if_modified(|s| match step(&line, s) {
            Some(new) if new != *s => { *s = new; true }
            _ => false,
        });
        // A search thread has ended. The program goes on and answers nothing more.
        let ended = line.contains("Async bot thread failed");
        {
            let mut log = log.lock().unwrap();
            if log.len() == LOG_LINES { log.pop_front(); }
            log.push_back(line);
        }
        if ended { broken.notify_one(); }
    }
}

/// What a line of the log says about how far the start is.
fn step(line: &str, now: &Stage) -> Option<Stage> {
    if line.contains("Started, ready to begin") { return Some(Stage::Ready); }
    if line.contains("Performing autotuning") { return Some(Stage::Tuning("Getting ready for your graphics card. This happens once and can take several minutes.".into())); }
    if line.contains("Done tuning") || line.contains("Saved tuning results") { return Some(Stage::Starting); }
    if matches!(now, Stage::Tuning(_)) && let Some(rest) = line.strip_prefix("Tuning ")
        && let Some((i, n)) = rest.split(' ').next()?.split_once('/')
        && let (Ok(i), Ok(n)) = (i.parse::<u32>(), n.parse::<u32>()) {
        return Some(Stage::Tuning(format!("Getting ready for your graphics card: test {i} of {n}. This happens once and can take several minutes.")));
    }
    None
}

/// Turns the end of the engine's log into something to act on.
pub(crate) fn explain(log: &str) -> String {
    let has = |s: &str| log.contains(s);
    if has("CL_PLATFORM_NOT_FOUND") || has("No OpenCL devices") || has("libOpenCL") {
        "No graphics card with an OpenCL driver was found. Install the version for processors in the settings.".into()
    } else if has("GLIBC") || has("error while loading shared libraries") {
        format!("Your system is too old for this KataGo, or a library is missing. ({})", reason(log))
    } else if has("Illegal instruction") {
        "Your processor is too old for this version. Install the version for older processors in the settings.".into()
    } else {
        format!("The engine stopped: {}", reason(log))
    }
}

fn reason(log: &str) -> String {
    let line = log.lines().rev().find(|l| l.contains("what():")).or_else(|| log.lines().rev().find(|l| !l.trim().is_empty())).unwrap_or("it gave no reason");
    line.trim().trim_start_matches("what():").trim().chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines as the official OpenCL build of v1.19.0 writes them.
    #[test]
    fn follows_the_tuning_stage() {
        let mut s = Stage::Starting;
        let mut seen = vec![];
        for l in [
            "2026-12-28 14:30:39+0000: KataGo v1.19.0",
            "Tuning 1/56 (reference) Calls/sec 5.8 L2Error 0 WGD=8",
            "2026-12-28 14:30:39+0000: Performing autotuning",
            "Tuning xGemmDirect for 1x1 convolutions and matrix mult",
            "Tuning 20/56 ...",
            "2026-12-28 14:32:39+0000: Done tuning, saved results to /x/tune13_gpu.txt",
            "2026-12-28 14:32:41+0000: Started, ready to begin handling requests",
        ] {
            if let Some(n) = step(l, &s) { s = n; }
            seen.push(match &s { Stage::Starting => 'S', Stage::Tuning(t) if t.contains("20 of 56") => '2', Stage::Tuning(_) => 'T', Stage::Ready => 'R', Stage::Dead { .. } => 'D' });
        }
        assert_eq!(seen.iter().collect::<String>(), "SSTT2SR");
    }

    #[test]
    fn a_config_path_survives_quoting() {
        assert_eq!(quoted(Path::new(r"\\server\Ann's #1\data")).unwrap(), r#""\\\\server\\Ann's #1\\data""#);
    }
}
