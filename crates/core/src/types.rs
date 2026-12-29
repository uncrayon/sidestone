//! Types shared by every crate and, through serde, by the interface (`src/lib/types.ts`).
//! Points cross every boundary as GTP text ("S14", no letter I, row 1 at the bottom); a pass is "pass".
//! Scores are always from Black's side: positive means Black leads, komi included.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Color { Black, White }

impl Color {
    pub fn other(self) -> Self { match self { Color::Black => Color::White, Color::White => Color::Black } }
    /// +1 for Black, -1 for White: multiplies a Black-side score into this colour's.
    pub fn sign(self) -> f64 { match self { Color::Black => 1.0, Color::White => -1.0 } }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Rules { #[default] Japanese, Korean, Chinese, Aga, NewZealand, TrompTaylor }

/// One move of a line. `point` is GTP text or "pass".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Play { pub color: Color, pub point: String }

/// Everything the engine needs to know about a position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub size: u8,
    pub rules: Rules,
    pub komi: f64,
    /// Handicap and set-up stones.
    pub setup: Vec<Play>,
    pub moves: Vec<Play>,
    pub to_play: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Depth {
    /// Small network, few visits. May be wrong by ten points: never blame a move on this alone.
    Quick,
    /// Strong network, very few visits. Two of these can say that a move was fine, never that it was a mistake.
    First,
    /// Strong network. The only depth on which a move may be called a mistake.
    Checked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub point: String,
    pub visits: u32,
    pub winrate: f64,
    pub score: f64,
    /// Points lost against the best candidate, for the side to move. Never negative.
    pub loss: f64,
    pub pv: Vec<String>,
}

/// Engine output for one position. `winrate` and `score` are Black's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Analysis {
    pub depth: Depth,
    pub network: String,
    pub visits: u32,
    pub winrate: f64,
    pub score: f64,
    pub score_stdev: f64,
    /// Best first.
    pub candidates: Vec<Candidate>,
    /// Row by row from the top left, +1 Black to -1 White. Empty when not asked for.
    pub ownership: Vec<f32>,
    /// How unsure each point still is. Empty when not asked for.
    pub ownership_stdev: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase { Opening, Middle, Endgame, Finished }

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict { Best, Good, Slack, Mistake, Blunder }

/// Where a claim comes from. The interface shows each kind as a differently coloured chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind { Engine, Board, Model }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source { pub kind: SourceKind, pub label: String }

/// Something the rules of the board prove, with no engine and no model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Motif {
    /// e.g. "atari", "capture", "saveFromAtari", "connect", "cut", "cuttingPoint", "extend",
    /// "ladderWorks", "ladderBroken", "selfAtari", "netLoss", "ownEye", "firstLine", "cornerEnclosure".
    pub kind: String,
    pub text: String,
    pub points: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Area {
    /// "A", "B", "C"
    pub label: String,
    pub name: String,
    pub center: String,
    /// In points of the board, for the ring.
    pub radius: f64,
    pub text: String,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupFact {
    pub color: Color,
    pub stones: Vec<String>,
    pub liberties: Vec<String>,
    /// "atari", "weak", "settled" or "dead"
    pub status: String,
    pub text: String,
}

/// What we know about one position. The only thing the model may talk about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionFacts {
    pub move_number: u32,
    pub to_play: Color,
    pub phase: Phase,
    pub phase_text: String,
    pub depth: Option<Depth>,
    pub score: Option<f64>,
    pub winrate: Option<f64>,
    /// Estimated points by the ownership map, White's with komi.
    pub black_points: Option<f64>,
    pub white_points: Option<f64>,
    pub opportunities: Vec<Area>,
    pub groups: Vec<GroupFact>,
}

/// What we know about a move that was played.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveFacts {
    pub move_number: u32,
    pub color: Color,
    pub point: String,
    /// None until a Checked analysis exists on both sides of the move.
    pub verdict: Option<Verdict>,
    pub loss: Option<f64>,
    pub score_before: Option<f64>,
    pub score_after: Option<f64>,
    pub best: Option<Candidate>,
    /// How the opponent makes the move pay, from the position after it.
    pub punish: Vec<String>,
    pub motifs: Vec<Motif>,
    pub best_motifs: Vec<Motif>,
    pub captured: u32,
}

/// A note the coach writes. `text` may hold points as [[S14]]; the interface turns them into chips.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub move_number: u32,
    pub verdict: Option<Verdict>,
    pub title: String,
    pub text: String,
    pub sources: Vec<Source>,
}

/// Game information as SGF names it, cleaned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GameInfo {
    pub black: String,
    pub white: String,
    pub black_rank: String,
    pub white_rank: String,
    pub date: String,
    pub event: String,
    pub place: String,
    pub result: String,
    pub rules: Rules,
    pub komi: f64,
    pub size: u8,
    pub handicap: u32,
    /// Fields the file did not state and we assumed: "size", "komi", "rules".
    pub assumed: Vec<String>,
    pub extra: BTreeMap<String, String>,
}
