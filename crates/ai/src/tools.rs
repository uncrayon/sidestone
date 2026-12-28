//! The coach's tools: what they are, how their arguments are read, and the limits on using
//! them. The app does the work, through `ToolHost`. All of them only read.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sidestone_core::types::Color;

use crate::{AnswerEvent, Texts};

/// Lookups for one question.
pub const MAX_CALLS: usize = 12;
/// Below the time the command-line apps give a tool.
const CALL_LIMIT: Duration = Duration::from_secs(45);
/// About 6,000 tokens.
const MAX_RESULT: usize = 24_000;
/// Moves in one `look_at`, and in one `game`.
const MAX_LINE: usize = 8;
const MAX_SPAN: u32 = 80;

pub type ToolFuture<'a> = Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>>;

/// Implemented by the app over the open game. `name` and `args` have been checked and tidied:
/// `ToolCall::parse(name, &args)` gives them as one typed value and does not fail.
/// An `Err` is told to the model, so it says in plain words what is wrong.
///
/// ```ignore
/// fn call<'a>(&'a self, name: &'a str, args: Value) -> ToolFuture<'a> {
///     Box::pin(async move { match ToolCall::parse(name, &args)? { ... } })
/// }
/// ```
pub trait ToolHost: Send + Sync {
    fn tools(&self) -> Vec<ToolSpec> {
        tool_specs()
    }
    fn call<'a>(&'a self, name: &'a str, args: Value) -> ToolFuture<'a>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSpec {
    pub name: String,
    pub title: String,
    pub description: String,
    /// JSON schema of the arguments.
    pub input_schema: Value,
}

/// A checked call.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolCall {
    /// `PositionFacts` for the position on the board now.
    Position,
    /// `MoveFacts` for a move of the game.
    Move { number: u32 },
    /// What if `moves` are played, colours alternating? `after_move` is the position to play
    /// them from (None: the position on the board now), `first` who plays the first one (None:
    /// the side to move there).
    LookAt { moves: Vec<String>, first: Option<Color>, after_move: Option<u32> },
    /// Is the group at `point` caught in a ladder?
    Ladder { point: String },
    /// Facts about the group at `point`.
    Group { point: String },
    /// Moves `from` to `to`, with their verdicts.
    Game { from: u32, to: u32 },
}

/// A point as GTP writes it, "S14" for " s14 " or "[[S14]]".
fn point(v: &Value) -> Result<String, String> {
    let s = v.as_str().unwrap_or_default().trim().trim_start_matches("[[").trim_end_matches("]]").to_ascii_uppercase();
    let mut c = s.chars();
    let letter = c.next().is_some_and(|l| ('A'..='T').contains(&l) && l != 'I');
    let row = c.as_str();
    let number = !row.starts_with('0') && row.chars().all(|c| c.is_ascii_digit()) && row.parse().is_ok_and(|n: u8| (1..=19).contains(&n));
    if letter && number { Ok(s) } else { Err("Give a point of the board such as \"S14\". There is no column I.".into()) }
}

/// A number as models write it, bare or in quotes.
fn number(v: &Value) -> Option<u32> {
    v.as_u64().or_else(|| v.as_str()?.trim().parse().ok())?.try_into().ok()
}

impl ToolCall {
    pub fn parse(name: &str, args: &Value) -> Result<ToolCall, String> {
        let need = |key: &str| number(&args[key]).ok_or_else(|| format!("Give `{key}` as a move number."));
        Ok(match name {
            "position" => ToolCall::Position,
            "move" => ToolCall::Move { number: need("number")? },
            "look_at" => {
                let one = [args["moves"].clone()];
                let list = args["moves"].as_array().map_or(&one[..], |a| a);
                if list.is_empty() || list.len() > MAX_LINE {
                    return Err(format!("Give 1 to {MAX_LINE} moves."));
                }
                let pass = |v: &Value| v.as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case("pass"));
                let moves = list.iter().map(|v| if pass(v) { Ok("pass".into()) } else { point(v) }).collect::<Result<_, _>>()?;
                let first = match args["first"].as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
                    Some("black") => Some(Color::Black),
                    Some("white") => Some(Color::White),
                    None | Some("") => None,
                    Some(_) => return Err("`first` is \"black\" or \"white\".".into()),
                };
                let after_move = if args["after_move"].is_null() { None } else { Some(need("after_move")?) };
                ToolCall::LookAt { moves, first, after_move }
            }
            "ladder" => ToolCall::Ladder { point: point(&args["point"])? },
            "group" => ToolCall::Group { point: point(&args["point"])? },
            "game" => {
                let (from, to) = (need("from")?.max(1), need("to")?);
                if to < from {
                    return Err("`to` comes before `from`.".into());
                }
                if to - from >= MAX_SPAN {
                    return Err(format!("Ask for at most {MAX_SPAN} moves at a time."));
                }
                ToolCall::Game { from, to }
            }
            _ => return Err("There is no such tool.".into()),
        })
    }

    fn args(&self) -> Value {
        match self {
            ToolCall::Position => json!({}),
            ToolCall::Move { number } => json!({ "number": number }),
            ToolCall::LookAt { moves, first, after_move } => json!({ "moves": moves, "first": first, "after_move": after_move }),
            ToolCall::Ladder { point } | ToolCall::Group { point } => json!({ "point": point }),
            ToolCall::Game { from, to } => json!({ "from": from, "to": to }),
        }
    }

    /// For the status line under the answer.
    fn status(&self) -> String {
        match self {
            ToolCall::Position => "Looking at the position".into(),
            ToolCall::Move { number } => format!("Looking at move {number}"),
            ToolCall::LookAt { moves, .. } => format!("Trying {}", moves.join(", ")),
            ToolCall::Ladder { point } => format!("Reading the ladder at {point}"),
            ToolCall::Group { point } => format!("Counting the group at {point}"),
            ToolCall::Game { from, to } if from == to => format!("Looking at move {from}"),
            ToolCall::Game { from, to } => format!("Going through moves {from} to {to}"),
        }
    }
}

