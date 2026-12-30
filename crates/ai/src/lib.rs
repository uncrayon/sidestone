//! The coach's voice: asks a model about the open position and gives it read-only tools that
//! reach the running app. The model explains; the engine and the rules judge.
//!
//! `Ai` answers through the Claude or ChatGPT plan (their command-line apps) or an
//! OpenAI-compatible address. The app implements `ToolHost`, and `main` calls
//! `tool_server_main` first, because the command-line apps start this same program as their
//! tool server.

mod api;
mod bridge;
mod claude;
mod cli;
mod codex;
mod keys;
mod prompt;
mod scratch;
mod tools;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sidestone_core::types::{MoveFacts, Note};
use tokio::sync::{Notify, mpsc};

pub use bridge::tool_server_main;
pub use prompt::{Question, RecentMove, Turn, position_json};
pub use tools::{ToolCall, ToolFuture, ToolHost, ToolSpec, tool_specs};

/// An answer that takes longer than this is stuck.
const ANSWER_LIMIT: Duration = Duration::from_secs(5 * 60);
/// A note must not keep the player waiting: after this the template stands.
const POLISH_LIMIT: Duration = Duration::from_secs(25);

/// What the interface hears while an answer is written. Exactly one of `Done`, `Stopped` and
/// `Failed` ends it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AnswerEvent {
    /// The whole text so far, never cut inside a [[...]] mark. It can get shorter: words
    /// written before a lookup are taken back.
    Text { text: String },
    /// The model looks something up; `text` says what, for a status line.
    ToolUse { name: String, text: String },
    Done { text: String, model: String },
    Stopped,
    /// Why there is no answer, in words for a person.
    Failed { message: String },
}

/// Which model answers. From `Settings.ai`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Choice {
    /// "claude", "codex", "aistudio", "openrouter", "deepseek" or "local".
    pub provider: String,
    /// None for the provider's own default. The key providers need one.
    pub model: Option<String>,
    /// The address for "local". None looks for Ollama and LM Studio on this computer.
    pub local_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelName {
    pub id: String,
    pub name: String,
}

/// `AiProvider` in src/lib/types.ts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProvider {
    pub id: String,
    pub name: String,
    /// "plan" or "key"
    pub kind: String,
    /// "ready", "missing", "tooOld", "signedOut" or "noKey"
    pub state: String,
    pub detail: Option<String>,
    pub models: Vec<ModelName>,
    /// Where to create a key.
    pub key_url: Option<String>,
    /// The end of the saved key, to tell which one it is.
    pub key_hint: Option<String>,
}

/// Stops an answer from another task. Clones share it.
#[derive(Clone, Default)]
pub struct Cancel(Arc<(AtomicBool, Notify)>);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }

    pub fn cancel(&self) {
        self.0.0.store(true, Ordering::SeqCst);
        self.0.1.notify_waiters();
    }

    pub async fn cancelled(&self) {
        let told = self.0.1.notified();
        tokio::pin!(told);
        // Registered before the flag is read, so a cancel in between is not missed.
        told.as_mut().enable();
        if !self.0.0.load(Ordering::SeqCst) {
            told.await;
        }
    }
}

/// How a provider is asked.
struct Request {
    system: String,
    /// What to say when the model can't use tools.
    system_without_tools: String,
    prompt: String,
    tools: Option<Arc<tools::Toolbox>>,
    /// Less thinking, for a short rewrite.
    quick: bool,
}

/// Where a provider sends the answer's text while it grows.
type Texts = mpsc::UnboundedSender<AnswerEvent>;

pub struct Ai {
    keys: Mutex<keys::Saved>,
    tool_server: Option<PathBuf>,
}

impl Ai {
    /// `config_dir` gets `ai.json`: the last characters of each key and its list of models.
    /// The keys themselves are only in the system keychain.
    pub fn new(config_dir: PathBuf) -> Ai {
        Ai { keys: Mutex::new(keys::Saved::load(config_dir.join("ai.json"))), tool_server: None }
    }

    /// Starts another program than this one as the tool server. For tests.
    pub fn with_tool_server(mut self, program: PathBuf) -> Ai {
        self.tool_server = Some(program);
        self
    }

