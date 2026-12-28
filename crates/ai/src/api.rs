//! OpenAI-compatible chat APIs: Google AI Studio, OpenRouter, DeepSeek, or an address the
//! person gives, such as Ollama or LM Studio on this computer. The tool loop runs here.

use std::net::IpAddr;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::Url;
use serde_json::{Value, json};

use crate::{AiProvider, AnswerEvent, ModelName, Request, Texts};

pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub base: &'static str,
    pub key_url: &'static str,
}

pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "aistudio",
        name: "Google AI Studio",
        base: "https://generativelanguage.googleapis.com/v1beta/openai",
        key_url: "https://aistudio.google.com/apikey",
    },
    Provider { id: "openrouter", name: "OpenRouter", base: "https://openrouter.ai/api/v1", key_url: "https://openrouter.ai/settings/keys" },
    Provider { id: "deepseek", name: "DeepSeek", base: "https://api.deepseek.com", key_url: "https://platform.deepseek.com/api_keys" },
];

pub const LOCAL: &str = "local";
/// Where Ollama and LM Studio listen unless told otherwise.
const LOCAL_BASES: &[&str] = &["http://127.0.0.1:11434/v1", "http://127.0.0.1:1234/v1"];

/// Rounds of lookups; each can hold several calls (see `tools::MAX_CALLS`).
const MAX_ROUNDS: usize = 8;
/// Nothing at all from the provider for this long. A local model may need it to load.
const SILENCE: Duration = Duration::from_secs(120);
const MAX_LIST: usize = 16 << 20;
const MAX_ANSWER: usize = 64 << 10;
/// One event of the stream, and all of one tool call's arguments.
const MAX_EVENT: usize = 1 << 20;

fn is_this_computer(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn client(url: &Url) -> Result<reqwest::Client, String> {
    let mut b = reqwest::Client::builder()
        .user_agent(concat!("Sidestone/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(SILENCE)
        // The key and the question go to the address the person chose, and nowhere else.
        .redirect(reqwest::redirect::Policy::none());
    if is_this_computer(url) {
        b = b.no_proxy();
    }
    b.build().map_err(|e| format!("Could not start a connection: {e}"))
}

fn request(base: &str, path: &str, key: Option<&str>, body: Option<&Value>) -> Result<reqwest::RequestBuilder, String> {
    let url = Url::parse(&format!("{}/{path}", base.trim_end_matches('/'))).map_err(|_| "The address in Settings isn't valid.".to_string())?;
    let client = client(&url)?;
    let secure = url.scheme() == "https" || is_this_computer(&url);
    let r = match body {
        Some(b) => client.post(url).json(b),
        None => client.get(url),
    };
    match key {
        Some(_) if !secure => Err("An address outside this computer needs https:// when it takes a key, or others on the network could read it.".into()),
        Some(k) => Ok(r.bearer_auth(k)),
        None => Ok(r),
    }
}

#[derive(Debug)]
pub struct Failure {
    pub message: String,
    /// The key was refused.
    pub rejected: bool,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure { message, rejected: false }
    }
}

/// `who` in plain words, with the provider's own message where that helps.
fn explain(who: &str, status: u16, body: &[u8], key: Option<&str>) -> Failure {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    // Google wraps its errors in a list.
    let body = if body.is_array() { &body[0] } else { &body };
    let detail = body["error"]["message"].as_str().or(body["error"].as_str()).or(body["message"].as_str()).unwrap_or_default();
    let mut detail: String = detail.chars().take(300).collect();
    if let Some(k) = key {
        detail = detail.replace(k, "…");
    }
    let refused = matches!(status, 401 | 403) || (status == 400 && detail.to_lowercase().contains("api key not valid"));
    let said = if detail.is_empty() { format!("error {status}") } else { detail };
    let message = match status {
        // Providers repeat part of the key in these, so their message is left out.
        _ if refused => format!("{who} did not accept the API key. Check it in Settings."),
        402 => format!("{who} says there is no credit left on this account."),
        404 => format!("{who} doesn't have this model or address. Check both in Settings. It said: {said}"),
        429 => format!("{who} says you have reached a limit. Wait a little, then ask again. It said: {said}"),
        500.. => format!("{who} has a problem right now. Ask again in a moment."),
        _ => format!("{who} could not answer: {said}"),
    };
    Failure { message, rejected: refused }
}

fn unreachable(who: &str, e: &reqwest::Error) -> String {
    if e.is_timeout() { format!("{who} is not answering. Ask again in a moment.") } else { format!("Could not reach {who}. Check your connection.") }
}

/// Reads a body, but no more than `max` of it.
async fn body(resp: reqwest::Response, max: usize) -> Vec<u8> {
    let mut out = vec![];
    let mut stream = resp.bytes_stream();
    while let Some(Ok(chunk)) = stream.next().await {
        out.extend_from_slice(&chunk);
        if out.len() > max {
            break;
        }
    }
    out
}

pub async fn models(base: &str, key: Option<&str>) -> Result<Vec<ModelName>, Failure> {
    let who = PROVIDERS.iter().find(|p| p.base == base).map_or("The local server", |p| p.name);
    let resp = request(base, "models", key, None)?.timeout(Duration::from_secs(15)).send().await.map_err(|e| unreachable(who, &e))?;
    let status = resp.status();
    let bytes = body(resp, MAX_LIST).await;
    if !status.is_success() {
        return Err(explain(who, status.as_u16(), &bytes, key));
    }
    let list: Value = serde_json::from_slice(&bytes).map_err(|_| format!("{who} sent a list of models that can't be read."))?;
    Ok(chat_models(&list))
}

/// The models of a `/models` answer that can hold a conversation and use tools.
fn chat_models(list: &Value) -> Vec<ModelName> {
    const OTHER: &[&str] = &["embed", "imagen", "veo", "tts", "whisper", "image", "audio", "live", "aqa"];
    let model = |m: &Value| {
        let id = m["id"].as_str()?.trim_start_matches("models/");
        let other = id.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).any(|w| OTHER.iter().any(|o| w.starts_with(o)));
        // OpenRouter says what each model takes.
        let no_tools = m["supported_parameters"].as_array().is_some_and(|p| !p.iter().any(|p| p == "tools"));
        (!id.is_empty() && !other && !no_tools).then(|| ModelName { id: id.into(), name: m["name"].as_str().unwrap_or(id).into() })
    };
    let mut models: Vec<ModelName> = list["data"].as_array().map(|a| a.iter().filter_map(model).collect()).unwrap_or_default();
    models.sort_by_key(|m| m.name.to_lowercase());
    models.dedup_by(|a, b| a.id == b.id);
    models
}

/// The address to use for "local": the person's, or the first usual one that answers.
pub async fn local_address(given: Option<&str>) -> Result<String, String> {
    if let Some(url) = given.map(str::trim).filter(|u| !u.is_empty()) {
        let ok = Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host());
        return if ok { Ok(url.trim_end_matches('/').into()) } else { Err("The address in Settings must start with http:// or https://.".into()) };
    }
    for base in LOCAL_BASES {
        if models(base, None).await.is_ok() {
            return Ok(base.to_string());
        }
    }
    Err("No local model is running. Start Ollama or LM Studio, or give an address in Settings.".into())
}

