//! What happens when KataGo does not run, with a small script in its place.
#![cfg(unix)]
use sidestone_core::types::{Depth, Line, Rules};
use sidestone_engine::*;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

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
    let settings = EngineSettings { path: Some(dir.join("katago")), quick_network: Some(dir.join("quick.bin.gz")), strong_network: Some(dir.join("strong.bin.gz")), ..Default::default() };
    Bench { engine: Engine::new(&dir, Included::default(), settings), dir }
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
