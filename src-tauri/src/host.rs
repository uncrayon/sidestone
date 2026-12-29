//! What a model may look up about the open game while it answers, and what its answer is then
//! checked against. Every result comes from the rules or the engine, never from the game file's
//! own words.
use crate::game::name;
use crate::session::App;
use serde_json::{Value, json};
use sidestone_ai::{RecentMove, ToolCall, ToolFuture, ToolHost, position_json};
use sidestone_core::board::{Point, Position, parse_move};
use sidestone_core::check::{Checked, Known, Loss, Proof, check, check_partial};
use sidestone_core::groups::group_facts;
use sidestone_core::ladder::{self, Ladder};
use sidestone_core::motifs::motifs;
use sidestone_core::sgf::NodeId;
use sidestone_core::types::{Analysis, Color, Depth, MoveFacts, Play, PositionFacts, Source, SourceKind};
use sidestone_engine::{Ask, Priority};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// Moves of the reply that a look at a line gives back.
const REPLY: usize = 6;

/// The points and numbers an answer may use.
#[derive(Default)]
pub struct Evidence {
    size: u8,
    points: HashSet<String>,
    proof: Proof,
    engine: Option<String>,
    board: bool,
}

impl Evidence {
    pub fn new(size: u8) -> Self {
        Self { size, ..Self::default() }
    }

    /// Takes in the points of the board a person names. The numbers in a question prove nothing.
    pub fn mention(&mut self, text: &str) {
        let known = self.proof.amounts.len();
        self.text(text);
        self.proof.amounts.truncate(known);
    }

    /// Takes in every point and every "9 points" in a text, or in the text of a JSON value.
    pub fn text(&mut self, text: &str) {
        let words: Vec<&str> = text.split(|c: char| !(c.is_alphanumeric() || c == '.')).map(|w| w.trim_matches('.')).filter(|w| !w.is_empty()).collect();
        for (i, word) in words.iter().enumerate() {
            if let Some(p) = Point::from_gtp(word, self.size) {
                self.points.insert(p.gtp(self.size));
            }
            if words.get(i + 1).is_some_and(|next| next.starts_with("point"))
                && let Ok(n) = word.parse::<f64>()
            {
                self.proof.amounts.push(n);
            }
        }
    }

    pub fn position(&mut self, f: &PositionFacts) {
        self.proof.add_position(f);
        self.text(&position_json(f).to_string());
    }

    /// The move that led to the position the talk is about.
    pub fn last_move(&mut self, m: &MoveFacts) {
        self.proof.add_last_move(m);
        self.text(&json!(m).to_string());
    }

    /// Any other move that was looked up.
    fn played(&mut self, m: &MoveFacts) {
        self.proof.add_move(m);
        self.text(&json!(m).to_string());
    }

    /// A move of the line that nobody asked about.
    pub fn passed(&mut self, m: &RecentMove) {
        if let Some(points) = m.loss {
            self.proof.losses.push(Loss { color: Some(m.color), points, at: m.point.clone(), number: Some(m.number), asked: false });
        }
    }

    /// Stones that are on one position and gone from the next.
    pub fn taken(&mut self, before: &Position, after: &Position) {
        let gone = before.points().filter(|&p| after.at(p).is_none()).filter_map(|p| Some((p.gtp(before.size()), before.at(p)?)));
        self.proof.taken.extend(gone);
    }

    /// `now` for the position on the board.
    fn analysis(&mut self, a: &Analysis, now: bool) {
        self.proof.add_analysis(a, now);
        self.checked(a);
    }

    /// Takes out of a text what nothing here supports.
    pub fn check(&self, text: &str, position: &Position, you: Option<Color>) -> Checked {
        check(text, &Known { position, allowed: &self.points, proof: &self.proof, you })
    }

    /// Remembers that the strong network stands behind the answer.
    pub fn checked(&mut self, a: &Analysis) {
        if a.depth != Depth::Quick {
            self.engine = Some(format!("KataGo · {} visits", a.visits));
        }
    }
}

/// The tools for one question. They keep to the position it was asked about, wherever the person
/// goes in the meantime.
pub struct Host {
    app: Arc<App>,
    generation: u64,
    node: NodeId,
    position: Arc<Position>,
    you: Option<Color>,
    evidence: Mutex<Evidence>,
}

impl Host {
    pub fn new(app: Arc<App>, generation: u64, node: NodeId, position: Arc<Position>, you: Option<Color>, evidence: Evidence) -> Self {
        Self { app, generation, node, position, you, evidence: Mutex::new(evidence) }
    }