pub async fn local_status(given: Option<&str>) -> AiProvider {
    let found = async {
        let base = local_address(given).await?;
        // An address that wants a key still counts as found.
        match models(&base, None).await {
            Ok(m) => Ok((base, m)),
            Err(f) if f.rejected => Ok((base, vec![])),
            Err(f) => Err(f.message),
        }
    };
    let (state, detail, models) = match found.await {
        Ok((base, models)) => ("ready", format!("Answers at {base}"), models),
        Err(e) => ("missing", e, vec![]),
    };
    AiProvider {
        id: LOCAL.into(),
        name: "Local or other address".into(),
        kind: "key".into(),
        state: state.into(),
        detail: Some(detail),
        models,
        key_url: None,
        key_hint: None,
    }
}

pub async fn ask(base: &str, who: &str, key: Option<&str>, model: &str, r: &Request, out: &Texts) -> Result<String, String> {
    let mut tools = r.tools.as_ref();
    let specs: Vec<Value> = tools
        .map(|t| t.specs())
        .unwrap_or_default()
        .into_iter()
        .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.input_schema } }))
        .collect();
    let start = |with_tools: bool| {
        let system = if with_tools { &r.system } else { &r.system_without_tools };
        vec![json!({ "role": "system", "content": system }), json!({ "role": "user", "content": r.prompt })]
    };
    let mut messages = start(tools.is_some());
    let mut round = 0;
    loop {
        let last = tools.is_some_and(|t| round >= MAX_ROUNDS || t.spent());
        if last {
            messages.push(json!({ "role": "user", "content": "No lookups are left. Answer the question now with what you have, and say what you could not check." }));
        }
        let mut body = json!({ "model": model, "messages": messages, "stream": true });
        if tools.is_some() {
            // Left in the last round too: some providers refuse a chat with tool calls in it
            // when the tools are gone.
            body["tools"] = json!(specs);
            body["tool_choice"] = json!(if last { "none" } else { "auto" });
        }
        let turn = match turn(base, who, key, &body, out).await {
            Err(e) if tools.is_some() && round == 0 && e.about_tools => {
                // A model without tools can still explain the facts it was sent.
                tools = None;
                messages = start(false);
                continue;
            }
            r => r.map_err(|e| e.message)?,
        };
        let Some(box_) = tools.filter(|_| !turn.calls.is_empty() && !last) else { return Ok(turn.text().to_string()) };
        // What came with the calls was a lead-in ("Let me check"), not the answer.
        let _ = out.send(AnswerEvent::Text { text: String::new() });
        let mut said = json!({ "role": "assistant", "content": turn.text, "tool_calls": turn.calls });
        // Some reasoning models refuse the next request without their own notes in it.
        if !turn.reasoning.is_empty() {
            said["reasoning_content"] = json!(turn.reasoning);
        }
        messages.push(said);
        for c in &turn.calls {
            let args = c["function"]["arguments"].as_str().unwrap_or_default();
            let args = if args.trim().is_empty() { Ok(json!({})) } else { serde_json::from_str::<Value>(args) };
            let result = match args {
                Ok(a) => box_.call(c["function"]["name"].as_str().unwrap_or_default(), &a).await,
                Err(_) => Err("The arguments are not valid JSON.".into()),
            };
            let content = result.unwrap_or_else(|e| json!({ "error": e }).to_string());
            messages.push(json!({ "role": "tool", "tool_call_id": c["id"], "content": content }));
        }
        round += 1;
    }
}

