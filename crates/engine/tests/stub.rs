//! What happens when KataGo does not run, with a small script in its place.
#![cfg(unix)]
use sidestone_core::types::{Color, Depth, Line, Play, Rules};
use sidestone_engine::*;
use std::os::unix::fs::PermissionsExt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Answers every question with a move at E5, unless its network is called "strong".
const HALF: &str = r#"#!/bin/sh
if [ "$1" = version ]; then echo "KataGo v1.19.0"; echo "Using Eigen(CPU) backend"; exit 0; fi
case "$*" in *strong*) echo "a broken network" >&2; exit 1;; esac
echo "Started, ready to begin handling requests" >&2
own=$(yes 0.0 | head -n 81 | paste -sd, -)
while read -r line; do
  id=$(echo "$line" | sed -n 's/.*"id":"\(q[0-9]*\)".*/\1/p')
  [ -n "$id" ] && echo "{\"id\":\"$id\",\"turnNumber\":0,\"moveInfos\":[{\"move\":\"E5\",\"order\":0,\"visits\":200,\"winrate\":0.5,\"scoreLead\":0.0,\"pv\":[\"E5\"]}],\"rootInfo\":{\"visits\":200,\"winrate\":0.5,\"scoreLead\":0.0},\"ownership\":[$own]}"
done
"#;

/// The first one says that it runs and then nothing, except when the file "awake" lies beside it.
/// Notes each start.
const SILENT: &str = r#"#!/bin/sh
if [ "$1" = version ]; then echo "KataGo v1.19.0"; echo "Using Eigen(CPU) backend"; exit 0; fi
here=$(dirname "$0")
echo start >> "$here/starts"
[ "$(wc -l < "$here/starts")" -gt 1 ] && touch "$here/awake"
echo "Started, ready to begin handling requests" >&2
own=$(yes 0.0 | head -n 81 | paste -sd, -)
while read -r line; do
  id=$(echo "$line" | sed -n 's/.*"id":"\(q[0-9]*\)".*/\1/p')
  if [ -f "$here/broken" ]; then rm "$here/broken"; echo "ERROR: Async bot thread failed: larger x or y size" >&2; continue; fi
  [ -n "$id" ] && [ -f "$here/awake" ] && echo "{\"id\":\"$id\",\"turnNumber\":0,\"moveInfos\":[{\"move\":\"E5\",\"order\":0,\"visits\":200,\"winrate\":0.5,\"scoreLead\":0.0,\"pv\":[\"E5\"]}],\"rootInfo\":{\"visits\":200,\"winrate\":0.5,\"scoreLead\":0.0},\"ownership\":[$own]}"
done
"#;

struct Bench { engine: Engine, dir: PathBuf }