    /// Every provider and whether it can answer. Asks the command-line apps and the local
    /// address, which takes a moment.
    pub async fn providers(&self, local_url: Option<&str>) -> Vec<AiProvider> {
        let (claude, codex, local) = tokio::join!(claude::status(), codex::status(), api::local_status(local_url));
        let mut list = vec![claude, codex];
        for p in api::PROVIDERS {
            let mut saved = self.keys.lock().unwrap().get(p.id);
            // The list could not be read when the key was saved.
            if saved.as_ref().is_some_and(|s| s.models.is_empty())
                && let Ok(Some(key)) = keys::read(p.id).await
                && let Ok(models) = api::models(p.base, Some(&key)).await
            {
                self.keys.lock().unwrap().set_models(p.id, models);
                saved = self.keys.lock().unwrap().get(p.id);
            }
            list.push(AiProvider {
                id: p.id.into(),
                name: p.name.into(),
                kind: "key".into(),
                state: if saved.is_some() { "ready" } else { "noKey" }.into(),
                detail: Some("API key, kept in your system keychain".into()),
                key_hint: saved.as_ref().map(|s| s.hint.clone()),
                models: saved.map(|s| s.models).unwrap_or_default(),
                key_url: Some(p.key_url.into()),
            });
        }
        list.push(AiProvider { key_hint: self.keys.lock().unwrap().get(api::LOCAL).map(|s| s.hint), ..local });
        list
    }

    /// Checks a key with its provider and saves it in the system keychain.
    pub async fn set_key(&self, provider: &str, key: &str) -> Result<(), String> {
        let key = key.trim().to_string();
        if key.is_empty() {
            return Err("Paste a key first.".into());
        }
        if key.len() > 1000 || !key.chars().all(|c| c.is_ascii_graphic()) {
            return Err("That doesn't look like an API key. Copy it again and paste only the key.".into());
        }
        let models = match api::PROVIDERS.iter().find(|p| p.id == provider) {
            // Offline, the key is saved anyway and the list is read later.
            Some(p) => match api::models(p.base, Some(&key)).await {
                Err(e) if e.rejected => return Err(format!("{} did not accept this key. Check that you copied all of it.", p.name)),
                r => r.unwrap_or_default(),
            },
            None if provider == api::LOCAL => vec![],
            None => return Err("This provider doesn't take a key.".into()),
        };
        keys::write(provider, &key).await?;
        self.keys.lock().unwrap().set(provider, keys::hint(&key), models)
    }

    pub async fn clear_key(&self, provider: &str) -> Result<(), String> {
        keys::remove(provider).await?;
        self.keys.lock().unwrap().clear(provider)
    }

