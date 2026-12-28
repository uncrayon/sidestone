//! Claude through Claude Code, on the person's own plan.

use std::path::Path;

use serde_json::{Value, json};

use crate::bridge::Bridge;
use crate::cli::{self, ToolServer};
use crate::scratch::Scratch;
use crate::{AiProvider, AnswerEvent, ModelName, Request, Texts};

/// Names Claude Code takes for its latest models.
pub const MODELS: &[(&str, &str)] = &[("sonnet", "Claude Sonnet"), ("opus", "Claude Opus"), ("haiku", "Claude Haiku"), ("fable", "Claude Fable")];

const SERVER: &str = "sidestone";
const SIGN_IN: &str = "Claude isn't signed in on this computer. Run `claude auth login` in a terminal, then ask again.";

pub async fn status() -> AiProvider {
    let mut p = AiProvider {
        id: "claude".into(),
        name: "Claude".into(),
        kind: "plan".into(),
        state: "missing".into(),
        detail: Some("Uses your Claude plan. Install Claude Code, then run `claude auth login` in a terminal.".into()),
        models: MODELS.iter().map(|(id, name)| ModelName { id: id.to_string(), name: name.to_string() }).collect(),
        key_url: None,
        key_hint: None,
    };
    let Some(bin) = cli::find("claude").await else { return p };
    let auth = cli::output(&bin, &["auth", "status", "--json"]).await;
    let signed_in = auth.and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok()).is_some_and(|v| v["loggedIn"] == true);
    (p.state, p.detail) = if signed_in {
        ("ready".into(), Some("Uses your Claude plan through Claude Code".into()))
    } else {
        ("signedOut".into(), Some("Uses your Claude plan. Run `claude auth login` in a terminal to sign in.".into()))
    };
    p
}

pub async fn ask(r: &Request, model: Option<&str>, program: Option<&Path>, out: &Texts) -> Result<String, String> {
    let bin = cli::find("claude").await.ok_or("Claude Code isn't installed on this computer. Install it, or choose another model in Settings.")?;
    let scratch = Scratch::new()?;
    let bridge = match &r.tools {
        Some(t) => Some(Bridge::open(t.clone(), &scratch).await?),
        None => None,
    };
    let mut cmd = cli::command(&bin);
    cmd.args(["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages"])
        // Nothing from the person's own setup: no MCP servers, hooks, plugins or saved sessions,
        // and none of the built-in tools.
        .args(["--strict-mcp-config", "--setting-sources", "", "--disable-slash-commands", "--no-session-persistence"])
        .args(["--permission-mode", "dontAsk", "--tools", ""])
        .args(["--effort", if r.quick { "low" } else { "medium" }])
        // From a file: Windows can't pass a multi-line argument to npm's claude.cmd.
        .arg("--system-prompt-file")
        .arg(scratch.file("system.md", &r.system)?);
    if let (Some(b), Some(t)) = (&bridge, &r.tools) {
        let s = ToolServer::new(b, program)?;
        let env: serde_json::Map<String, Value> = s.env.into_iter().map(|(k, v)| (k, v.into())).collect();
        let config = json!({ "mcpServers": { SERVER: { "type": "stdio", "command": s.command, "args": s.args, "env": env } } });
        let allowed: Vec<String> = t.specs().iter().map(|t| format!("mcp__{SERVER}__{}", t.name)).collect();
        cmd.arg("--mcp-config").arg(scratch.file("mcp.json", &config.to_string())?).args(["--allowedTools", &allowed.join(",")]);
    }
    if let Some(m) = model {
        cmd.args(["--model", m]);
    }
    let mut parser = Stream::default();
    cli::run(cmd, &scratch.work, &r.prompt, |line| {
        if parser.feed(line)? {
            let _ = out.send(AnswerEvent::Text { text: parser.text.clone() });
        }
        Ok(parser.finished)
    })
    .await?;
    if !parser.finished {
        return Err("Claude stopped before finishing its answer. Ask again.".into());
    }
    Ok(parser.text)
}