pub fn tool_specs() -> Vec<ToolSpec> {
    let at = json!({ "type": "string", "description": "A point with a stone of the group, such as \"S14\"." });
    let int = |d: &str| json!({ "type": "integer", "description": d });
    let spec = |name: &str, title: &str, description: &str, properties: Value, required: &[&str]| ToolSpec {
        name: name.into(),
        title: title.into(),
        description: description.into(),
        input_schema: json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false }),
    };
    vec![
        spec("position", "Position", "Facts about the position on the board now: score, phase, areas worth a look, groups and their liberties.", json!({}), &[]),
        spec(
            "move",
            "One move",
            "Facts about a move that was played: verdict, points lost, score before and after, how the opponent can make it pay, what it does on the board. `verdict` is null when the engine has not checked the move yet.",
            json!({ "number": int("The move's number.") }),
            &["number"],
        ),
        spec(
            "look_at",
            "Try moves",
            "What happens if these moves are played: how the score changes, the main reply, and what the last move does on the board (captures, cuts, ladders). Use it before you say that a move works, fails, saves or kills something.",
            json!({
                "moves": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": MAX_LINE, "description": "Points in order, colours alternating, such as [\"R16\", \"Q16\"]. \"pass\" is allowed." },
                "first": { "type": "string", "enum": ["black", "white"], "description": "Who plays the first one. Default: the side to move." },
                "after_move": int("Play them from the position after this move number, 0 for the start. Default: the position on the board now. To try something instead of move 40, give 39."),
            }),
            &["moves"],
        ),
        spec("ladder", "Ladder", "Whether the group at a point can be caught in a ladder, read out on the board.", json!({ "point": at }), &["point"]),
        spec("group", "Group", "Facts about the group at a point: its stones, liberties and state.", json!({ "point": at }), &["point"]),
        spec(
            "game",
            "Moves of the game",
            "The moves from one number to another with their verdicts and points lost. At most 80 at a time.",
            json!({ "from": int("First move number."), "to": int("Last move number.") }),
            &["from", "to"],
        ),
    ]
}

/// The host with the limits for one question. Every provider's calls go through `call`.
pub struct Toolbox {
    host: Arc<dyn ToolHost>,
    calls: AtomicUsize,
    out: Texts,
}

impl Toolbox {
    pub fn new(host: Arc<dyn ToolHost>, out: Texts) -> Toolbox {
        Toolbox { host, calls: AtomicUsize::new(0), out }
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.host.tools()
    }

    pub fn spent(&self) -> bool {
        self.calls.load(Ordering::Relaxed) >= MAX_CALLS
    }

    /// The result as JSON text, or what is wrong, both for the model to read.
    pub async fn call(&self, name: &str, args: &Value) -> Result<String, String> {
        if self.calls.fetch_add(1, Ordering::Relaxed) >= MAX_CALLS {
            return Err("No lookups are left for this question. Answer with what you know, and say what you could not check.".into());
        }
        let call = ToolCall::parse(name, args)?;
        let _ = self.out.send(AnswerEvent::ToolUse { name: name.into(), text: call.status() });
        let result = tokio::time::timeout(CALL_LIMIT, self.host.call(name, call.args()))
            .await
            .map_err(|_| "This took too long to work out. Answer without it, and say you could not check it.".to_string())??;
        let text = result.to_string();
        if text.len() > MAX_RESULT {
            return Err("The result is too long. Ask for less at a time.".into());
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_arguments_models_really_send() {
        let look = ToolCall::parse("look_at", &json!({ "moves": "[[r16]]", "first": "White", "after_move": "39" })).unwrap();
        assert_eq!(look, ToolCall::LookAt { moves: vec!["R16".into()], first: Some(Color::White), after_move: Some(39) });
        // What the host is given parses to the same call.
        assert_eq!(ToolCall::parse("look_at", &look.args()).unwrap(), look);
        for bad in ["I9", "S20", "S0", "S014", "", "../x", "SS1", "S+4"] {
            assert!(ToolCall::parse("group", &json!({ "point": bad })).is_err(), "{bad}");
        }
        assert!(ToolCall::parse("game", &json!({ "from": 1, "to": 400 })).is_err());
        assert!(ToolCall::parse("move", &json!({ "number": -3 })).is_err());
        assert!(ToolCall::parse("delete_game", &json!({})).is_err());
    }
}
