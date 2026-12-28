//! ChatGPT through Codex CLI, on the person's own plan.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;

use crate::bridge::{self, Bridge};
use crate::cli::{self, Running, ToolServer};
use crate::scratch::Scratch;
use crate::{AiProvider, AnswerEvent, ModelName, Request, Texts};

const SIGN_IN: &str = "Codex isn't signed in on this computer. Run `codex login` in a terminal, then ask again.";

/// Codex features that stay off: no way to run commands, browse, use apps or start other
/// agents. `code_mode_host` stays on: tools can run through it, and with the shell off it has
/// no file or process access.
const OFF: &[&str] = &[
    "shell_tool",
    "unified_exec",
    "multi_agent",
    "image_generation",
    "goals",
    "plugins",
    "hooks",
    "apps",
    "browser_use",
    "browser_use_external",
    "in_app_browser",
    "computer_use",
    "view_image",
];

/// Without these switches a model could read files. Codex 0.144 looks at pictures on the disk and
/// has no switch for it.
const MUST_BE_OFF: &[&str] = &["shell_tool", "view_image"];
const TOO_OLD: &str = "Sidestone can't switch off everything this version of Codex may do on your computer. Update Codex, then ask again.";

/// Codex stops at the name of a feature it does not have, so only those it lists are named.
async fn features_off(bin: &Path) -> Option<Vec<String>> {
    let out = cli::output(bin, &["features", "list"]).await.filter(|o| o.status.success())?;
    switches(&String::from_utf8_lossy(&out.stdout))
}

/// The switches for the features in this list, or None when one that must be off is not there.
fn switches(list: &str) -> Option<Vec<String>> {
    let known: Vec<&str> = list.lines().filter_map(|l| l.split_whitespace().next()).collect();
    let off = OFF.iter().filter(|f| known.contains(f)).flat_map(|f| ["--disable".to_string(), f.to_string()]).collect();
    MUST_BE_OFF.iter().all(|f| known.contains(f)).then_some(off)
}

pub async fn status() -> AiProvider {
    let mut p = AiProvider {
        id: "codex".into(),
        name: "ChatGPT".into(),
        kind: "plan".into(),
        state: "missing".into(),
        detail: Some("Uses your ChatGPT plan. Install Codex, then run `codex login` in a terminal.".into()),
        models: vec![],
        key_url: None,
        key_hint: None,
    };
    let Some(bin) = cli::find("codex").await else { return p };
    let signed_in = cli::output(&bin, &["login", "status"]).await.is_some_and(|o| {
        let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        o.status.success() && text.contains("Logged in")
    });
    if signed_in && features_off(&bin).await.is_none() {
        (p.state, p.detail) = ("tooOld".into(), Some(TOO_OLD.into()));
    } else if signed_in {
        p.state = "ready".into();
        p.detail = Some("Uses your ChatGPT plan through Codex".into());
        p.models = tokio::time::timeout(Duration::from_secs(30), models(&bin)).await.ok().flatten().unwrap_or_default();
    } else {
        p.state = "signedOut".into();
        p.detail = Some("Uses your ChatGPT plan. Run `codex login` in a terminal to sign in.".into());
    }
    p
}

/// The models the person's plan offers, from Codex's app server.
async fn models(bin: &Path) -> Option<Vec<ModelName>> {
    let scratch = Scratch::new().ok()?;
    let mut cmd = cli::command(bin);
    cmd.args(flags_without_servers(bin).await?).arg("app-server").current_dir(&scratch.work);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut app = Running::start(&mut cmd).ok()?;
    let (mut stdin, mut stdout, _) = app.pipes();
    let client = json!({ "name": "sidestone", "title": "Sidestone", "version": env!("CARGO_PKG_VERSION") });
    let requests = [
        vec![json!({ "id": 1, "method": "initialize", "params": { "clientInfo": client } })],
        vec![json!({ "method": "initialized" }), json!({ "id": 2, "method": "model/list", "params": { "includeHidden": false } })],
    ];
    let mut reply = Value::Null;
    for (i, batch) in requests.iter().enumerate() {
        for r in batch {
            stdin.write_all(format!("{r}\n").as_bytes()).await.ok()?;
        }
        loop {
            let v: Value = serde_json::from_slice(&bridge::read_line(&mut stdout, 1 << 20).await?).unwrap_or_default();
            if v["id"] == i as u64 + 1 && v.get("method").is_none() {
                reply = v;
                break;
            }
        }
    }
    let list = reply["result"]["data"].as_array()?;
    let model = |m: &Value| {
        let id = m["id"].as_str().filter(|id| !id.is_empty() && m["hidden"] != true)?;
        Some(ModelName { id: id.into(), name: m["displayName"].as_str().filter(|n| !n.is_empty()).unwrap_or(id).into() })
    };
    Some(list.iter().filter_map(model).collect())
}