struct TurnFailure {
    message: String,
    about_tools: bool,
}

impl From<String> for TurnFailure {
    fn from(message: String) -> Self {
        TurnFailure { message, about_tools: false }
    }
}

async fn turn(base: &str, who: &str, key: Option<&str>, request_body: &Value, out: &Texts) -> Result<ModelTurn, TurnFailure> {
    let resp = request(base, "chat/completions", key, Some(request_body))?.send().await.map_err(|e| unreachable(who, &e))?;
    let status = resp.status();
    if !status.is_success() {
        let bytes = body(resp, MAX_EVENT).await;
        let lower = String::from_utf8_lossy(&bytes).to_lowercase();
        let about_tools = matches!(status.as_u16(), 400 | 404 | 422) && (lower.contains("tool") || lower.contains("function call"));
        return Err(TurnFailure { message: explain(who, status.as_u16(), &bytes, key).message, about_tools });
    }
    let mut turn = ModelTurn::default();
    let mut stream = resp.bytes_stream();
    while !turn.finished
        && let Some(chunk) = stream.next().await
    {
        let chunk = chunk.map_err(|_| format!("The connection to {who} dropped. Ask again."))?;
        if turn.feed(&chunk).map_err(|e| format!("{who} stopped: {e}"))? {
            let _ = out.send(AnswerEvent::Text { text: turn.text().into() });
        }
    }
    if !turn.finished && !turn.reason {
        return Err(format!("{who} stopped before finishing its answer. Ask again.").into());
    }
    for (i, c) in turn.calls.iter_mut().enumerate() {
        if c["id"].as_str().is_none_or(str::is_empty) {
            c["id"] = json!(format!("call_{i}"));
        }
    }
    Ok(turn)
}

/// One model turn, from the server-sent events of `/chat/completions`.
#[derive(Default)]
struct ModelTurn {
    /// Bytes, not text: a chunk can end in the middle of a character.
    buf: Vec<u8>,
    text: String,
    reasoning: String,
    calls: Vec<Value>,
    /// The provider said why the turn ended.
    reason: bool,
    /// The provider closed the stream properly.
    finished: bool,
}

impl ModelTurn {
    /// The answer without the thoughts that some local models write into it.
    fn text(&self) -> &str {
        let t = self.text.trim_start();
        match t.strip_prefix("<think>") {
            Some(rest) => rest.split_once("</think>").map_or("", |(_, t)| t.trim_start()),
            None if "<think>".starts_with(t) => "",
            None => t,
        }
    }