/// `claude -p --output-format stream-json --verbose --include-partial-messages`
#[derive(Default)]
struct Stream {
    text: String,
    /// Where the current model turn's text starts in `text`.
    turn_from: usize,
    finished: bool,
}

impl Stream {
    /// Reads one line; true when the text changed.
    fn feed(&mut self, line: &str) -> Result<bool, String> {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return Ok(false) };
        let e = &v["event"];
        match (v["type"].as_str(), e["type"].as_str()) {
            (Some("stream_event"), Some("message_start")) => self.turn_from = self.text.len(),
            (Some("stream_event"), Some("content_block_start")) => {
                let tool = matches!(e["content_block"]["type"].as_str(), Some("tool_use" | "server_tool_use"));
                // Text just before a tool call is a lead-in ("Let me check"), not the answer.
                if tool && self.text.len() > self.turn_from {
                    self.text.truncate(self.turn_from);
                    return Ok(true);
                }
            }
            (Some("stream_event"), Some("content_block_delta")) if e["delta"]["type"] == "text_delta" => {
                let more = e["delta"]["text"].as_str().unwrap_or_default();
                // A new turn after a tool: keep its text apart from the last one.
                if !more.is_empty() && self.turn_from > 0 && self.text.len() == self.turn_from {
                    self.text.push_str("\n\n");
                }
                self.text.push_str(more);
                return Ok(!more.is_empty());
            }
            (Some("assistant"), _) => {
                if let Some(kind) = v["error"].as_str() {
                    let detail = v["message"]["content"][0]["text"].as_str().unwrap_or(kind);
                    return Err(if kind == "authentication_failed" { SIGN_IN.into() } else { failed(detail) });
                }
            }
            (Some("result"), _) => {
                self.finished = true;
                let result = v["result"].as_str().unwrap_or_default();
                if v["is_error"] == true {
                    return Err(failed(result));
                }
                if self.text.trim().is_empty() && !result.is_empty() {
                    self.text = result.into();
                    return Ok(true);
                }
            }
            _ => {}
        }
        Ok(false)
    }
}

fn failed(detail: &str) -> String {
    let lower = detail.to_lowercase();
    if ["authenticate", "log in", "/login"].iter().any(|w| lower.contains(w)) {
        return SIGN_IN.into();
    }
    match detail.trim() {
        "" => "Claude couldn't answer. Ask again.".into(),
        d => format!("Claude couldn't answer: {}", d.chars().take(300).collect::<String>()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(lines: &[&str]) -> (Vec<Result<String, String>>, Stream) {
        let mut s = Stream::default();
        let mut seen = vec![];
        for l in lines {
            match s.feed(l) {
                Ok(true) => seen.push(Ok(s.text.clone())),
                Ok(false) => {}
                Err(e) => seen.push(Err(e)),
            }
        }
        (seen, s)
    }

    #[test]
    fn streams_text_and_drops_lead_ins_to_tools() {
        let (seen, s) = play(&[
            r#"{"type":"system","subtype":"init"}"#,
            r#"{"type":"stream_event","event":{"type":"message_start"}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Let me check."}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"tool_use","name":"mcp__sidestone__ladder"}}}"#,
            r#"{"type":"stream_event","event":{"type":"message_start"}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"No, "}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"[[R16]] escapes."}}}"#,
            r#"{"type":"result","is_error":false,"result":"No, [[R16]] escapes."}"#,
        ]);
        assert_eq!(seen, ["Let me check.", "", "No, ", "No, [[R16]] escapes."].map(|t| Ok(t.to_string())));
        assert!(s.finished);
    }

    #[test]
    fn an_expired_sign_in_says_what_to_do() {
        let (seen, _) = play(&[r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Failed to authenticate: OAuth session expired"}]},"error":"authentication_failed"}"#]);
        assert_eq!(seen, [Err(SIGN_IN.to_string())]);
        let (seen, _) = play(&[r#"{"type":"result","is_error":true,"result":"You've hit your limit · resets 3pm"}"#]);
        assert_eq!(seen, [Err("Claude couldn't answer: You've hit your limit · resets 3pm".to_string())]);
    }
}