/// `app-server` can't skip the person's own config the way `exec --ignore-user-config` does,
/// so each MCP server in it is switched off by name. None unless Codex then lists none as on.
async fn flags_without_servers(bin: &Path) -> Option<Vec<String>> {
    let mut flags = features_off(bin).await?;
    for name in servers_on(bin, &flags).await? {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return None;
        }
        flags.extend(["-c".into(), format!("mcp_servers.{name}.enabled=false")]);
    }
    servers_on(bin, &flags).await?.is_empty().then_some(flags)
}

async fn servers_on(bin: &Path, flags: &[String]) -> Option<Vec<String>> {
    let args: Vec<&str> = flags.iter().map(String::as_str).chain(["mcp", "list", "--json"]).collect();
    let out = cli::output(bin, &args).await.filter(|o| o.status.success())?;
    let servers: Vec<Value> = serde_json::from_slice(&out.stdout).ok()?;
    Some(servers.iter().filter(|s| s["enabled"] != false).map(|s| s["name"].as_str().unwrap_or_default().to_string()).collect())
}

pub async fn ask(r: &Request, model: Option<&str>, program: Option<&Path>, out: &Texts) -> Result<String, String> {
    let bin = cli::find("codex").await.ok_or("Codex isn't installed on this computer. Install it, or choose another model in Settings.")?;
    let off = features_off(&bin).await.ok_or(TOO_OLD)?;
    let scratch = Scratch::new()?;
    let bridge = match &r.tools {
        Some(t) => Some(Bridge::open(t.clone(), &scratch).await?),
        None => None,
    };
    let mut cmd = cli::command(&bin);
    cmd.args(["exec", "--json", "--ephemeral", "--skip-git-repo-check", "--ignore-user-config", "--sandbox", "read-only", "--cd"])
        .arg(&scratch.work)
        .args(["-c", "approval_policy=\"never\"", "-c", "web_search=\"disabled\""])
        .args(["-c", if r.quick { "model_reasoning_effort=\"low\"" } else { "model_reasoning_effort=\"medium\"" }])
        .args(off);
    if let Some(b) = &bridge {
        cmd.args(server_flags(&ToolServer::new(b, program)?));
    }
    if let Some(m) = model {
        cmd.args(["--model", m]);
    }
    cmd.arg("-");
    let prompt = format!("{}\n\n{}", r.system, r.prompt);
    let mut parser = Stream::default();
    let stderr = cli::run(cmd, &scratch.work, &prompt, |line| {
        if parser.feed(line)? {
            let _ = out.send(AnswerEvent::Text { text: parser.text() });
        }
        Ok(parser.finished)
    })
    .await?;
    if !parser.finished {
        return Err(failed(stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default()));
    }
    Ok(parser.text())
}

/// `-c` settings that give Codex the coach's tools. JSON strings are valid TOML ones here.
fn server_flags(s: &ToolServer) -> Vec<String> {
    let text = |s: &str| Value::from(s).to_string();
    let mut flags = vec![];
    let mut set = |key: &str, value: String| flags.extend(["-c".to_string(), format!("mcp_servers.sidestone_coach.{key}={value}")]);
    set("command", text(&s.command.to_string_lossy()));
    set("args", format!("[{}]", s.args.iter().map(|a| text(a)).collect::<Vec<_>>().join(",")));
    for (k, v) in &s.env {
        set(&format!("env.{k}"), text(v));
    }
    flags
}