impl Drop for Bench { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

fn script(dir: &Path, text: &str) {
    // A new file each time: a program that was just run can't be written over.
    let new = dir.join("katago.new");
    std::fs::write(&new, text).unwrap();
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(new, dir.join("katago")).unwrap();
}

fn bench(name: &str, text: &str) -> Bench {
    let dir = std::env::temp_dir().join(format!("sidestone stub {name} {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for net in ["quick.bin.gz", "strong.bin.gz"] { std::fs::write(dir.join(net), "").unwrap(); }
    script(&dir, text);
    Bench { engine: Engine::new(&dir, Included::default(), settings(&dir)), dir }
}

fn settings(dir: &Path) -> EngineSettings {
    EngineSettings { path: Some(dir.join("katago")), quick_network: Some(dir.join("quick.bin.gz")), strong_network: Some(dir.join("strong.bin.gz")), ..Default::default() }
}

fn empty() -> Line { Line { size: 9, rules: Rules::Japanese, komi: 6.5, setup: vec![], moves: vec![], to_play: sidestone_core::types::Color::Black } }

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_does_not_start_is_not_called_ready() {
    let b = bench("broken", "#!/bin/sh\necho 'libzip.so.5: error while loading shared libraries' >&2\nexit 1\n");
    // Found out by the first question, without anybody asking for the state.
    let e = b.engine.analyse(&empty(), Depth::Quick, Priority::Current).await.unwrap_err();
    assert!(matches!(e, Error::Failed(_)), "{e}");
    let seen = b.engine.watch().borrow().clone();
    assert_eq!(seen.state, EngineState::Failed);
    assert!(seen.message.unwrap().contains("a library is missing"));
    // It keeps saying so until something changes.
    assert_eq!(b.engine.status().await.state, EngineState::Failed);
    script(&b.dir, HALF);
    b.engine.restart().await;
    let s = b.engine.status().await;
    assert_eq!((s.state, s.version.as_deref()), (EngineState::Ready, Some("1.19.0")));
}

/// A program built for a newer processor is ended by the system and writes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn says_so_when_the_processor_is_too_old() {
    let b = bench("illegal", "#!/bin/sh\nkill -ILL $$\n");
    let s = b.engine.status().await;
    assert_eq!(s.state, EngineState::Failed);
    assert!(s.message.as_ref().unwrap().contains("Your processor is too old"), "{:?}", s.message);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_strong_network_that_fails_leaves_the_move_to_the_quick_one() {
    let b = bench("half", HALF);
    let c = b.engine.choose(&empty(), &Level::Max).await.unwrap();
    assert_eq!((c.action, c.label.as_str()), (Action::Play("E5".into()), "Engine, quick network"));
    assert!(!b.engine.status().await.checked_available);
}

fn starts(b: &Bench) -> usize { std::fs::read_to_string(b.dir.join("starts")).unwrap_or_default().lines().count() }

/// Every state the engine was in, while `work` ran.
async fn states<T>(b: &Bench, work: impl Future<Output = T>) -> (T, Vec<EngineStatus>) {
    let mut watch = b.engine.watch();
    let mut seen = vec![];
    tokio::pin!(work);
    loop {
        tokio::select! {
            r = &mut work => return (r, seen),
            _ = watch.changed() => seen.push(watch.borrow_and_update().clone()),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_that_is_alive_but_silent_is_started_again() {
    let b = bench("silent", SILENT);
    b.engine.look_after_every(Duration::from_millis(20));
    let line = empty();
    let a = tokio::time::timeout(Duration::from_secs(20), b.engine.analyse(&line, Depth::Checked, Priority::Current)).await.unwrap().unwrap();
    assert_eq!((a.candidates[0].point.as_str(), starts(&b)), ("E5", 2));
    // KataGo tells of a broken search thread in its log: no need to wait then.
    b.engine.look_after_every(Duration::from_secs(60));
    std::fs::write(b.dir.join("broken"), "").unwrap();
    let line = Line { komi: 0.5, ..empty() };
    tokio::time::timeout(Duration::from_secs(20), b.engine.analyse(&line, Depth::Checked, Priority::Current)).await.unwrap().unwrap();
    assert_eq!(starts(&b), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_engine_is_stopped_without_an_error_and_comes_back_when_asked() {
    let b = bench("idle", SILENT);
    std::fs::write(b.dir.join("awake"), "").unwrap();
    let every = Duration::from_millis(3);
    b.engine.look_after_every(every);
    // It stops after 120 looks. Some systems wake a program later than it asked for, so take their time for a look.
    let start = Instant::now();
    for _ in 0..40 { tokio::time::sleep(every).await }
    let rest = start.elapsed() * 3;
    let line = |i: u32| Line { komi: f64::from(i) + 0.5, ..empty() };
    let ((), seen) = states(&b, async {
        // The pauses go to both sides of the time after which it stops, so questions also come at that moment.
        for i in 0..20 {
            b.engine.analyse(&line(i), Depth::Checked, Priority::Current).await.unwrap();
            tokio::time::sleep(rest * (18 + i) / 20).await;
        }
    }).await;
    assert!(starts(&b) > 3, "it was stopped in between: {}", starts(&b));
    assert!(seen.iter().all(|s| s.state != EngineState::Failed && s.message.is_none() && s.checked_available), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn questions_go_on_when_the_way_of_checking_and_the_board_change() {
    let b = bench("change", SILENT);
    std::fs::write(b.dir.join("awake"), "").unwrap();
    assert!(!b.engine.pace().light);
    let engine = b.engine.clone();
    let settings = settings(&b.dir);
    let turns = tokio::spawn(async move {
        for i in 0..12 {
            engine.configure(EngineSettings { judging: if i % 2 == 0 { Judging::Light } else { Judging::Thorough }, ..settings.clone() }).await;
            assert_eq!(engine.pace().light, i % 2 == 0);
            engine.open_board(if i % 3 == 0 { 9 } else { 19 }, false);
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    });
    let ask = |i: u32, depth, priority| { let e = b.engine.clone(); async move { e.analyse(&Line { komi: f64::from(i) + 0.5, ..empty() }, depth, priority).await } };
    let ((), seen) = states(&b, async {
        for i in 0..40 {
            let (x, y, z) = tokio::join!(ask(i, Depth::First, Priority::Background), ask(i, Depth::First, Priority::Background), ask(i, Depth::Checked, Priority::Current));
            x.unwrap(); y.unwrap(); z.unwrap();
        }
    }).await;
    turns.await.unwrap();
    assert!(seen.iter().all(|s| s.state != EngineState::Failed && s.message.is_none()), "{seen:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_computer_gets_the_light_way_by_itself_and_keeps_it() {
    let b = bench("slow", &SILENT.replace("read -r line; do", "read -r line; do sleep 2.1;"));
    std::fs::write(b.dir.join("awake"), "").unwrap();
    b.engine.open_board(9, false);
    let mut seen = vec![];
    for i in 0..4 {
        b.engine.analyse(&Line { komi: f64::from(i) + 0.5, ..empty() }, Depth::Checked, Priority::Current).await.unwrap();
        seen.push(b.engine.watch().borrow().judging);
    }
    // The first one waited for the start of the engine too, so it does not count.
    assert!(seen[..3].iter().all(|p| *p == Pace::default()), "{seen:?}");
    assert!(seen[3].light && seen[3].seconds.is_some_and(|s| (2.1..3.5).contains(&s)), "{seen:?}");
    let next = Engine::new(&b.dir, Included::default(), settings(&b.dir));
    next.open_board(9, false);
    assert_eq!(next.pace(), seen[3], "known at the next start");
    next.open_board(19, false);
    assert!(next.pace().light && next.pace().seconds.is_none());
    // The person has the last word. Other visits are timed on their own, and until then the way stays,
    // unless they are so few that a check must be fast.
    next.configure(EngineSettings { judging: Judging::Thorough, ..settings(&b.dir) }).await;
    assert!(!next.pace().light);
    next.configure(EngineSettings { checked_visits: 41, ..settings(&b.dir) }).await;
    assert_eq!(next.pace(), Pace { light: true, seconds: None });
    next.configure(EngineSettings { checked_visits: 20, ..settings(&b.dir) }).await;
    assert_eq!(next.pace(), Pace::default());
}

/// Answers all positions of a question at once after three seconds, and tells before how far it is.
const LONG: &str = r#"#!/bin/sh
if [ "$1" = version ]; then echo "KataGo v1.19.0"; echo "Using Eigen(CPU) backend"; exit 0; fi
echo start >> "$(dirname "$0")/starts"
echo "Started, ready to begin handling requests" >&2
own=$(yes 0.0 | head -n 81 | paste -sd, -)
tell() { echo "{\"id\":\"$1\",\"turnNumber\":$2,\"isDuringSearch\":$3,\"moveInfos\":[],\"rootInfo\":{\"visits\":$4,\"winrate\":0.5,\"scoreLead\":0.0},\"ownership\":[$own]}"; }
while read -r line; do
  id=$(echo "$line" | sed -n 's/.*"id":"\(q[0-9]*\)".*/\1/p')
  [ -n "$id" ] || continue
  for i in 1 2 3 4 5 6 7 8 9 10; do
    sleep 0.3
    case "$line" in *reportDuringSearchEvery*) tell "$id" 0 true "$i";; esac
  done
  for turn in 0 1 2; do tell "$id" "$turn" false 16; done
done
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_sweep_of_a_game_is_not_taken_for_a_stuck_engine() {
    let b = bench("sweep", LONG);
    // Without a sign of life it would be ended after 1.2 seconds.
    b.engine.look_after_every(Duration::from_millis(50));
    let mut line = empty();
    line.moves = ["E5", "C3"].iter().zip([Color::Black, Color::White]).map(|(p, color)| Play { color, point: (*p).into() }).collect();
    let seen = std::sync::Mutex::new(vec![]);
    b.engine.analyse_game(&line, Depth::Quick, Priority::Background, |turn, a| seen.lock().unwrap().push((turn, a.visits))).await.unwrap();
    assert_eq!(*seen.lock().unwrap(), [(0, 16), (1, 16), (2, 16)], "only whole searches count");
    assert_eq!(starts(&b), 1);
}
