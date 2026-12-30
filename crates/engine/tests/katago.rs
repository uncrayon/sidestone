//! Against a real KataGo. Set SIDESTONE_KATAGO to the program and SIDESTONE_NETS to a folder with
//! the three networks; without them these tests say so and pass. SIDESTONE_DOWNLOADS=1 also
//! installs from the internet.
use sidestone_core::types::{Color, Depth, Line, Play, Rules};
use sidestone_engine::*;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One at a time: each test starts engines that use the whole processor.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const QUICK: &str = "kata1-b6c96-s175395328-d26788732.txt.gz";
const STRONG: &str = "kata1-b18c384nbt-s9996604416-d4316597426.bin.gz";
const HUMAN: &str = "b18c384nbt-humanv0.bin.gz";

struct Bench { engine: Engine, dir: PathBuf, _turn: tokio::sync::MutexGuard<'static, ()> }

impl Drop for Bench { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

/// An engine with these networks, or None when the environment names no KataGo.
async fn bench(name: &str, roles: &[Role]) -> Option<Bench> {
    let (Some(exe), Some(nets)) = (std::env::var_os("SIDESTONE_KATAGO"), std::env::var_os("SIDESTONE_NETS").map(PathBuf::from)) else {
        println!("{name}: skipped, set SIDESTONE_KATAGO and SIDESTONE_NETS to run it");
        return None;
    };
    let _turn = TURN.lock().await;
    // The space and the # are there on purpose: people's folders have them.
    let dir = std::env::temp_dir().join(format!("sidestone #{name} {}", std::process::id()));
    let net = |role, file| roles.contains(&role).then(|| nets.join(file));
    let settings = EngineSettings { path: Some(exe.into()), quick_network: net(Role::Quick, QUICK), strong_network: net(Role::Strong, STRONG), human_network: net(Role::Human, HUMAN), ..Default::default() };
    Some(Bench { engine: Engine::new(&dir, Included::default(), settings), dir, _turn })
}

/// OGS game 90391496, 4k against 1k, counted by both players as B+5.5 with a komi of 0.5.
fn game() -> Line {
    let moves: Vec<Play> = include_str!("game.txt").split_whitespace().enumerate()
        .map(|(i, p)| Play { color: if i % 2 == 0 { Color::Black } else { Color::White }, point: p.into() }).collect();
    Line { size: 19, rules: Rules::Japanese, komi: 0.5, setup: vec![], to_play: if moves.len().is_multiple_of(2) { Color::Black } else { Color::White }, moves }
}

fn first(line: &Line, n: usize) -> Line {
    Line { moves: line.moves[..n].to_vec(), to_play: if n.is_multiple_of(2) { Color::Black } else { Color::White }, ..line.clone() }
}

fn empty(size: u8) -> Line { Line { size, rules: Rules::Japanese, komi: 6.5, setup: vec![], moves: vec![], to_play: Color::Black } }

async fn within<T>(seconds: u64, f: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(seconds), f).await.unwrap_or_else(|_| panic!("took more than {seconds} s"))
}

#[tokio::test(flavor = "multi_thread")]
async fn scores_are_blacks_whoever_is_to_play() {
    let Some(b) = bench("signs", &[Role::Quick]).await else { return };
    let mut line = empty(9);
    // Black owns the board; White has one stone.
    for p in ["C3", "C7", "G3", "G7", "E5", "E3", "E7"] { line.setup.push(Play { color: Color::Black, point: p.into() }); }
    line.setup.push(Play { color: Color::White, point: "A1".into() });
    for to_play in [Color::Black, Color::White] {
        line.to_play = to_play;
        let a = b.engine.analyse(&line, Depth::Quick, Priority::Current).await.unwrap();
        assert!(a.score > 30.0 && a.winrate > 0.95, "{to_play:?}: {} {}", a.score, a.winrate);
        assert_eq!(a.ownership.len(), 81);
        assert!(a.ownership[40] > 0.8 && a.ownership[72] > 0.5, "E5 and the dead stone's point are Black's");
        // The best move is the best for the side to move, and the others lose points for that side.
        assert_eq!(a.candidates[0].loss, 0.0);
        for c in &a.candidates { assert!((c.loss - ((a.candidates[0].score - c.score) * to_play.sign()).max(0.0)).abs() < 1e-9); }
    }
    let e = b.engine.analyse(&line, Depth::Checked, Priority::Current).await.unwrap_err();
    assert!(matches!(e, Error::Missing(_)), "a quick answer must not stand in for a checked one: {e}");
    assert!(!b.engine.status().await.checked_available);

    // A configuration of the user's own can't turn the scores round.
    std::fs::create_dir_all(&b.dir).unwrap();
    let own = b.dir.join("own.cfg");
    std::fs::write(&own, "reportAnalysisWinratesAs = SIDETOMOVE\nnumAnalysisThreads = 1\nnumSearchThreads = 1\nnnMaxBatchSize = 1\nmaxVisits = 5\n").unwrap();
    let nets = PathBuf::from(std::env::var_os("SIDESTONE_NETS").unwrap());
    b.engine.configure(EngineSettings { path: std::env::var_os("SIDESTONE_KATAGO").map(Into::into), config: Some(own), quick_network: Some(nets.join(QUICK)), ..Default::default() }).await;
    let a = b.engine.analyse_with(&line, Ask { depth: Depth::Quick, priority: Priority::Current, visits: Some(17) }, |_| {}).await.unwrap();
    assert!(line.to_play == Color::White && a.score > 30.0, "{}", a.score);

    line.moves = vec![Play { color: Color::White, point: "E5".into() }];
    let e = b.engine.analyse(&line, Depth::Quick, Priority::Current).await.unwrap_err();
    assert!(matches!(e, Error::Position(_)), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn graphs_a_whole_game_and_remembers_it() {
    let Some(b) = bench("graph", &[Role::Quick]).await else { return };
    let line = game();
    let got = Mutex::new(vec![None; line.moves.len() + 1]);
    let start = Instant::now();
    let at_first = Mutex::new(None);
    within(300, b.engine.analyse_game(&line, Depth::Quick, Priority::Background, |t, a| {
        at_first.lock().unwrap().get_or_insert(start.elapsed());
        got.lock().unwrap()[t] = Some(a);
    })).await.unwrap();
    println!("quick graph: {} positions in {:.1?}, the first after {:.1?} with the start", line.moves.len() + 1, start.elapsed(), at_first.lock().unwrap().unwrap());
    let got = got.into_inner().unwrap();
    assert!(got.iter().all(Option::is_some));

    let start = Instant::now();
    let again = b.engine.analyse(&first(&line, 99), Depth::Quick, Priority::Current).await.unwrap();
    assert_eq!(Some(&again), got[99].as_ref(), "one position of the game is found again");
    assert!(start.elapsed() < Duration::from_millis(20));
    // Another komi is another question.
    assert!(b.engine.known(&Line { komi: 6.5, ..first(&line, 99) }, Depth::Quick).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_known_mistake_costs_about_nine_points() {
    let Some(b) = bench("judge", &[Role::Quick, Role::Strong]).await else { return };
    let line = game();
    let start = Instant::now();
    let j = within(200, b.engine.judge(&first(&line, 99), Priority::Current)).await.unwrap();
    println!("S14: lost {:.1} ({:.1} to {:.1}) in {:.1?} with the start, best {}", j.loss, j.before.score, j.after.score, start.elapsed(), j.before.candidates[0].point);
    assert_eq!(line.moves[98].point, "S14");
    assert!((6.0..13.0).contains(&j.loss), "{}", j.loss);
    assert!((j.loss - (j.before.candidates[0].score - j.after.score)).abs() < 1e-9);
    assert_eq!((j.before.network.as_str(), j.before.visits), (j.after.network.as_str(), j.after.visits));
    assert_eq!(j.before.ownership_stdev.len(), 361);
    let start = Instant::now();
    within(100, b.engine.analyse(&first(&line, 150), Depth::Checked, Priority::Current)).await.unwrap();
    println!("checked, one position, engine running: {:.1?}", start.elapsed());
    // A move for White that was fine must not look like a gain or a loss because of the colour.
    let j = within(100, b.engine.judge(&first(&line, 4), Priority::Current)).await.unwrap();
    assert!(j.loss < 2.0, "{}", j.loss);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_board_comes_before_background_work() {
    let Some(b) = bench("order", &[Role::Quick, Role::Strong]).await else { return };
    let line = game();
    let long = |engine: Engine, line: Line| async move { engine.analyse_with(&line, Ask { depth: Depth::Checked, priority: Priority::Background, visits: Some(150) }, |_| {}).await };
    b.engine.analyse_with(&empty(19), Ask { depth: Depth::Checked, priority: Priority::Current, visits: Some(2) }, |_| {}).await.unwrap();
    let background = tokio::spawn(long(b.engine.clone(), first(&line, 60)));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let start = Instant::now();
    b.engine.analyse_with(&first(&line, 30), Ask { depth: Depth::Checked, priority: Priority::Current, visits: Some(8) }, |_| {}).await.unwrap();
    println!("8 visits for the board during background work: {:.1?}", start.elapsed());
    assert!(!background.is_finished(), "the long search was interrupted, not waited for");
    let a = within(120, background).await.unwrap().unwrap();
    assert!(a.visits >= 150, "and it still got all its visits: {}", a.visits);

    // A question nobody waits for any more is dropped by the engine too.
    let seen = AtomicUsize::new(0);
    let next = first(&line, 61);
    let endless = b.engine.analyse_with(&next, Ask { depth: Depth::Checked, priority: Priority::Current, visits: Some(90_000) }, |p| { assert!(p.visits < 90_000); seen.fetch_add(1, Ordering::SeqCst); });
    assert!(tokio::time::timeout(Duration::from_secs(4), endless).await.is_err());
    assert!(seen.load(Ordering::SeqCst) > 0, "partial results come during a long search");
    within(30, b.engine.analyse_with(&first(&line, 31), Ask { depth: Depth::Checked, priority: Priority::Background, visits: Some(4) }, |_| {})).await.unwrap();
}

#[cfg(target_os = "linux")]
fn engines_of(home: &str) -> Vec<u32> {
    std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok())
        .filter(|pid: &u32| std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains(home)))
        .filter(|pid| std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z")))
        .collect()
}

#[cfg(target_os = "linux")]
fn kill(pid: u32) { assert!(std::process::Command::new("kill").args(["-9", &pid.to_string()]).status().unwrap().success()); }

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn comes_back_after_a_crash_but_not_for_ever() {
    let Some(b) = bench("crash", &[Role::Quick]).await else { return };
    let home = b.dir.to_str().unwrap().to_string();
    let ask = |n: usize| { let (e, l) = (b.engine.clone(), first(&game(), n)); async move { e.analyse_with(&l, Ask { depth: Depth::Quick, priority: Priority::Current, visits: Some(400) }, |_| {}).await } };
    within(60, ask(1)).await.unwrap();
    let waiting = tokio::spawn(ask(2));
    tokio::time::sleep(Duration::from_millis(200)).await;
    engines_of(&home).into_iter().for_each(kill);
    assert!(within(60, waiting).await.unwrap().is_ok(), "the question is asked again on a new engine");

    let mut last = Ok(());
    for n in 3..8 {
        engines_of(&home).into_iter().for_each(kill);
        last = within(90, ask(n)).await.map(drop);
        if last.is_err() { break; }
    }
    assert!(matches!(last, Err(Error::Failed(_))), "{last:?}");
    assert_eq!(b.engine.status().await.state, EngineState::Failed);
    b.engine.restart().await;
    within(60, ask(20)).await.unwrap();
    assert_eq!(b.engine.status().await.state, EngineState::Ready);

    let mut status = b.engine.watch();
    std::fs::create_dir_all(&b.dir).unwrap();
    let broken = b.dir.join("broken.bin.gz");
    std::fs::write(&broken, b"not a network").unwrap();
    b.engine.configure(EngineSettings { path: std::env::var_os("SIDESTONE_KATAGO").map(Into::into), quick_network: Some(broken), ..Default::default() }).await;
    let e = within(60, ask(21)).await.unwrap_err();
    println!("a broken network says: {e}");
    assert!(matches!(e, Error::Failed(_)));
    assert!(status.borrow_and_update().message.is_some());
    assert!(engines_of(&home).is_empty());
}

/// The part of the next test that plays the app and gets killed.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn helper_app() {
    let Some(dir) = std::env::var_os("SIDESTONE_HELPER_DIR") else { return };
    let net = PathBuf::from(std::env::var_os("SIDESTONE_NETS").unwrap()).join(QUICK);
    let engine = Engine::new(&PathBuf::from(dir), Included::default(), EngineSettings { path: std::env::var_os("SIDESTONE_KATAGO").map(Into::into), quick_network: Some(net), ..Default::default() });
    let _ = engine.analyse_with(&empty(19), Ask { depth: Depth::Quick, priority: Priority::Current, visits: Some(1_000_000) }, |_| {}).await;
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn katago_goes_when_the_app_is_killed() {
    let Some(b) = bench("orphan", &[Role::Quick]).await else { return };
    let home = b.dir.to_str().unwrap().to_string();
    let mut app = std::process::Command::new(std::env::current_exe().unwrap()).args(["helper_app", "--exact"]).env("SIDESTONE_HELPER_DIR", &b.dir).stdout(std::process::Stdio::null()).spawn().unwrap();
    let up = Instant::now();
    while engines_of(&home).is_empty() { assert!(up.elapsed() < Duration::from_secs(30)); tokio::time::sleep(Duration::from_millis(50)).await; }
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(engines_of(&home).len(), 1);
    app.kill().unwrap();
    app.wait().unwrap();
    let start = Instant::now();
    while !engines_of(&home).is_empty() { assert!(start.elapsed() < Duration::from_secs(10), "KataGo outlived the app"); tokio::time::sleep(Duration::from_millis(50)).await; }
    println!("KataGo left {:.1?} after the app was killed", start.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_like_a_person_and_stops_at_the_end() {
    let Some(b) = bench("person", &[Role::Quick, Role::Human]).await else { return };
    // Two ranks finish a small game by themselves.
    let mut line = empty(9);
    let start = Instant::now();
    let mut slowest = Duration::ZERO;
    let mut end = "";
    while line.moves.len() < 243 {
        let level: Level = if line.to_play == Color::Black { "18k" } else { "3k" }.parse().unwrap();
        let t = Instant::now();
        let c = within(60, b.engine.choose(&line, &level)).await.unwrap();
        if line.moves.len() > 1 { slowest = slowest.max(t.elapsed()); }
        let point = match c.action { Action::Play(p) => p, Action::Pass => "pass".into(), Action::Resign => { end = "resigned"; break } };
        line.moves.push(Play { color: line.to_play, point });
        line.to_play = line.to_play.other();
        if line.moves.len() > 1 && line.moves[line.moves.len() - 2..].iter().all(|m| m.point == "pass") { end = "passed"; break; }
    }
    println!("18k against 3k on 9x9: {end} after {} moves in {:.1?}, slowest move {:.1?}: {}", line.moves.len(), start.elapsed(), slowest, line.moves.iter().map(|m| m.point.as_str()).collect::<Vec<_>>().join(" "));
    assert!(!end.is_empty(), "the game went on for ever");
    if end == "passed" {
        let f = b.engine.final_score(&line).await.unwrap();
        println!("count: {} settled {} dead {:?} neutral {:?}", f.result, f.settled, f.dead, f.neutral);
        assert!(f.settled, "both passed while the borders were open");
    }

    // From the end of the real game, with only worthless points open, both sides soon stop.
    let real = game();
    let mut line = first(&real, real.moves.len() - 2);
    while line.moves.len() < real.moves.len() + 20 && !line.moves.ends_with(&[Play { color: line.to_play, point: "pass".into() }, Play { color: line.to_play.other(), point: "pass".into() }]) {
        let point = match within(60, b.engine.choose(&line, &"5k".parse().unwrap())).await.unwrap().action { Action::Play(p) => p, Action::Pass => "pass".into(), Action::Resign => panic!("resigned a close game") };
        line.moves.push(Play { color: line.to_play, point });
        line.to_play = line.to_play.other();
    }
    let extra = line.moves.len() - (real.moves.len() - 2);
    let f = b.engine.final_score(&line).await.unwrap();
    println!("the real game's end: two passes after {extra} more moves, {}", f.result);
    assert!(extra <= 12 && f.settled && (3.0..8.0).contains(&f.score), "{extra} {}", f.result);
    // In the middle of it there is, and the ranks differ: the same position, asked many times.
    let middle = first(&real, 40);
    let mut points = std::collections::HashSet::new();
    let t = Instant::now();
    for _ in 0..6 {
        match b.engine.choose(&middle, &"15k".parse().unwrap()).await.unwrap().action { Action::Play(p) => points.insert(p), other => panic!("{other:?}") };
    }
    println!("15k at move 40 plays any of {points:?}, {:.1?} a move on 19x19", t.elapsed() / 6);
    assert!(points.len() > 1, "always the same move isn't a person");
}

#[tokio::test(flavor = "multi_thread")]
async fn counts_the_real_game_and_gives_up_a_lost_one() {
    let Some(b) = bench("count", &[Role::Quick]).await else { return };
    let line = game();
    let f = within(60, b.engine.final_score(&line)).await.unwrap();
    println!("real game: {} (players agreed on B+5.5), dead {:?}, neutral {}", f.result, f.dead, f.neutral.len());
    assert_eq!((f.result.as_str(), f.settled), ("B+5.5", true));

    let e = b.engine.choose(&line, &"5k".parse().unwrap()).await.unwrap_err();
    assert!(matches!(e, Error::Missing(_)), "no rank without the human network: {e}");

    // White passes all game long on 9x9 while Black builds a wall.
    let mut lost = empty(9);
    for p in ["E5", "C3", "G7", "C7", "G3", "E3", "E7", "C5", "G5", "D4", "F6", "D6", "F4", "E4", "E6", "D5", "F5", "C4"] {
        lost.moves.push(Play { color: Color::Black, point: p.into() });
        lost.moves.push(Play { color: Color::White, point: if lost.moves.len() % 4 == 1 { "pass".into() } else { ["A9", "J1", "A1", "J9", "B9", "H1", "B1", "H9", "A8"][lost.moves.len() / 4].into() } });
    }
    lost.moves.pop();
    lost.to_play = Color::White;
    assert_eq!(within(60, b.engine.choose(&lost, &Level::Max)).await.unwrap().action, Action::Resign);
    // Early on, the same hopeless side doesn't give up yet.
    let c = within(60, b.engine.choose(&first(&lost, 13), &Level::Max)).await.unwrap();
    assert_ne!(c.action, Action::Resign);
}

/// Installs the engine and the quick network the way the app does, then uses them.
#[tokio::test(flavor = "multi_thread")]
async fn installs_from_the_internet() {
    if std::env::var_os("SIDESTONE_DOWNLOADS").is_none() { return println!("skipped, set SIDESTONE_DOWNLOADS=1 to download about 48 MB"); }
    let _turn = TURN.lock().await;
    let dir = std::env::temp_dir().join(format!("sidestone install {}", std::process::id()));
    let engine = Engine::new(&dir, Included::default(), EngineSettings::default());
    assert_eq!(engine.status().await.state, EngineState::Missing);
    let steps = Arc::new(Mutex::new(vec![]));
    // Stop the first try part way; the second one carries on.
    let e = { let (e, steps) = (engine.clone(), steps.clone()); engine.install("engine-cpu-avx2", move |p| { if p.done > 5 << 20 { e.cancel_install("engine-cpu-avx2"); } steps.lock().unwrap().push(p); }).await.unwrap_err() };
    assert!(matches!(e, Error::Cancelled), "{e}");
    assert_eq!(steps.lock().unwrap().last().unwrap().state, DownloadState::Cancelled);
    steps.lock().unwrap().clear();
    for id in ["engine-cpu-avx2", "network-quick"] {
        let steps = steps.clone();
        engine.install(id, move |p| steps.lock().unwrap().push(p)).await.unwrap();
    }
    assert!(steps.lock().unwrap()[0].done >= 5 << 20, "carried on from the first try");
    let s = engine.status().await;
    println!("{:?} {:?} {:?}", s.state, s.version, s.backend);
    assert_eq!((s.state, s.version.as_deref()), (EngineState::Ready, Some("1.19.0")));
    let a = within(60, engine.analyse(&empty(19), Depth::Quick, Priority::Current)).await.unwrap();
    assert!(a.score.abs() < 3.0);
    engine.remove("engine-cpu-avx2").await.unwrap();
    assert!(!engine.status().await.assets.iter().any(|a| a.kind == Kind::Engine && a.installed));
    drop(engine);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The largest danger of a small buffer: a question about a larger board gets no answer, and neither
/// does any question after it. So every engine is started again before that can happen.
#[tokio::test(flavor = "multi_thread")]
async fn an_engine_made_for_a_small_board_is_replaced_before_a_larger_one_is_asked_about() {
    let Some(b) = bench("size", &[Role::Quick, Role::Strong, Role::Human]).await else { return };
    let rank: Level = "5k".parse().unwrap();
    let mut status = b.engine.watch();
    let ask = |size: u8, komi: f64, depth| { let (e, l) = (b.engine.clone(), Line { komi, ..empty(size) }); async move { e.analyse(&l, depth, Priority::Current).await.unwrap() } };
    let mut komi = 0.5;
    // Told or not told which game is open, and also while other questions are still on their way.
    for (open, size) in [(9, 9), (9, 13), (9, 19), (9, 9), (13, 13), (19, 19), (9, 9), (9, 19)] {
        b.engine.open_board(open, true);
        let t = Instant::now();
        let mut areas = vec![];
        for depth in [Depth::Quick, Depth::First, Depth::Checked] {
            komi += 1.0;
            let (x, y) = within(60, async { tokio::join!(ask(size, komi, depth), ask(9, komi, depth)) }).await;
            areas.push((x.ownership.len(), y.ownership.len()));
        }
        assert!(areas.iter().all(|a| *a == (usize::from(size).pow(2), 81)));
        assert!(matches!(within(60, b.engine.choose(&empty(size), &rank)).await.unwrap().action, Action::Play(_)));
        println!("open {open}, asked about {size}: {:.1?} for all three engines", t.elapsed());
        assert!(status.borrow_and_update().message.is_none());
    }
    // Two games of different size asked about in turn do not start the engine again each time.
    b.engine.open_board(9, false);
    within(60, ask(19, 60.5, Depth::Quick)).await;
    let t = Instant::now();
    for i in 0..10 { within(60, ask(if i % 2 == 0 { 9 } else { 19 }, 70.5 + f64::from(i), Depth::Quick)).await; }
    println!("ten questions about two boards in turn: {:.1?}", t.elapsed());
    #[cfg(target_os = "linux")]
    assert!(engines_of(b.dir.to_str().unwrap()).len() <= 3, "the old ones are gone");
}

/// First looks side by side, and the board still comes first.
#[tokio::test(flavor = "multi_thread")]
async fn first_looks_go_side_by_side_and_make_room_for_the_board() {
    let Some(b) = bench("light", &[Role::Quick, Role::Strong]).await else { return };
    let line = game();
    b.engine.configure(EngineSettings { judging: Judging::Light, path: std::env::var_os("SIDESTONE_KATAGO").map(Into::into), ..own_networks() }).await;
    assert!(b.engine.pace().light);
    let look = |n: usize| { let (e, l) = (b.engine.clone(), first(&line, n)); async move { e.analyse(&l, Depth::First, Priority::Background).await.unwrap() } };
    let warm = within(60, look(5)).await;
    assert!(warm.depth == Depth::First && (4..8).contains(&warm.visits), "{}", warm.visits);
    let t = Instant::now();
    for n in 100..108 { within(60, look(n)).await; }
    let one = t.elapsed();
    let t = Instant::now();
    let all: Vec<_> = (110..118).map(|n| tokio::spawn(look(n))).collect();
    for a in all { within(60, a).await.unwrap(); }
    println!("8 first looks: {one:.1?} one by one, {:.1?} side by side", t.elapsed());

    let all: Vec<_> = (120..160).map(|n| tokio::spawn(look(n))).collect();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let t = Instant::now();
    let a = within(60, b.engine.analyse(&first(&line, 50), Depth::Checked, Priority::Current)).await.unwrap();
    println!("a check of the board among them: {:.1?}, {} visits", t.elapsed(), a.visits);
    assert!(a.visits >= 40 && all.iter().any(|a| !a.is_finished()), "it did not wait for them");
    for a in all { assert!(within(60, a).await.unwrap().visits >= 4); }
}

/// The rules at the end of a game, with few visits and with many: an opponent that never passes or
/// passes too early is worse than a slow one.
#[tokio::test(flavor = "multi_thread")]
async fn a_rank_gives_up_a_lost_game_and_not_an_even_one() {
    let Some(b) = bench("rank", &[Role::Quick, Role::Human]).await else { return };
    let rank: Level = "5k".parse().unwrap();
    // Black took the whole of a small board; White's stones there are dead.
    let mut lost = empty(9);
    let own = ["E5", "C3", "G7", "C7", "G3", "E3", "E7", "C5", "G5", "D4", "F6", "D6", "F4", "E4", "E6", "D5", "F5", "C4"];
    let other = ["A9", "J1", "A1", "J9", "B9", "H1", "B1", "H9", "A8", "J2", "A2", "J8", "C9", "G1", "C1", "G9", "A7"];
    for (i, p) in own.iter().enumerate() {
        lost.moves.push(Play { color: Color::Black, point: (*p).into() });
        if let Some(q) = other.get(i) { lost.moves.push(Play { color: Color::White, point: (*q).into() }); }
    }
    lost.to_play = Color::White;
    assert_eq!(within(60, b.engine.choose(&lost, &rank)).await.unwrap().action, Action::Resign);
    // An even game in its middle: no pass and no surrender, however often it is asked.
    let middle = first(&game(), 160);
    for _ in 0..5 { assert!(matches!(within(60, b.engine.choose(&middle, &rank)).await.unwrap().action, Action::Play(_))); }
}

/// The human-like network takes half a gigabyte, so it goes when no game needs it, without a word.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn the_opponent_is_ready_early_and_leaves_after_the_game() {
    let Some(b) = bench("leaves", &[Role::Quick, Role::Human]).await else { return };
    let home = b.dir.to_str().unwrap().to_string();
    let mut status = b.engine.watch();
    within(60, b.engine.prepare_opponent(9)).await.unwrap();
    within(60, status.wait_for(|s| s.state == EngineState::Ready)).await.unwrap();
    b.engine.open_board(9, true);
    b.engine.look_after_every(Duration::from_millis(40));
    let first = engines_of(&home);
    assert_eq!(first.len(), 1);
    let ask = |size| { let e = b.engine.clone(); async move { e.choose(&empty(size), &"5k".parse().unwrap()).await.unwrap() } };
    let t = Instant::now();
    within(60, ask(9)).await;
    println!("the first reply of an opponent that was ready: {:.1?}", t.elapsed());
    // Longer than it stays without a game.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(engines_of(&home), first, "it stays as long as the game goes on");
    b.engine.expect_opponent(false);
    let gone = Instant::now();
    while !engines_of(&home).is_empty() { assert!(gone.elapsed() < Duration::from_secs(20), "it is still there"); tokio::time::sleep(Duration::from_millis(20)).await; }
    let s = b.engine.status().await;
    assert!(s.state == EngineState::Ready && s.message.is_none() && s.human_available, "{s:?}");
    b.engine.look_after_every(Duration::from_secs(5));
    within(60, ask(19)).await;
    // Sent away it goes at once, unless a game needs it, and comes back when it is asked again.
    let second = engines_of(&home);
    b.engine.expect_opponent(true);
    b.engine.dismiss_opponent().await;
    assert_eq!(engines_of(&home), second);
    b.engine.expect_opponent(false);
    b.engine.dismiss_opponent().await;
    let gone = Instant::now();
    while !engines_of(&home).is_empty() { assert!(gone.elapsed() < Duration::from_secs(5), "it is still there"); tokio::time::sleep(Duration::from_millis(20)).await; }
    assert!(b.engine.status().await.message.is_none());
    within(60, ask(9)).await;
}

fn own_networks() -> EngineSettings {
    let nets = PathBuf::from(std::env::var_os("SIDESTONE_NETS").unwrap());
    EngineSettings { quick_network: Some(nets.join(QUICK)), strong_network: Some(nets.join(STRONG)), human_network: Some(nets.join(HUMAN)), ..Default::default() }
}

/// Tauri's commands need futures that may move between threads. This only has to compile.
#[allow(dead_code)]
fn futures_can_move(e: &Engine, l: &Line) {
    fn send<T: Send>(_: T) {}
    send(e.install("", |_| {}));
    send(e.remove(""));
    send(e.configure(EngineSettings::default()));
    send(e.status());
    send(e.judge(l, Priority::Hint));
    send(e.analyse_game(l, Depth::Quick, Priority::Background, |_, _| {}));
    send(e.choose(l, &Level::Max));
    send(e.final_score(l));
}