    /// Takes out what nothing supports. `partial` for a text that still grows.
    pub fn check(&self, text: &str, partial: bool) -> Checked {
        let e = self.evidence.lock().unwrap();
        if !partial { return e.check(text, &self.position, self.you) }
        check_partial(text, &Known { position: &self.position, allowed: &e.points, proof: &e.proof, you: self.you })
    }

    pub fn sources(&self) -> Vec<Source> {
        let e = self.evidence.lock().unwrap();
        let engine = e.engine.clone().map(|label| Source { kind: SourceKind::Engine, label });
        engine.into_iter().chain(e.board.then(|| Source { kind: SourceKind::Board, label: "Read from the board".into() })).collect()
    }

    fn learn(&self, take: impl FnOnce(&mut Evidence)) {
        take(&mut self.evidence.lock().unwrap());
    }

    fn game<T>(&self, run: impl FnOnce(&mut crate::game::Game) -> T) -> Result<T, String> {
        self.app.with(self.generation, run).ok_or_else(|| "The game was closed.".into())
    }

    fn group_at(&self, point: &str) -> Result<Point, String> {
        let at = Point::from_gtp(point, self.position.size()).ok_or_else(|| format!("{point} is not on this board."))?;
        if self.position.at(at).is_none() { return Err(format!("There is no stone at {point}.")) }
        Ok(at)
    }

    fn position_now(&self) -> Result<Value, String> {
        let facts = self.game(|g| g.position_facts(self.node))?;
        self.learn(|e| e.position(&facts));
        Ok(position_json(&facts))
    }

    fn moves(&self, from: u32, to: u32) -> Result<Vec<MoveFacts>, String> {
        self.game(|g| {
            let line = g.line(self.node);
            let last = line.len() as u32 - 1;
            if from == 0 || from > last {
                return Err(format!("This line has moves 1 to {last}."));
            }
            Ok(line[from as usize..=to.min(last) as usize].iter().filter_map(|&n| g.facts_of(n)).collect())
        })?
    }

    fn one_move(&self, number: u32) -> Result<Value, String> {
        let facts = self.moves(number, number)?.pop().ok_or("There is no such move.")?;
        self.learn(|e| e.played(&facts));
        Ok(json!(facts))
    }

    fn stretch(&self, from: u32, to: u32) -> Result<Value, String> {
        let moves = self.moves(from, to)?;
        self.learn(|e| moves.iter().for_each(|m| e.played(m)));
        let one = |m: &MoveFacts| json!({ "number": m.move_number, "color": m.color, "point": m.point, "verdict": m.verdict, "loss": m.loss, "captured": m.captured });
        Ok(json!(moves.iter().map(one).collect::<Vec<_>>()))
    }

    fn group(&self, point: &str) -> Result<Value, String> {
        self.group_at(point)?;
        let ownership = self.game(|g| g.best(self.node).map(|a| a.ownership.clone()))?.unwrap_or_default();
        let group = group_facts(&self.position, &ownership).into_iter().find(|g| g.stones.iter().any(|s| s == point)).ok_or("Nothing is known about this group.")?;
        let result = json!(group);
        self.learn(|e| { e.text(&result.to_string()); e.board = true; });
        Ok(result)
    }

    fn ladder(&self, point: &str) -> Result<Value, String> {
        let at = self.group_at(point)?;
        let size = self.position.size();
        let chain = self.position.chain(at).ok_or("There is no stone there.")?;
        let names = |points: &[Point]| points.iter().map(|p| p.gtp(size)).collect::<Vec<_>>();
        let tell = |l: Ladder| match l {
            Ladder::Captured(line) => json!({ "caught": true, "line": names(&line) }),
            Ladder::Escapes => json!({ "caught": false, "note": "Atari after atari does not catch it. A slower move still might." }),
            Ladder::Unknown => json!({ "caught": null, "note": "It could not be read out." }),
        };
        let mut result = json!({
            "color": chain.color, "stones": names(&chain.stones), "liberties": names(&chain.liberties), "toPlay": self.position.to_play(),
            "ifTheOtherSidePlaysFirst": tell(ladder::attack(&self.position, at, ladder::NODES)),
        });
        if chain.liberties.len() == 1 {
            result["ifItsOwnerPlaysFirst"] = tell(ladder::defend(&self.position, at, ladder::NODES));
        }
        self.learn(|e| { e.text(&result.to_string()); e.board = true; });
        Ok(result)
    }

