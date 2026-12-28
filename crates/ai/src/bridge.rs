//! How a command-line app's tool calls reach the running app.
//!
//! The model's app starts this program again as its tool server (MCP over stdin and stdout).
//! That process has no game: it passes each call over a loopback connection to `Bridge`, which
//! the running app opens for one question and closes when the answer ends. The port and a
//! random token are in a file only this user can read; the command line holds just its path.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};

use crate::scratch::{Scratch, random_hex};
use crate::tools::{ToolSpec, Toolbox};

pub const FLAG: &str = "--sidestone-tool-server";

/// A request holds a tool's name and a few points.
const MAX_REQUEST: u64 = 16 << 10;
/// A result as `Toolbox` limits it, with room for JSON escapes.
const MAX_REPLY: u64 = 256 << 10;
/// Messages from the model's app: its greeting is longer than its calls.
const MAX_MESSAGE: u64 = 1 << 20;
const MAX_CONNECTIONS: usize = 4;
/// Time to send the token after connecting.
const HELLO: Duration = Duration::from_secs(5);

/// What the tool server reads at its start.
#[derive(Serialize, Deserialize)]
struct Ticket {
    port: u16,
    token: String,
    tools: Vec<ToolSpec>,
}

#[derive(Serialize, Deserialize)]
struct Hello {
    token: String,
}

#[derive(Serialize, Deserialize)]
struct Call {
    name: String,
    args: Value,
}

/// Compares without telling by its timing how much was right.
fn same(a: &str, b: &str) -> bool {
    let diff = a.bytes().zip(b.bytes()).fold(0u8, |d, (a, b)| std::hint::black_box(d | (a ^ b)));
    a.len() == b.len() && std::hint::black_box(diff) == 0
}

/// The listener for one question. Dropping it closes it and every connection.
pub struct Bridge {
    accepting: JoinHandle<()>,
    /// The file that lets a tool server in.
    pub ticket: PathBuf,
}