    /// Answers a question and reports through `on`. Ends after exactly one `Done`, `Stopped` or
    /// `Failed`. Dropping the future stops everything too.
    pub async fn ask(
        &self,
        choice: &Choice,
        question: &Question,
        host: Arc<dyn ToolHost>,
        cancel: &Cancel,
        on: &mut (dyn FnMut(AnswerEvent) + Send),
    ) {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let request = Request {
            system: prompt::system(true, question.two_people),
            system_without_tools: prompt::system(false, question.two_people),
            prompt: prompt::question(question),
            tools: Some(Arc::new(tools::Toolbox::new(host, tx.clone()))),
            quick: false,
        };
        let answer = tokio::time::timeout(ANSWER_LIMIT, self.run(choice, &request, &tx));
        tokio::pin!(answer);
        let mut last = String::new();
        let mut pass = |e: AnswerEvent, on: &mut (dyn FnMut(AnswerEvent) + Send)| match e {
            AnswerEvent::Text { text } => {
                let text = prompt::settled(&text).to_string();
                if text != last {
                    last = text.clone();
                    on(AnswerEvent::Text { text });
                }
            }
            e => on(e),
        };
        let end = loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break AnswerEvent::Stopped,
                Some(e) = rx.recv() => pass(e, on),
                r = &mut answer => {
                    while let Ok(e) = rx.try_recv() {
                        pass(e, on);
                    }
                    break match r {
                        Ok(Ok(text)) => AnswerEvent::Done { text, model: self.label(choice) },
                        Ok(Err(message)) => AnswerEvent::Failed { message },
                        Err(_) => AnswerEvent::Failed { message: "The answer took too long. Ask again, or choose a faster model.".into() },
                    };
                }
            }
        };
        on(end);
    }

    /// Rewords a coach note from the same facts, two sentences at most. Returns the note as it
    /// was if the model can't be asked, is slow, or adds a point or a number of its own.
    /// `hints_open` says whether the note may name the better move.
    pub async fn polish(&self, choice: &Choice, note: &Note, facts: &MoveFacts, level: &str, hints_open: bool) -> Note {
        let (tx, _rx) = mpsc::unbounded_channel();
        let prompt = prompt::note(note, facts, level, hints_open);
        let system = prompt::NOTE_SYSTEM.to_string();
        let request = Request { system_without_tools: system.clone(), system, prompt, tools: None, quick: true };
        let text = tokio::time::timeout(POLISH_LIMIT, self.run(choice, &request, &tx)).await;
        match text {
            Ok(Ok(text)) if prompt::note_holds(&text, note, facts) => Note { text, ..note.clone() },
            _ => note.clone(),
        }
    }

    async fn run(&self, choice: &Choice, request: &Request, out: &Texts) -> Result<String, String> {
        let model = choice.model.as_deref().map(str::trim).filter(|m| !m.is_empty());
        // It becomes an argument of a command-line app.
        if model.is_some_and(|m| m.len() > 200 || m.starts_with('-') || !m.chars().all(|c| c.is_ascii_graphic())) {
            return Err("The model's name in Settings isn't valid. Choose another.".into());
        }
        let text = match choice.provider.as_str() {
            "claude" => claude::ask(request, model, self.tool_server.as_deref(), out).await?,
            "codex" => codex::ask(request, model, self.tool_server.as_deref(), out).await?,
            api::LOCAL => {
                let base = api::local_address(choice.local_url.as_deref()).await?;
                let saved = self.keys.lock().unwrap().get(api::LOCAL).is_some();
                let key = if saved { keys::read(api::LOCAL).await? } else { None };
                let model = match model {
                    Some(m) => m.to_string(),
                    None => {
                        let list = api::models(&base, key.as_deref()).await.map_err(|e| e.message)?;
                        list.into_iter().next().ok_or("The local server has no model yet. Download one there, then ask again.")?.id
                    }
                };
                api::ask(&base, "The local server", key.as_deref(), &model, request, out).await?
            }
            id => {
                let p = api::PROVIDERS.iter().find(|p| p.id == id).ok_or("Choose a model in Settings first.")?;
                let key = keys::read(p.id).await?.ok_or_else(|| format!("Add an API key for {} in Settings.", p.name))?;
                let model = model.ok_or_else(|| format!("Choose a model for {} in Settings.", p.name))?;
                api::ask(p.base, p.name, Some(&key), model, request, out).await?
            }
        };
        match text.trim() {
            "" => Err("The model gave no answer. Ask again, or choose another model.".into()),
            t => Ok(t.to_string()),
        }
    }

    /// "Claude · your plan", as the interface shows it above an answer.
    pub fn label(&self, choice: &Choice) -> String {
        let model = choice.model.as_deref().map(str::trim).filter(|m| !m.is_empty());
        match (choice.provider.as_str(), model) {
            ("claude", Some(m)) => format!("{} · your plan", claude::MODELS.iter().find(|(id, _)| *id == m).map_or(m, |(_, n)| n)),
            ("claude", None) => "Claude · your plan".into(),
            ("codex", Some(m)) => format!("{m} · your ChatGPT plan"),
            ("codex", None) => "ChatGPT · your plan".into(),
            (api::LOCAL, m) => format!("{} · local", m.unwrap_or("Model")),
            (id, m) => format!("{} · {}", m.unwrap_or_default(), api::PROVIDERS.iter().find(|p| p.id == id).map_or(id, |p| p.name)),
        }
    }
}
