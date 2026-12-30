//! Whole answers through `Ai::ask`: against a provider played by a small HTTP server here, and
//! (ignored by default) through the real command-line apps.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use sidestone_ai::{Ai, AnswerEvent, Cancel, Choice, Question, ToolCall, ToolFuture, ToolHost};
use sidestone_core::types::{Color, MoveFacts, Note, Verdict};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Knows one thing that is nowhere in the question.
#[derive(Default)]
struct Host(Mutex<Vec<ToolCall>>);

impl ToolHost for Host {
    fn call<'a>(&'a self, name: &'a str, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            let call = ToolCall::parse(name, &args)?;
            self.0.lock().unwrap().push(call.clone());
            match call {
                ToolCall::Ladder { point } | ToolCall::Group { point } => Ok(json!({
                    "point": point, "inLadder": true, "caught": false,
                    "text": "White runs from the ladder and escapes, because the White stone at H7 is in its way.",
                    "breaker": "H7", "liberties": 2,
                })),
                _ => Err("Not known here. Ask about the ladder at the point.".into()),
            }
        })
    }
}

fn question(text: &str) -> Question {
    let mut board = vec!['.'; 81];
    for (col, row, c) in [(2, 3, 'O'), (1, 3, 'X'), (2, 2, 'X'), (3, 3, 'X'), (7, 7, 'O')] {
        board[(9 - row) * 9 + col] = c;
    }
    Question {
        text: text.into(),
        size: 9,
        board: board.into_iter().collect(),
        to_play: Color::Black,
        you: Some(Color::Black),
        two_people: false,
        over: false,
        level: "12k".into(),
        move_number: 6,
        facts: None,
        last_move: None,
        moves: vec![],
        notes: vec![],
        turns: vec![],
        hints_open: false,
        info: None,
    }
}

fn ai(name: &str) -> Ai {
    let server = format!("examples/tool_server{}", std::env::consts::EXE_SUFFIX);
    let me = std::env::current_exe().unwrap();
    let program = me.ancestors().map(|d| d.join(&server)).find(|p| p.is_file()).expect("cargo test -p sidestone-ai builds it");
    Ai::new(std::env::temp_dir().join(format!("sidestone-ai-test-{name}-{}", std::process::id()))).with_tool_server(program)
}

/// Answers each request with what `reply` makes of its body, and keeps the requests.
async fn provider(reply: impl Fn(usize, &Value) -> String + Send + 'static) -> (Choice, Arc<Mutex<Vec<(String, Value)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    tokio::spawn(async move {
        for n in 0..usize::MAX {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut data = vec![];
            let (head, body) = loop {
                let mut buf = [0; 8192];
                let got = s.read(&mut buf).await.unwrap();
                data.extend_from_slice(&buf[..got]);
                let text = String::from_utf8_lossy(&data).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                let head = head.to_lowercase();
                let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length: ")).map_or(0, |l| l.parse().unwrap());
                if body.len() >= len {
                    break (head, serde_json::from_str::<Value>(body).unwrap_or_default());
                }
            };
            log.lock().unwrap().push((head, body.clone()));
            s.write_all(reply(n, &body).as_bytes()).await.unwrap();
            s.shutdown().await.unwrap();
        }
    });
    (Choice { provider: "local".into(), model: Some("m".into()), local_url: Some(url) }, seen)
}

fn sse(deltas: &[Value]) -> String {
    let events: String = deltas.iter().map(|d| format!("data: {}\n\n", json!({ "choices": [{ "delta": d }] }))).collect();
    format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{events}data: [DONE]\n\n")
}

fn wants(id: &str, name: &str, args: &str) -> Value {
    json!({ "tool_calls": [{ "index": 0, "id": id, "function": { "name": name, "arguments": args } }] })
}

async fn run(ai: &Ai, choice: &Choice, q: &Question, host: Arc<Host>, cancel: &Cancel) -> Vec<AnswerEvent> {
    let mut events = vec![];
    ai.ask(choice, q, host, cancel, &mut |e| events.push(e)).await;
    events
}

fn text(t: &str) -> AnswerEvent {
    AnswerEvent::Text { text: t.into() }
}