    /// Reads more of the stream; true when the text changed.
    fn feed(&mut self, chunk: &[u8]) -> Result<bool, String> {
        self.buf.extend_from_slice(chunk);
        let mut changed = false;
        while let Some(end) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=end).collect();
            changed |= self.line(String::from_utf8_lossy(&line).trim())?;
        }
        if self.buf.len() > MAX_EVENT || self.text.len() > MAX_ANSWER || self.reasoning.len() > MAX_EVENT {
            return Err("the answer was too long.".into());
        }
        Ok(changed)
    }

    fn line(&mut self, line: &str) -> Result<bool, String> {
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { return Ok(false) };
        if data == "[DONE]" {
            self.finished = true;
            return Ok(false);
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else { return Ok(false) };
        if let Some(message) = v["error"]["message"].as_str() {
            return Err(message.chars().take(300).collect());
        }
        let choice = &v["choices"][0];
        self.reason |= choice["finish_reason"].is_string();
        let delta = &choice["delta"];
        self.reasoning.push_str(delta["reasoning_content"].as_str().unwrap_or_default());
        for c in delta["tool_calls"].as_array().into_iter().flatten() {
            self.call(c)?;
        }
        let text = delta["content"].as_str().unwrap_or_default();
        self.text.push_str(text);
        Ok(!text.is_empty())
    }

    /// Adds a piece of a tool call. The first piece is kept whole, because some providers put
    /// a signature beside it that must come back unchanged.
    fn call(&mut self, piece: &Value) -> Result<(), String> {
        let args = match &piece["function"]["arguments"] {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            v => v.to_string(),
        };
        let at = match piece["index"].as_u64() {
            Some(i) => self.calls.iter().position(|c| c["index"] == i),
            // Without an index, a piece with a name starts a call and others go on with it.
            None if piece["function"]["name"].is_string() => None,
            None => self.calls.len().checked_sub(1),
        };
        match at {
            Some(i) => {
                let so_far = self.calls[i]["function"]["arguments"].as_str().unwrap_or_default();
                if so_far.len() + args.len() > MAX_EVENT {
                    return Err("a lookup was too long.".into());
                }
                self.calls[i]["function"]["arguments"] = json!(format!("{so_far}{args}"));
            }
            None if self.calls.len() >= 32 => return Err("it asked for too many lookups at once.".into()),
            None => {
                let mut c = piece.clone();
                c["type"] = json!("function");
                if !c["function"].is_object() {
                    c["function"] = json!({ "name": "" });
                }
                c["function"]["arguments"] = json!(args);
                self.calls.push(c);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_characters_and_tool_calls_split_across_chunks() {
        let mut t = ModelTurn::default();
        let line = "data: {\"choices\":[{\"delta\":{\"content\":\"é\"}}]}\n".as_bytes();
        let cut = line.iter().position(|&b| b == 0xC3).unwrap() + 1;
        assert!(!t.feed(&line[..cut]).unwrap());
        assert!(t.feed(&line[cut..]).unwrap());
        assert_eq!(t.text(), "é");
        for d in [
            r#"{"index":0,"id":"a","function":{"name":"ladder","arguments":"{\"poi"},"extra_content":{"google":{"thought_signature":"s"}}}"#,
            r#"{"index":0,"function":{"arguments":"nt\":\"R16\"}"}}"#,
            r#"{"index":1,"id":"b","function":{"name":"position"}}"#,
        ] {
            t.feed(format!("data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{d}]}}}}]}}\n\n").as_bytes()).unwrap();
        }
        assert_eq!(t.calls.len(), 2);
        assert_eq!(t.calls[0]["function"]["arguments"], r#"{"point":"R16"}"#);
        assert_eq!(t.calls[0]["extra_content"]["google"]["thought_signature"], "s");
    }

    #[test]
    fn hides_thoughts_written_into_the_answer() {
        let mut t = ModelTurn::default();
        let mut seen = vec![];
        for part in ["<thi", "nk>hm", "</think>\\n", "Yes."] {
            t.feed(format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{part}\"}}}}]}}\n").as_bytes()).unwrap();
            seen.push(t.text().to_string());
        }
        assert_eq!(seen, ["", "", "", "Yes."]);
    }

    #[test]
    fn a_key_never_goes_out_unprotected_and_never_shows_in_an_error() {
        assert!(request("http://192.168.1.5:8080/v1", "models", Some("k"), None).is_err());
        assert!(request("http://192.168.1.5:8080/v1", "models", None, None).is_ok());
        assert!(request("http://localhost:8080/v1", "models", Some("k"), None).is_ok());
        assert!(request("http://localhost.example.com/v1", "models", Some("k"), None).is_err());
        let f = explain("X", 400, br#"{"error":{"message":"bad header sk-secret"}}"#, Some("sk-secret"));
        assert!(!f.message.contains("sk-secret") && f.message.contains("bad header"));
        assert!(explain("X", 401, br#"{"error":{"message":"sk-se***ret"}}"#, Some("sk-secret")).rejected);
    }
}