/// `codex exec --json`
#[derive(Default)]
struct Stream {
    messages: Vec<(String, String)>,
    finished: bool,
}

impl Stream {
    fn text(&self) -> String {
        self.messages.iter().map(|(_, t)| t.as_str()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
    }

    /// Reads one line; true when the text changed.
    fn feed(&mut self, line: &str) -> Result<bool, String> {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return Ok(false) };
        let item = &v["item"];
        match (v["type"].as_str(), item["type"].as_str()) {
            (Some("item.started" | "item.updated" | "item.completed"), Some("agent_message")) => {
                // Codex marks its working notes; they are not the answer.
                if item["phase"] == "commentary" {
                    return Ok(false);
                }
                let id = item["id"].as_str().unwrap_or_default();
                let text = item["text"].as_str().unwrap_or_default().to_string();
                match self.messages.iter_mut().find(|(i, _)| i == id) {
                    Some(m) => m.1 = text,
                    None => self.messages.push((id.into(), text)),
                }
                Ok(true)
            }
            // Without a mark, what came before a lookup was a lead-in.
            (Some("item.started"), Some("mcp_tool_call")) if !self.messages.is_empty() => {
                self.messages.clear();
                Ok(true)
            }
            (Some("turn.completed"), _) => {
                self.finished = true;
                Ok(false)
            }
            (Some("turn.failed"), _) => Err(failed(v["error"]["message"].as_str().unwrap_or_default())),
            // "Reconnecting... 1/5": it tries again by itself.
            (Some("error"), _) if v["message"].as_str().is_some_and(|m| m.starts_with("Reconnecting")) => Ok(false),
            (Some("error"), _) => Err(failed(v["message"].as_str().unwrap_or_default())),
            _ => Ok(false),
        }
    }
}

fn failed(detail: &str) -> String {
    let lower = detail.to_lowercase();
    if ["not logged in", "codex login", "401", "unauthorized"].iter().any(|w| lower.contains(w)) {
        return SIGN_IN.into();
    }
    match detail.trim() {
        "" => "Codex stopped before finishing its answer. Ask again.".into(),
        d => format!("Codex couldn't answer: {}", d.chars().take(300).collect::<String>()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_off_only_what_this_codex_has_and_never_runs_without_the_locks() {
        // As `codex features list` prints them.
        let line = |name: &str| format!("{name:<40}  stable             true\n");
        let new: String = ["apps", "code_mode_host", "shell_tool", "view_image"].map(line).concat();
        assert_eq!(switches(&new).unwrap().join(" "), "--disable shell_tool --disable apps --disable view_image");
        for old in ["", "error: unrecognized subcommand", &["apps", "shell_tool"].map(line).concat()] {
            assert_eq!(switches(old), None, "{old}");
        }
    }

    #[test]
    fn keeps_the_answer_and_drops_notes_and_lead_ins() {
        let mut s = Stream::default();
        for l in [
            r#"{"type":"thread.started","thread_id":"x"}"#,
            r#"{"type":"item.completed","item":{"id":"item_0","type":"error","message":"Code Mode is unavailable"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_1","type":"agent_message","text":"I'll read the ladder."}}"#,
            r#"{"type":"item.started","item":{"id":"item_2","type":"mcp_tool_call","tool":"ladder","arguments":{"point":"R16"}}}"#,
            r#"{"type":"item.completed","item":{"id":"item_3","type":"agent_message","text":"Almost done.","phase":"commentary"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_4","type":"agent_message","text":"It escapes.","phase":"final_answer"}}"#,
        ] {
            s.feed(l).unwrap();
        }
        assert_eq!((s.text().as_str(), s.finished), ("It escapes.", false));
        s.feed(r#"{"type":"turn.completed","usage":{}}"#).unwrap();
        assert!(s.finished);
        assert_eq!(s.feed(r#"{"type":"turn.failed","error":{"message":"401 Unauthorized"}}"#), Err(SIGN_IN.into()));
    }
}