    async fn look_at(&self, moves: Vec<String>, first: Option<Color>, after_move: Option<u32>) -> Result<Value, String> {
        let (mut line, mut position) = self.game(|g| {
            let node = match after_move {
                None => self.node,
                Some(n) => {
                    let line = g.line(self.node);
                    *line.get(n as usize).ok_or_else(|| format!("This line has moves 1 to {}.", line.len() - 1))?
                }
            };
            Ok::<_, String>((g.engine_line(node)?, (*g.position(node)).clone()))
        })??;
        let start = line.clone();
        let mut color = first.unwrap_or(position.to_play());
        let by = color;
        let mut captured = [0, 0];
        let mut last = vec![];
        for (i, point) in moves.iter().enumerate() {
            let at = parse_move(point, position.size()).ok_or_else(|| format!("{point} is not on this board."))?;
            if i + 1 == moves.len() && let Some(at) = at {
                last = motifs(&position, color, at).unwrap_or_default();
            }
            let taken = position.play(color, at).map_err(|e| format!("{} can't play {point} there: {e}", name(color)))?;
            captured[color as usize] += taken.len();
            line.moves.push(Play { color, point: point.clone() });
            color = color.other();
        }
        line.to_play = color;
        let mut result = json!({
            "playedFrom": if let Some(n) = after_move { format!("after move {n}") } else { "the position on the board".into() },
            "moves": line.moves[start.moves.len()..], "nextToPlay": color, "capturedByBlack": captured[0], "capturedByWhite": captured[1],
            "lastMoveDoes": last.iter().map(|m| m.text.replace("[[", "").replace("]]", "")).collect::<Vec<_>>(),
        });
        self.learn(|e| {
            e.text(&result.to_string());
            e.board = true;
        });
        match self.compare(&start, &line).await {
            Ok((before, after)) => {
                let gain = (after.score - before.score) * by.sign();
                let reply: Vec<String> = after.candidates.first().map_or(vec![], |c| c.pv.iter().take(REPLY).cloned().collect());
                result["engine"] = json!({
                    "depth": after.depth, "visits": after.visits, "scoreBefore": before.score, "scoreAfter": after.score,
                    "changeForTheSideThatPlayedFirst": gain, "bestReply": reply,
                });
                self.learn(|e| {
                    e.analysis(&before, after_move.is_none());
                    e.analysis(&after, false);
                    // What one side gains the other loses.
                    let color = Some(if gain < 0.0 { by } else { by.other() });
                    e.proof.losses.push(Loss { color, points: gain.abs(), at: moves.first().cloned().unwrap_or_default(), number: None, asked: true });
                    e.text(&result.to_string());
                });
            }
            Err(why) => result["engine"] = json!({ "notAvailable": why }),
        }
        Ok(result)
    }

    /// Both positions by the same network.
    async fn compare(&self, before: &sidestone_core::types::Line, after: &sidestone_core::types::Line) -> Result<(Analysis, Analysis), String> {
        let able = self.app.able();
        if !able.quick { return Err("The engine is not running.".into()) }
        let depth = if able.checked { Depth::Checked } else { Depth::Quick };
        // The settings may change between the two, and then they could not be compared.
        let visits = able.checked.then(|| self.app.engine.checked_visits());
        let ask = |line| self.app.engine.analyse_with(line, Ask { depth, priority: Priority::Hint, visits }, |_| {});
        let (before, after) = (ask(before).await.map_err(|e| e.to_string())?, ask(after).await.map_err(|e| e.to_string())?);
        if before.network != after.network { return Err("The network was changed just now. Try again.".into()) }
        Ok((before, after))
    }
}

impl ToolHost for Host {
    fn call<'a>(&'a self, name: &'a str, args: Value) -> ToolFuture<'a> {
        Box::pin(async move {
            match ToolCall::parse(name, &args)? {
                ToolCall::Position => self.position_now(),
                ToolCall::Move { number } => self.one_move(number),
                ToolCall::LookAt { moves, first, after_move } => self.look_at(moves, first, after_move).await,
                ToolCall::Ladder { point } => self.ladder(&point),
                ToolCall::Group { point } => self.group(&point),
                ToolCall::Game { from, to } => self.stretch(from, to),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sidestone_core::types::Rules;

    #[test]
    fn a_question_brings_points_of_the_board_but_no_numbers() {
        let position = Position::new(19, Rules::Japanese, 6.5).unwrap();
        let mut e = Evidence::new(19);
        e.mention("Did D4 lose 40 points?");
        assert_eq!(e.check("Yes, D4 lost 40 points.", &position, None).removed, 1);
        assert_eq!(e.check("Look at D4 again.", &position, None).removed, 0);
        let known = RecentMove { number: 1, color: Color::Black, point: "D4".into(), verdict: None, loss: Some(9.2) };
        e.passed(&known);
        assert_eq!(e.check("D4 lost about 9 points.", &position, None).removed, 0);
        assert_eq!(e.check("That move lost about 9 points.", &position, None).removed, 1, "another move is meant");
    }
}
