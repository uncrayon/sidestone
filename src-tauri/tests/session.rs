//! The whole app without its window, against a real KataGo. Set SIDESTONE_KATAGO to the program
//! and SIDESTONE_NETS to a folder with the three networks; without them these tests say so and pass.
use serde_json::{Value, json};
use sidestone_core::coach::{CoachMode, HintStep};
use sidestone_core::types::{Color, Depth, Rules, Verdict};
use sidestone_engine::{Included, Judging};
use sidestone_lib::session::{App, Emit, Names, NewGame};
use sidestone_lib::{AnswerStatus, GameView, ThreadEntry};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SHUSAKU: &str = include_str!("../../crates/library/fixtures/shusaku-gennan-1846-09-11.sgf");
const SHUSAKU_2: &str = include_str!("../../crates/library/fixtures/shusaku-gennan-1846-09.sgf");

/// One at a time: each test uses the whole processor.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

type Events = Arc<Mutex<Vec<(String, Value)>>>;

struct Bench { app: Arc<App>, dir: PathBuf, events: Events, _turn: tokio::sync::MutexGuard<'static, ()> }

impl Drop for Bench { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

fn start(dir: &std::path::Path) -> (Arc<App>, Events) {
    start_with(dir, Included::default())
}

fn start_with(dir: &std::path::Path, included: Included) -> (Arc<App>, Events) {
    let events = Arc::new(Mutex::new(vec![]));
    let log = events.clone();
    let emit: Emit = Box::new(move |name, payload| log.lock().unwrap().push((name.to_string(), payload)));
    let app = App::new(&dir.join("config"), &dir.join("data"), included, emit);
    tokio::spawn(app.clone().run());
    (app, events)
}

async fn bench(name: &str) -> Option<Bench> {
    let (Some(exe), Some(nets)) = (std::env::var_os("SIDESTONE_KATAGO"), std::env::var_os("SIDESTONE_NETS").map(PathBuf::from)) else {
        println!("{name}: skipped, set SIDESTONE_KATAGO and SIDESTONE_NETS to run it");
        return None;
    };
    let _turn = TURN.lock().await;
    let dir = std::env::temp_dir().join(format!("sidestone session {name} {}", std::process::id()));
    std::fs::create_dir_all(dir.join("config")).unwrap();
    let settings = json!({ "engine": {
        "path": exe.to_string_lossy(),
        "quickNetwork": nets.join("kata1-b6c96-s175395328-d26788732.txt.gz"),
        "strongNetwork": nets.join("kata1-b18c384nbt-s9996604416-d4316597426.bin.gz"),
        "humanNetwork": nets.join("b18c384nbt-humanv0.bin.gz"),
    } });
    std::fs::write(dir.join("config/settings.json"), settings.to_string()).unwrap();
    let (app, events) = start(&dir);
    Some(Bench { app, dir, events, _turn })
}

/// Looks at the game until `ready` finds what it waits for.
async fn wait<T>(app: &App, seconds: u64, what: &str, ready: impl Fn(&GameView) -> Option<T>) -> T {
    let from = Instant::now();
    loop {
        let view = app.current().expect("a game is open");
        if let Some(found) = ready(&view) {
            println!("{what}: {:.1} s", from.elapsed().as_secs_f64());
            return found;
        }
        assert!(from.elapsed() < Duration::from_secs(seconds), "{what}: not after {seconds} s. The game is at move {} of {}, thinking {}, problem {:?}", view.move_number, view.line_length, view.thinking, view.problem);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn game(size: u8, rank: &str) -> NewGame {
    NewGame { size, you: "black".into(), opponent_rank: rank.into(), handicap: 0, komi: 6.5, rules: Rules::Japanese, coach: CoachMode::Mistakes, names: None }
}

fn two_people(size: u8) -> NewGame {
    NewGame { names: Some(Names { black: "Anna".into(), white: " ".into() }), ..game(size, "") }
}

/// A model that first tries a move with a tool, then answers with one sentence the board supports,
/// one that uses the tool's result, a false one and general advice. Returns its address and the requests.
async fn model() -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut data = vec![];
            let body = loop {
                let mut buf = [0; 16384];
                let got = s.read(&mut buf).await.unwrap();
                data.extend_from_slice(&buf[..got]);
                let text = String::from_utf8_lossy(&data).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                let len: usize = head.to_lowercase().lines().find_map(|l| l.strip_prefix("content-length: ").map(str::to_string)).map_or(0, |l| l.parse().unwrap());
                if body.len() >= len { break serde_json::from_str::<Value>(body).unwrap_or_default() }
            };
            // On a slow computer the engine may not be done when the tool answers. Then it asks once more.
            let looked = body["messages"].as_array().and_then(|m| m.iter().filter(|m| m["role"] == "tool").find_map(|m| {
                let found: Value = serde_json::from_str(m["content"].as_str().unwrap()).unwrap();
                found["engine"]["scoreAfter"].as_f64()
            }));
            let deltas = match looked {
                None => vec![json!({ "tool_calls": [{ "index": 0, "id": "a", "function": { "name": "look_at", "arguments": r#"{"moves":["C3"]}"# } }] })],
                Some(after) => {
                    let score = format!("{}+{:.1}", if after > 0.0 { "B" } else { "W" }, after.abs());
                    let text = format!("[[C3]] is on the board. After it the score is {score}. Your stones at [[H8]] lose 77 points. Strong shape comes first. [[model]]");
                    text.split_inclusive(' ').map(|w| json!({ "content": w })).collect()
                }
            };
            log.lock().unwrap().push(body);
            let events: String = deltas.iter().map(|d| format!("data: {}\n\n", json!({ "choices": [{ "delta": d }] }))).collect();
            s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{events}data: [DONE]\n\n").as_bytes()).await.unwrap();
            s.shutdown().await.unwrap();
        }
    });
    (url, seen)
}

/// Needs no engine: this is what a new computer does with a game from an older one.
#[tokio::test(flavor = "multi_thread")]
async fn an_opponent_who_cannot_move_waits_and_a_game_that_cannot_be_saved_stays_open() {
    let _turn = TURN.lock().await;
    let dir = std::env::temp_dir().join(format!("sidestone session alone {}", std::process::id()));
    let (app, events) = start(&dir);
    let library = app.library().await.unwrap();
    let tree = sidestone_core::sgf::Tree::parse(b"(;SZ[9]PB[Sidestone]PW[You];B[ee])").unwrap();
    let id = library.save(None, &tree).unwrap();
    let notes = json!({ "player": { "you": "white", "rank": "10k" } });
    library.set_sidecar(&id, &sidestone_library::Sidecar { thread: notes, analyses: Value::Null }).unwrap();
    app.open_game(id).await.unwrap();
    // The folder of the games is gone, as on a disk that was pulled out.
    std::fs::rename(dir.join("data/library/games"), dir.join("away")).unwrap();
    std::fs::write(dir.join("data/library/games"), "").unwrap();
    app.play("C3").unwrap();
    wait(&app, 10, "the reason why nobody answers", |v| v.problem.clone()).await;
    events.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_secs(5)).await;
    let count = |name: &str| events.lock().unwrap().iter().filter(|(n, _)| n == name).count();
    assert!(count("game://changed") < 5, "{} changes while nothing happens", count("game://changed"));
    assert_eq!(count("save://failed"), 1);

    let e = app.new_game(game(9, "10k")).await.unwrap_err();
    assert!(e.starts_with("The open game could not be saved"), "{e}");
    assert_eq!(app.current().unwrap().move_number, 2);
    std::fs::remove_file(dir.join("data/library/games")).unwrap();
    std::fs::rename(dir.join("away"), dir.join("data/library/games")).unwrap();
    app.close().await;
    let kept = library.list(&sidestone_library::LibraryQuery { limit: 10, ..Default::default() }).unwrap();
    assert_eq!(kept.games[0].moves, 2);
    // Windows keeps the folder while the library is open in it.
    let _ = std::fs::remove_dir_all(&dir);
}

/// Needs no engine, and must not: two people can always play.
#[tokio::test(flavor = "multi_thread")]
async fn two_people_play_save_and_go_on_with_no_engine_at_all() {
    let _turn = TURN.lock().await;
    let dir = std::env::temp_dir().join(format!("sidestone session pair {}", std::process::id()));
    std::fs::create_dir_all(dir.join("config")).unwrap();
    // Not even one that happens to be installed on this computer.
    std::fs::write(dir.join("config/settings.json"), json!({ "engine": { "path": dir.join("no such program") } }).to_string()).unwrap();
    let (app, _) = start(&dir);
    assert!(app.new_game(game(9, "10k")).await.is_err(), "Sidestone itself cannot play");
    let v = app.new_game(NewGame { handicap: 2, ..two_people(9) }).await.unwrap();
    assert_eq!((v.two_people, v.you, v.opponent.clone(), v.to_play), (true, None, None, Color::White));
    assert_eq!((v.info.black.as_str(), v.info.white.as_str(), v.info.black_rank.as_str()), ("Anna", "White", ""));
    for p in ["E5", "E3", "F6"] {
        let v = app.play(p).unwrap();
        assert!(!v.thinking && v.problem.is_none());
    }
    // The hint says what the board alone shows, or that there is nothing to say.
    let _ = app.hint(HintStep::Area).await.unwrap();
    let tip = app.current().unwrap().node;
    assert!(app.undo(Some((tip, tip + 1))).is_err());
    let v = app.undo(Some((tip, tip))).unwrap();
    assert_eq!((v.move_number, v.to_play), (2, Color::White));
    let id = app.save(false).await.unwrap().unwrap();
    app.close().await;

    let (app, events) = start(&dir);
    let library = app.library().await.unwrap();
    assert!(library.get(&id).unwrap().unfinished);
    let v = app.open_game(id.clone()).await.unwrap();
    assert_eq!((v.two_people, v.ended, v.move_number, v.saved), (true, false, 2, true));
    let seen = app.current().unwrap().node;
    app.play_after("pass", Some(seen)).unwrap();
    assert!(app.play_after("pass", Some(seen)).is_err(), "a double click is one pass");
    let v = app.play("pass").unwrap();
    assert!(v.ended && v.result.is_none() && !v.saved);
    // The game saves itself, and says so: otherwise the review goes on offering to save it.
    events.lock().unwrap().clear();
    wait(&app, 15, "the word that it is saved", |_| events.lock().unwrap().iter().any(|(n, v)| n == "game://changed" && v["saved"] == true).then_some(())).await;
    assert!(!library.get(&id).unwrap().unfinished, "it waits for its count, but nobody can play on");
    let texts: Vec<_> = v.thread.iter().filter_map(|e| match e { ThreadEntry::Note { note, .. } => Some(note.text.as_str()), _ => None }).collect();
    assert_eq!(texts, ["If Black passes too, the game ends and is counted. If not, Black plays on.", "It could not be counted yet. It is counted as soon as the engine runs."]);
    let review = app.review(None).await.unwrap();
    assert_eq!((review.analysed, review.moves.len()), (0, 0));

    // The side to move gives up, whichever it is.
    for (moves, result) in [(&["E5"][..], "B+R"), (&["E5", "C3"][..], "W+R")] {
        app.new_game(two_people(9)).await.unwrap();
        for p in moves { app.play(p).unwrap(); }
        let v = app.resign().unwrap();
        assert_eq!((v.ended, v.result.as_deref()), (true, Some(result)));
        assert!(app.resign().is_err());
    }
    app.close().await;
    assert!(library.list(&sidestone_library::LibraryQuery { limit: 10, ..Default::default() }).unwrap().games.iter().all(|g| !g.unfinished));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(target_os = "linux")]
fn human_runs(b: &Bench) -> bool {
    let home = b.dir.to_string_lossy().into_owned();
    std::fs::read_dir("/proc").unwrap().flatten().any(|e| std::fs::read(e.path().join("cmdline")).is_ok_and(|c| {
        let line = String::from_utf8_lossy(&c);
        line.contains(&home) && line.contains("-human-model")
    }))
}

#[cfg(target_os = "linux")]
async fn until(seconds: u64, what: &str, there: impl Fn() -> bool) {
    let from = Instant::now();
    while !there() {
        assert!(from.elapsed() < Duration::from_secs(seconds), "{what}: not after {seconds} s");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_of_two_people_hear_about_their_blunders_and_the_game_is_counted() {
    let Some(b) = bench("pair").await else { return };
    let app = &b.app;
    // The window for a new game shows Sidestone first and loads its network. Two people need none.
    app.prepare_opponent(Some(9));
    #[cfg(target_os = "linux")]
    until(60, "the human-like network", || human_runs(&b)).await;
    app.new_game(two_people(9)).await.unwrap();
    #[cfg(target_os = "linux")]
    until(10, "room for the others", || !human_runs(&b)).await;
    // Black's first move on the edge is answered at once with one by White.
    for p in ["E5", "E3", "A1", "J9"] { app.play(p).unwrap(); }
    wait(app, 90, "a note for each side", |v| {
        let titles: Vec<_> = v.thread.iter().filter_map(|e| match e {
            ThreadEntry::Note { note, can_take_back: true, .. } if note.verdict >= Some(Verdict::Mistake) => Some(note.title.as_str()),
            _ => None,
        }).collect();
        (titles.contains(&"Black played A1") && titles.contains(&"White played J9")).then_some(())
    }).await;
    assert!(!app.engine.work().0.eq(&0) && app.current().unwrap().move_number == 4, "nobody moved for them");

    // Black takes back the mistake, and White's answer goes with it.
    let v = app.current().unwrap();
    let v = app.undo(Some((v.line[2].node, v.node))).unwrap();
    assert_eq!((v.move_number, v.to_play, v.thread.len()), (2, Color::Black, 0));

    let (url, requests) = model().await;
    let mut settings = app.settings.get();
    (settings.ai.provider, settings.ai.model, settings.ai.local_url) = ("local".into(), Some("m".into()), Some(url));
    app.change_settings(settings).await.unwrap();
    app.ask("Who is ahead?".into()).unwrap();
    wait(app, 60, "the answer", |v| v.thread.iter().any(|e| matches!(e, ThreadEntry::Answer { status: AnswerStatus::Done, .. })).then_some(())).await;
    let sent = json!(*requests.lock().unwrap()).to_string();
    assert!(sent.contains("Two people are playing this game") && !sent.contains("Anna"), "{sent}");

    app.play("pass").unwrap();
    app.play("pass").unwrap();
    let result = wait(app, 90, "the count", |v| v.result.clone().filter(|_| v.ended)).await;
    println!("{result}");
    app.close().await;
}

/// Two models: the first never answers. Both count how often they are asked.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_that_waits_goes_to_the_model_chosen_now_or_to_none() {
    let _turn = TURN.lock().await;
    let dir = std::env::temp_dir().join(format!("sidestone session wording {}", std::process::id()));
    let (app, _) = start(&dir);
    async fn address(answers: bool) -> (String, Arc<Mutex<u32>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(0));
        let count = asked.clone();
        tokio::spawn(async move {
            let mut open = vec![];
            loop {
                let (mut s, _) = listener.accept().await.unwrap();
                let mut buf = [0; 16384];
                let _ = s.read(&mut buf).await;
                *count.lock().unwrap() += 1;
                if answers { let _ = s.write_all(b"HTTP/1.1 500 no\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await; } else { open.push(s) }
            }
        });
        (url, asked)
    }
    let ((old, old_asked), (new, new_asked)) = (address(false).await, address(true).await);
    let choose = |url: &str| {
        let mut s = app.settings.get();
        s.coach = CoachMode::Guided;
        (s.ai.provider, s.ai.model, s.ai.local_url) = ("local".into(), Some("m".into()), Some(url.into()));
        s
    };
    app.change_settings(choose(&old)).await.unwrap();
    // Two blunders of a record that was checked before.
    let library = app.library().await.unwrap();
    let id = library.save(None, &sidestone_core::sgf::Tree::parse(b"(;SZ[9]KM[6.5];B[aa];W[ia];B[ee])").unwrap()).unwrap();
    let at = |score: f64| json!({ "depth": "checked", "network": "n", "visits": 40, "winrate": 0.5, "score": score, "scoreStdev": 1.0, "ownership": vec![0.0; 81], "ownershipStdev": [],
        "candidates": [{ "point": "E5", "visits": 20, "winrate": 0.5, "score": score, "loss": 0.0, "pv": ["E5"] }] });
    let analyses = json!({ "0": at(0.0), "1": at(-30.0), "2": at(0.0), "3": at(0.0) });
    library.set_sidecar(&id, &sidestone_library::Sidecar { thread: json!({}), analyses }).unwrap();
    app.open_game(id).await.unwrap();
    app.step(1).unwrap();
    let until = async |count: &Arc<Mutex<u32>>, n: u32| {
        for _ in 0..200 {
            if *count.lock().unwrap() >= n { return }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("asked {} times, not {n}", count.lock().unwrap());
    };
    until(&old_asked, 1).await;
    let v = app.step(1).unwrap();
    assert_eq!(v.thread.len(), 2, "{:?}", v.thread);
    app.change_settings(choose(&new)).await.unwrap();
    // The first note gives up after 25 seconds, and then the second one has its turn.
    tokio::time::sleep(Duration::from_secs(25)).await;
    until(&new_asked, 1).await;
    assert_eq!(*old_asked.lock().unwrap(), 1);
    app.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_game_with_a_blunder_a_question_and_a_restart() {
    let Some(b) = bench("play").await else { return };
    let app = &b.app;
    app.new_game(game(9, "5k")).await.unwrap();
    app.play("E5").unwrap();
    assert!(app.play("C3").is_err(), "the opponent is to move");
    wait(app, 60, "the opponent's reply", |v| (v.move_number == 2 && !v.thinking).then_some(())).await;
    app.play("A1").unwrap();
    let title = wait(app, 60, "the alarm", |v| {
        v.thread.iter().find_map(|e| match e {
            ThreadEntry::Note { note, can_take_back: true, move_number: 3, .. } if note.verdict >= Some(Verdict::Mistake) => Some(note.title.clone()),
            _ => None,
        })
    }).await;
    assert_eq!(title, "You played A1");
    wait(app, 30, "the reply to the blunder", |v| (v.move_number == 4).then_some(())).await;
    let better = app.show_better(3).unwrap();
    assert!(better.point.is_some_and(|p| p != "A1"));

    let v = app.undo(None).unwrap();
    assert_eq!((v.move_number, v.line_length, v.thread.len(), v.to_play), (2, 2, 0, Color::Black));
    // Whatever was still being worked out about the removed moves stays out.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let v = app.current().unwrap();
    assert_eq!((v.line_length, v.thread.len()), (2, 0));

    let hints = [app.hint(HintStep::Area).await.unwrap(), app.hint(HintStep::Idea).await.unwrap(), app.hint(HintStep::Move).await.unwrap()];
    assert!(hints[0].point.is_none() && hints[1].point.is_none() && !hints[0].text.contains("quick look"));
    let point = hints[2].point.clone().unwrap();
    assert!(!hints[0].text.contains(&point) && !hints[1].text.contains(&point), "{hints:?}");

    let (url, requests) = model().await;
    let mut settings = app.settings.get();
    settings.ai.provider = "local".into();
    settings.ai.model = Some("m".into());
    settings.ai.local_url = Some(url);
    app.change_settings(settings).await.unwrap();
    let id = app.ask("What about the corner?".into()).unwrap();
    assert!(app.ask("And this?".into()).is_err(), "one answer at a time");
    let (text, dropped, sources) = wait(app, 60, "the answer", |v| {
        v.thread.iter().find_map(|e| match e {
            ThreadEntry::Answer { id: i, status, text, dropped, sources, error, .. } if *i == id && *status != AnswerStatus::Streaming => {
                assert_eq!((status, error), (&AnswerStatus::Done, &None));
                Some((text.clone(), *dropped, sources.clone()))
            }
            _ => None,
        })
    }).await;
    println!("{text}");
    assert!(text.starts_with("[[C3]] is on the board. After it the score is ") && text.ends_with(". Strong shape comes first. [[model]]"), "{text}");
    assert!(!text.contains("H8") && dropped == 1);
    assert!(sources[0].label.starts_with("KataGo · ") && sources[1].label == "Read from the board");
    for (name, payload) in b.events.lock().unwrap().iter().filter(|(n, _)| n == "chat://delta") {
        assert!(!payload["text"].as_str().unwrap().contains("H8"), "{name} showed an unchecked sentence");
    }
    assert!(requests.lock().unwrap()[0].to_string().contains("What about the corner?"));

    // Closed and started again, with the game taken from the library.
    let before = app.current().unwrap();
    app.close().await;
    let (again, _) = start(&b.dir);
    let library = again.library().await.unwrap();
    let games = library.list(&sidestone_library::LibraryQuery { limit: 10, ..Default::default() }).unwrap();
    assert_eq!((games.total, games.games[0].moves, games.games[0].analysed), (1, 2, true));
    let v = again.open_game(games.games[0].id.clone()).await.unwrap();
    assert_eq!((&v.board, v.you, v.ended, v.thread.len()), (&before.board, before.you, false, before.thread.len()));
    assert_eq!(v.analysis.unwrap().depth, Depth::Checked);
    again.play("G3").unwrap();
    wait(&again, 60, "the reply after the restart", |v| (v.move_number == 4).then_some(())).await;
    again.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_is_analysed_behind_the_reader_and_only_while_it_is_open() {
    let Some(b) = bench("record").await else { return };
    let app = &b.app;
    let files: Vec<PathBuf> = [("one.sgf", SHUSAKU), ("two.sgf", SHUSAKU_2)].iter().map(|(name, text)| {
        let path = b.dir.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }).collect();
    let library = app.library().await.unwrap();
    let ids = sidestone_library::import::import(&library, &files).unwrap().ids;
    let first = app.open_game(ids[0].clone()).await.unwrap();
    assert_eq!((first.move_number, first.you, first.ended), (0, None, true));
    let total = first.line_length;
    assert!(total > 300);
    wait(app, 90, "the graph of the whole game", |v| v.line.iter().all(|m| m.score_after.is_some()).then_some(())).await;
    // Reading on does not stop the work, and the board in front comes first.
    app.step(126).unwrap();
    let v = app.step(1).unwrap();
    assert_eq!((v.move_number, v.last_move.as_deref()), (127, Some("K11")));
    wait(app, 60, "the check of move 127", |v| v.line[126].verdict).await;
    wait(app, 60, "checks of the moves after it", |v| v.line[127].verdict.and(v.line[128].verdict)).await;
    // A move that was tried is a variation, and the opponent does not answer it.
    app.step(-1).unwrap();
    let v = app.play("A1").unwrap();
    assert!(v.variation && !v.thinking && v.line_length == 127);
    assert_eq!(app.main_line().unwrap().line_length, total);
    let review = app.review(None).await.unwrap();
    assert!(review.analysed >= 3 && review.analysed < review.total && review.total == total, "{} of {}", review.analysed, review.total);

    let second = app.open_game(ids[1].clone()).await.unwrap();
    b.events.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_secs(4)).await;
    let strays = b.events.lock().unwrap().iter().filter(|(n, v)| n == "game://changed" && v["id"] != json!(second.id)).count();
    assert_eq!(strays, 0, "nothing more is heard of the first game");
    // The first one kept what was found out.
    let back = app.open_game(ids[0].clone()).await.unwrap();
    assert!(back.line[126].verdict.is_some() && back.line.iter().all(|m| m.score_after.is_some()));
    app.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_passes_end_the_game_and_it_is_counted() {
    let Some(b) = bench("count").await else { return };
    let app = &b.app;
    // Black holds the left side and White the right one, with nothing left to play.
    let stones = |x: &str| ('1'..='9').map(|y| format!("{x}{y}")).collect::<Vec<_>>();
    let mut moves = stones("D").into_iter().zip(stones("F")).flat_map(|(b, w)| [b, w]).collect::<Vec<_>>();
    moves.extend(stones("E").into_iter().step_by(2));
    let sgf: String = moves.iter().enumerate().map(|(i, p)| {
        let row = b'a' + (b'9' - p.as_bytes()[1]);
        let c = ["B", "W"][i % 2];
        format!(";{c}[{}{}]", p[..1].to_lowercase(), row as char)
    }).collect();
    let library = app.library().await.unwrap();
    let tree = sidestone_core::sgf::Tree::parse(format!("(;SZ[9]KM[6.5]RU[Japanese]{sgf})").as_bytes()).unwrap();
    let id = library.save(None, &tree).unwrap();
    let player = json!({ "player": { "you": "white", "rank": "5k" }, "ended": false, "mainEnd": null, "entries": [] });
    library.set_sidecar(&id, &sidestone_library::Sidecar { thread: player, analyses: json!({}) }).unwrap();
    let v = app.open_game(id).await.unwrap();
    assert_eq!((v.ended, v.to_play), (false, Color::White));
    app.play("pass").unwrap();
    let result = wait(app, 90, "the count", |v| v.result.clone().filter(|_| v.ended)).await;
    println!("{result}");
    assert!(result.starts_with("W+"), "even territory, and White has the komi: {result}");
    let v = app.current().unwrap();
    assert!(v.thread.iter().any(|e| matches!(e, ThreadEntry::Note { note, .. } if note.title == "The game is over")));
    assert!(app.undo(None).is_err());
    app.close().await;
}

/// A record as the background goes through it: the verdicts and losses, the seconds and the strong network's visits.
async fn check_all(b: &Bench, id: &str, judging: Judging) -> (Vec<(Option<Verdict>, f64)>, f64, u64, u64) {
    let mut settings = b.app.settings.get();
    settings.engine.judging = judging;
    b.app.change_settings(settings).await.unwrap();
    let light = judging == Judging::Light;
    b.app.open_game(id.into()).await.unwrap();
    // The first start of the engine is not part of the work.
    wait(&b.app, 60, "the first check", |v| (v.analysis.as_ref()?.depth == Depth::Checked).then_some(())).await;
    let (from, before) = (Instant::now(), b.app.engine.work());
    loop {
        let review = b.app.review(None).await.unwrap();
        let view = b.app.current().unwrap();
        assert_eq!(b.app.engine.pace().light, light);
        assert!(light || view.line.iter().all(|m| m.score_after.is_none() || m.verdict.is_none() || !m.checking));
        if review.total > 0 && review.analysed == review.total { break }
        assert!(from.elapsed() < Duration::from_secs(3600), "{} of {}", review.analysed, review.total);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let seconds = from.elapsed().as_secs_f64();
    let work = b.app.engine.work();
    let view = b.app.current().unwrap();
    assert!(view.line.iter().all(|m| !m.checking));
    (view.line.iter().map(|m| (m.verdict, m.loss.unwrap_or(0.0))).collect(), seconds, work.0 - before.0, work.1 - before.1)
}

/// The thorough and the light way on the same records, each time with an empty memory. Prints how
/// long both take and where they differ.
async fn compare_ways(name: &str, sgf: &str) -> Option<(usize, usize, f64)> {
    let mut got = vec![];
    for judging in [Judging::Thorough, Judging::Light] {
        let b = bench(name).await?;
        let library = b.app.library().await.unwrap();
        let file = b.dir.join("record.sgf");
        std::fs::write(&file, sgf).unwrap();
        let id = sidestone_library::import::import(&library, &[file]).unwrap().ids.remove(0);
        got.push(check_all(&b, &id, judging).await);
        b.app.close().await;
        // The next one must have the computer to itself.
        b.app.engine.restart().await;
    }
    let bad = |v: &(Option<Verdict>, f64)| v.0 >= Some(Verdict::Mistake);
    for (way, (moves, seconds, visits, searches)) in ["thorough", "light"].iter().zip(&got) {
        let of = |x| moves.iter().filter(|m| m.0 == Some(x)).count();
        println!("{name}, {way}: {} moves, {} mistakes, {} blunders, {seconds:.0} s, {visits} visits in {searches} searches", moves.len(), of(Verdict::Mistake), of(Verdict::Blunder));
    }
    let (a, b) = (&got[0].0, &got[1].0);
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if (bad(x) || bad(y)) && x.0 != y.0 { println!("{name}, move {}: thorough {:?} {:.1}, light {:?} {:.1}", i + 1, x.0, x.1, y.0, y.1) }
    }
    let same = a.iter().zip(b).filter(|(x, y)| bad(x) && bad(y)).count();
    Some((a.iter().chain(b).filter(|x| bad(x)).count() - same, same, got[0].2 as f64 / got[1].2 as f64))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_light_way_finds_the_same_large_mistakes_with_less_work() {
    // Moves on the first line in the opening of a small board: Black's 5th and White's 10th.
    let sgf = "(;GM[1]SZ[9]KM[6.5];B[ee];W[gc];B[gd];W[fc];B[aa];W[hd];B[he];W[hc];B[cc];W[ia];B[cg];W[gg];B[fg];W[gf];B[ge];W[fh])";
    let Some((_, same, less)) = compare_ways("light", sgf).await else { return };
    assert!(same >= 2 && less > 1.1, "{same} {less}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_comes_to_its_end_when_the_visits_change_while_it_runs() {
    let Some(b) = bench("visits").await else { return };
    let sgf = "(;GM[1]SZ[9]KM[6.5];B[ee];W[gc];B[gd];W[fc];B[aa];W[hd];B[he];W[hc];B[cc];W[ia];B[cg])";
    let library = b.app.library().await.unwrap();
    let id = library.save(None, &sidestone_core::sgf::Tree::parse(sgf.as_bytes()).unwrap()).unwrap();
    let set = async |visits, judging| {
        let mut settings = b.app.settings.get();
        (settings.engine.checked_visits, settings.engine.judging) = (visits, judging);
        b.app.change_settings(settings).await.unwrap();
    };
    set(40, Judging::Light).await;
    b.app.open_game(id).await.unwrap();
    wait(&b.app, 60, "the first check", |v| (v.analysis.as_ref()?.depth == Depth::Checked).then_some(())).await;
    // Not in step with the checks, so that some run just then.
    for (i, visits) in [100, 20, 40, 100, 20, 60].into_iter().enumerate() {
        b.app.step(1).unwrap();
        tokio::time::sleep(Duration::from_millis(300 + 170 * i as u64)).await;
        set(visits, if i % 3 == 2 { Judging::Thorough } else { Judging::Light }).await;
    }
    for (visits, judging) in [(60, Judging::Light), (60, Judging::Thorough), (30, Judging::Light)] {
        set(visits, judging).await;
        let from = Instant::now();
        loop {
            let review = b.app.review(None).await.unwrap();
            if review.analysed == review.total { break }
            assert!(from.elapsed() < Duration::from_secs(120), "{} of {}", review.analysed, review.total);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        // A quiet moment later the engine has nothing left to do.
        let mut before = b.app.engine.work();
        loop {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let now = b.app.engine.work();
            if now == before { break }
            assert!(from.elapsed() < Duration::from_secs(180), "it goes on for ever");
            before = now;
        }
        let v = b.app.current().unwrap();
        assert!(v.line.iter().all(|m| m.verdict.is_some() && !m.checking));
        assert!(judging == Judging::Light || v.line.iter().all(|m| !m.short));
    }
    b.app.close().await;
}

/// For whole games of your own: SIDESTONE_RECORDS names SGF files, separated as in PATH.
#[tokio::test(flavor = "multi_thread")]
async fn the_light_way_on_whole_records() {
    let Some(files) = std::env::var_os("SIDESTONE_RECORDS") else { return println!("skipped, set SIDESTONE_RECORDS to SGF files to run it") };
    for file in std::env::split_paths(&files) {
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        compare_ways(&name, &std::fs::read_to_string(&file).unwrap()).await;
    }
}

/// The first start of an app with KataGo inside: no settings, no downloads, no internet.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_engine_inside_the_app_draws_the_graph_and_judges_nothing() {
    const QUICK: &str = "kata1-b6c96-s175395328-d26788732.txt.gz";
    let (Some(exe), Some(nets)) = (std::env::var_os("SIDESTONE_KATAGO"), std::env::var_os("SIDESTONE_NETS").map(PathBuf::from)) else {
        return println!("skipped, set SIDESTONE_KATAGO and SIDESTONE_NETS to run it");
    };
    let _turn = TURN.lock().await;
    let dir = std::env::temp_dir().join(format!("sidestone session inside {}", std::process::id()));
    std::fs::create_dir_all(dir.join("files/engine")).unwrap();
    std::os::unix::fs::symlink(exe, dir.join("sidestone-katago")).unwrap();
    std::fs::copy(nets.join(QUICK), dir.join("files/engine").join(QUICK)).unwrap();
    let (app, events) = start_with(&dir, Included::find(&dir, &dir.join("files")));
    let b = Bench { app, dir, events, _turn };

    let status = b.app.engine.status().await;
    assert!(status.assets.iter().filter(|a| a.included).map(|a| a.id.as_str()).eq(["engine-included", "network-quick"]), "{:?}", status.assets);
    assert!(!status.checked_available && !status.human_available);
    // An opponent of a rank needs a download, and it says which one.
    let e = b.app.new_game(game(9, "12k")).await.err().unwrap();
    assert!(e.contains("human-like network"), "{e}");
    b.app.new_game(game(9, "max")).await.unwrap();
    b.app.play("E5").unwrap();
    let view = wait(&b.app, 60, "score, territory and a reply", |v| (v.line_length >= 2 && v.facts.as_ref()?.score.is_some() && v.line.iter().all(|m| m.score_after.is_some())).then(|| v.clone())).await;
    let facts = view.facts.unwrap();
    assert_eq!((facts.depth, view.analysis.unwrap().ownership.len()), (Some(Depth::Quick), 81));
    assert!(view.line.iter().all(|m| m.verdict.is_none()), "the quick network judges no move");
    b.app.close().await;
}