#[tokio::test]
async fn an_api_model_looks_up_and_then_answers() {
    let (choice, seen) = provider(|n, _| match n {
        0 => sse(&[json!({ "content": "Let me check." }), wants("a", "ladder", r#"{"point":"c3"}"#)]),
        _ => sse(&[json!({ "content": "It escapes to [[H" }), json!({ "content": "7]]." })]),
    })
    .await;
    let events = run(&ai("tools"), &choice, &question("Is C3 caught?"), Arc::default(), &Cancel::new()).await;
    // The server sends both pieces at once, so a half mark would show here if it were let out.
    assert_eq!(
        events,
        [
            text("Let me check."),
            text(""),
            AnswerEvent::ToolUse { name: "ladder".into(), text: "Reading the ladder at C3".into() },
            text("It escapes to [[H7]]."),
            AnswerEvent::Done { text: "It escapes to [[H7]].".into(), model: "m · local".into() },
        ]
    );
    let seen = seen.lock().unwrap();
    let agent = seen[0].0.lines().find_map(|l| l.strip_prefix("user-agent: ")).unwrap();
    assert_eq!(agent, concat!("sidestone/", env!("CARGO_PKG_VERSION")));
    let messages = seen[1].1["messages"].as_array().unwrap();
    assert_eq!(messages[3]["tool_call_id"], "a");
    assert!(messages[3]["content"].as_str().unwrap().contains("because the White stone at H7"));
}

#[tokio::test]
async fn a_model_that_keeps_looking_is_made_to_answer() {
    let (choice, seen) = provider(|_, body| {
        if body["tool_choice"] == "none" { sse(&[json!({ "content": "I could not check it." })]) } else { sse(&[wants("", "group", r#"{"point":"C3"}"#)]) }
    })
    .await;
    let host = Arc::new(Host::default());
    let events = run(&ai("limit"), &choice, &question("Is C3 alive?"), host.clone(), &Cancel::new()).await;
    assert!(matches!(events.last(), Some(AnswerEvent::Done { text, .. }) if text == "I could not check it."), "{events:?}");
    assert!(host.0.lock().unwrap().len() <= 12);
    assert!(seen.lock().unwrap().len() <= 13);
}

#[tokio::test]
async fn a_model_without_tools_still_answers_from_the_facts() {
    let (choice, seen) = provider(|_, body| {
        if body.get("tools").is_some() {
            "HTTP/1.1 400 Bad Request\r\nconnection: close\r\n\r\n{\"error\":{\"message\":\"m does not support tools\"}}".into()
        } else {
            sse(&[json!({ "content": "I can't check that." })])
        }
    })
    .await;
    let events = run(&ai("plain"), &choice, &question("Is C3 caught?"), Arc::default(), &Cancel::new()).await;
    assert!(matches!(events.last(), Some(AnswerEvent::Done { .. })), "{events:?}");
    let seen = seen.lock().unwrap();
    assert!(seen[1].1["messages"][0]["content"].as_str().unwrap().contains("You can't look anything up"));
}

#[tokio::test]
async fn a_cut_connection_is_a_failure_and_a_stop_is_quick() {
    let cut = "HTTP/1.1 200 OK\r\nconnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"It esc\"}}]}\n\n";
    let (choice, _) = provider(move |_, _| cut.into()).await;
    let events = run(&ai("cut"), &choice, &question("?"), Arc::default(), &Cancel::new()).await;
    assert!(matches!(events.last(), Some(AnswerEvent::Failed { message }) if message.contains("before finishing")), "{events:?}");

    // Sends a beginning and then nothing, as a slow model does.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let choice = Choice { provider: "local".into(), model: Some("m".into()), local_url: Some(format!("http://{}", listener.local_addr().unwrap())) };
    let closed = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        s.write_all(cut.as_bytes()).await.unwrap();
        while s.read(&mut [0; 4096]).await.is_ok_and(|n| n > 0) {}
    });
    let cancel = Cancel::new();
    let (ai, q, mut events) = (ai("stop"), question("?"), vec![]);
    let stop = cancel.clone();
    let mut on = |e: AnswerEvent| {
        if e == text("It esc") {
            stop.cancel();
        }
        events.push(e);
    };
    let ask = ai.ask(&choice, &q, Arc::<Host>::default(), &cancel, &mut on);
    tokio::time::timeout(Duration::from_secs(5), ask).await.expect("did not stop");
    assert_eq!(events, [text("It esc"), AnswerEvent::Stopped]);
    tokio::time::timeout(Duration::from_secs(5), closed).await.expect("the request goes on").unwrap();
}

#[tokio::test]
async fn a_polished_note_falls_back_to_the_template() {
    let (choice, _) = provider(|n, _| sse(&[json!({ "content": if n == 0 { "[[S14]] was already safe, so it gained little." } else { "Play [[R16]] instead." } })])).await;
    let ai = ai("polish");
    let note = Note { move_number: 9, verdict: Some(Verdict::Mistake), title: "Mistake".into(), text: "[[S14]] makes a safe group safer.".into(), sources: vec![] };
    let facts = MoveFacts {
        move_number: 9, color: Color::Black, point: "S14".into(), verdict: Some(Verdict::Mistake), loss: Some(9.0), score_before: None, score_after: None,
        best: None, punish: vec![], motifs: vec![], best_motifs: vec![], captured: 0,
    };
    assert_eq!(ai.polish(&choice, &note, &facts, "12k", false).await.text, "[[S14]] was already safe, so it gained little.");
    assert_eq!(ai.polish(&choice, &note, &facts, "12k", false).await, note);
}

/// The real thing, on the plan of whoever runs it: the answer needs a fact only the tool has.
/// cargo test -p sidestone-ai -- --ignored --nocapture claude_uses_the_tools
async fn uses_the_tools(provider: &str) {
    let host = Arc::new(Host::default());
    let choice = Choice { provider: provider.into(), ..Default::default() };
    let start = std::time::Instant::now();
    let events = run(&ai(provider), &choice, &question("Can I catch the white stone at C3 in a ladder?"), host.clone(), &Cancel::new()).await;
    for e in events.iter().filter(|e| !matches!(e, AnswerEvent::Text { .. })) {
        println!("{e:?}");
    }
    println!("{} text events in {:?}", events.iter().filter(|e| matches!(e, AnswerEvent::Text { .. })).count(), start.elapsed());
    let Some(AnswerEvent::Done { text, .. }) = events.last() else { panic!("no answer") };
    assert!(text.contains("[[H7]]"), "{text}");
    assert!(!host.0.lock().unwrap().is_empty());
}

#[tokio::test]
#[ignore]
async fn claude_uses_the_tools() {
    uses_the_tools("claude").await;
}

#[tokio::test]
#[ignore]
async fn codex_uses_the_tools() {
    uses_the_tools("codex").await;
}