impl Bridge {
    pub async fn open(tools: Arc<Toolbox>, scratch: &Scratch) -> Result<Bridge, String> {
        let fail = |e: std::io::Error| format!("Could not open the coach's tools: {e}");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.map_err(fail)?;
        let port = listener.local_addr().map_err(fail)?.port();
        let token = random_hex()?;
        let ticket = serde_json::to_string(&Ticket { port, token: token.clone(), tools: tools.specs() }).map_err(|e| e.to_string())?;
        let ticket = scratch.file("tools.json", &ticket)?;
        let token: Arc<str> = token.into();
        let accepting = tokio::spawn(async move {
            // Dropped with this task, which ends the connections too.
            let mut open = JoinSet::new();
            loop {
                tokio::select! {
                    Some(_) = open.join_next() => {}
                    c = listener.accept(), if open.len() < MAX_CONNECTIONS => match c {
                        Ok((stream, _)) => {
                            open.spawn(serve(stream, token.clone(), tools.clone()));
                        }
                        // Such as too many open files: give it a moment.
                        Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                    },
                }
            }
        });
        Ok(Bridge { accepting, ticket })
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

/// One line of at most `max` bytes; None at the end, or for a longer line.
pub async fn read_line<R: tokio::io::AsyncBufRead + Unpin>(from: &mut R, max: u64) -> Option<Vec<u8>> {
    let mut line = vec![];
    from.take(max).read_until(b'\n', &mut line).await.ok()?;
    (line.last() == Some(&b'\n')).then_some(line)
}

async fn serve(stream: tokio::net::TcpStream, token: Arc<str>, tools: Arc<Toolbox>) {
    let (read, mut write) = stream.into_split();
    let mut read = tokio::io::BufReader::new(read);
    let hello = tokio::time::timeout(HELLO, read_line(&mut read, 256)).await.ok().flatten();
    let known = hello.and_then(|l| serde_json::from_slice::<Hello>(&l).ok()).is_some_and(|h| same(&h.token, &token));
    if !known {
        return;
    }
    while let Some(line) = read_line(&mut read, MAX_REQUEST).await {
        let Ok(call) = serde_json::from_slice::<Call>(&line) else { return };
        let reply = format!("{}\n", json!(tools.call(&call.name, &call.args).await));
        if write.write_all(reply.as_bytes()).await.is_err() {
            return;
        }
    }
}

// --- The tool server's side: a small program without async -----------------------------------

const VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

struct Line {
    stream: BufReader<TcpStream>,
}

impl Line {
    fn open(ticket: &Ticket) -> std::io::Result<Line> {
        let stream = TcpStream::connect_timeout(&SocketAddrV4::new(Ipv4Addr::LOCALHOST, ticket.port).into(), HELLO)?;
        // A little over the running app's own limit for one call.
        stream.set_read_timeout(Some(Duration::from_secs(55)))?;
        let mut line = Line { stream: BufReader::new(stream) };
        line.send(&Hello { token: ticket.token.clone() })?;
        Ok(line)
    }

    fn send(&mut self, message: &impl Serialize) -> std::io::Result<()> {
        let text = format!("{}\n", serde_json::to_string(message)?);
        self.stream.get_mut().write_all(text.as_bytes())
    }

    fn call(&mut self, name: &str, args: &Value) -> std::io::Result<Result<String, String>> {
        self.send(&Call { name: name.into(), args: args.clone() })?;
        let mut line = vec![];
        (&mut self.stream).take(MAX_REPLY).read_until(b'\n', &mut line)?;
        Ok(serde_json::from_slice(&line)?)
    }
}

/// Answers one JSON-RPC message from the model's app, or None for a notification.
fn handle(msg: &Value, tools: &[ToolSpec], call: &mut dyn FnMut(&str, &Value) -> Result<String, String>) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let refuse = |code: i32, why: &str| Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": why } }));
    let result = match msg["method"].as_str().unwrap_or_default() {
        "initialize" => {
            let asked = msg["params"]["protocolVersion"].as_str().unwrap_or_default();
            json!({
                "protocolVersion": if VERSIONS.contains(&asked) { asked } else { "2025-06-18" },
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "sidestone", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Look things up in the Go game that is open in Sidestone. Nothing here changes the game.",
            })
        }
        "ping" => json!({}),
        "tools/list" => {
            let list: Vec<Value> = tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name, "description": t.description, "inputSchema": t.input_schema,
                        // Codex runs a tool without asking only if it says it changes nothing.
                        "annotations": { "title": t.title, "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false },
                    })
                })
                .collect();
            json!({ "tools": list })
        }
        "tools/call" => {
            let name = msg["params"]["name"].as_str().unwrap_or_default();
            if !tools.iter().any(|t| t.name == name) {
                return refuse(-32602, "Unknown tool.");
            }
            let (text, wrong) = match call(name, &msg["params"]["arguments"]) {
                Ok(t) => (t, false),
                Err(t) => (t, true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": wrong })
        }
        _ => return refuse(-32601, "Not supported."),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn run(ticket: PathBuf) -> Result<(), String> {
    let gone = |e: std::io::Error| format!("Sidestone is not answering: {e}");
    let bytes = std::fs::read(ticket).map_err(gone)?;
    let ticket: Ticket = serde_json::from_slice(&bytes).map_err(|_| "Sidestone's tool file is damaged.")?;
    let mut line = Line::open(&ticket).map_err(gone)?;
    let mut call = |name: &str, args: &Value| {
        line.call(name, args).unwrap_or_else(|_| Err("Sidestone is not answering. Answer without this, and say you could not check it.".into()))
    };
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    loop {
        let mut message = vec![];
        (&mut stdin).take(MAX_MESSAGE).read_until(b'\n', &mut message).map_err(|e| e.to_string())?;
        if message.is_empty() {
            return Ok(());
        }
        if message.last() != Some(&b'\n') && message.len() as u64 == MAX_MESSAGE {
            return Err("A message was too long.".into());
        }
        let Ok(message) = serde_json::from_slice::<Value>(&message) else { continue };
        if let Some(reply) = handle(&message, &ticket.tools, &mut call)
            && writeln!(stdout, "{reply}").and_then(|_| stdout.flush()).is_err()
        {
            return Ok(());
        }
    }
}

/// Runs the tool server if this program was started as one, and returns its exit code. `main`
/// calls this before anything else; None means start the app.
pub fn tool_server_main() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != FLAG {
        return None;
    }
    let result = args.next().ok_or("The tool file is missing.".to_string()).and_then(|p| run(p.into()));
    Some(match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{ToolFuture, ToolHost};
    use std::process::Stdio;
    use tokio::net::TcpStream;

    struct Host;
    impl ToolHost for Host {
        fn call<'a>(&'a self, name: &'a str, args: Value) -> ToolFuture<'a> {
            Box::pin(async move { if name == "ladder" { Ok(json!({ "caught": true, "at": args["point"] })) } else { Err("There is no move 400.".into()) } })
        }
    }

    async fn bridge() -> (Bridge, Scratch) {
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let scratch = Scratch::new().unwrap();
        (Bridge::open(Arc::new(Toolbox::new(Arc::new(Host), tx)), &scratch).await.unwrap(), scratch)
    }

    fn ticket(b: &Bridge) -> Ticket {
        serde_json::from_slice(&std::fs::read(&b.ticket).unwrap()).unwrap()
    }

    /// The real tool server, started as the model's app starts it, reaches a host living here.
    #[tokio::test]
    async fn a_tool_server_process_reaches_the_running_app() {
        let name = format!("examples/tool_server{}", std::env::consts::EXE_SUFFIX);
        let me = std::env::current_exe().unwrap();
        let program = me.ancestors().map(|d| d.join(&name)).find(|p| p.is_file()).expect("cargo test -p sidestone-ai builds it");
        let (b, _scratch) = bridge().await;
        let mut child = tokio::process::Command::new(program)
            .arg(FLAG)
            .arg(&b.ticket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = tokio::io::BufReader::new(child.stdout.take().unwrap());
        let mut ask = async |m: Value| -> Value {
            stdin.write_all(format!("{m}\n").as_bytes()).await.unwrap();
            serde_json::from_slice(&read_line(&mut stdout, MAX_REPLY).await.unwrap()).unwrap()
        };
        let hello = ask(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } })).await;
        assert_eq!(hello["result"]["protocolVersion"], "2025-03-26");
        let list = ask(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).await;
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 6);
        let call = |id: u32, name: &str, args: Value| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } });
        let r = ask(call(2, "ladder", json!({ "point": "c4" }))).await;
        assert_eq!(r["result"]["content"][0]["text"], r#"{"at":"C4","caught":true}"#);
        let r = ask(call(3, "move", json!({ "number": 400 }))).await;
        assert_eq!((&r["result"]["isError"], &r["result"]["content"][0]["text"]), (&json!(true), &json!("There is no move 400.")));
        // The answer ended: the server says so instead of hanging.
        drop(b);
        let r = ask(call(4, "ladder", json!({ "point": "c4" }))).await;
        assert_eq!(r["result"]["isError"], true);
        drop(ask);
        drop(stdin);
        assert!(child.wait().await.unwrap().success());
    }

    async fn talk(port: u16, lines: &[&str]) -> Option<Vec<u8>> {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.ok()?;
        for l in lines {
            // The other side may hang up before reading everything.
            let _ = s.write_all(format!("{l}\n").as_bytes()).await;
        }
        let mut s = tokio::io::BufReader::new(s);
        tokio::time::timeout(Duration::from_secs(3), read_line(&mut s, MAX_REPLY)).await.expect("no hang-up")
    }

    #[tokio::test]
    async fn only_the_token_opens_the_bridge_and_only_until_the_answer_ends() {
        let (b, _scratch) = bridge().await;
        let t = ticket(&b);
        let call = r#"{"name":"ladder","args":{"point":"C4"}}"#;
        let hello = |token: &str| json!({ "token": token }).to_string();
        assert!(talk(t.port, &[&hello(&t.token), call]).await.is_some());
        assert_eq!(t.token.len(), 64);
        assert!(talk(t.port, &[&hello(&t.token[..63]), call]).await.is_none());
        assert!(talk(t.port, &[&hello(""), call]).await.is_none());
        assert!(talk(t.port, &[call]).await.is_none());
        assert!(talk(t.port, &[&hello(&t.token), &"x".repeat(100_000)]).await.is_none(), "too long a request");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&b.ticket), mode(b.ticket.parent().unwrap())), (0o600, 0o700));
        }
        drop(b);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, t.port)).await.is_err());
    }
}
