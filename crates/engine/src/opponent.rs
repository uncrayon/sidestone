//! Playing like a person of a given rank, and counting a finished game.
use crate::analysis::{Ask, Priority, cut, position};
use crate::host::{Engine, Slot};
use crate::process::Reply;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sidestone_core::board::{Point, Position};
use sidestone_core::types::{Analysis, Color, Depth, Line, Rules};
use std::hash::{BuildHasher, RandomState};

/// Searches behind a human-like move. They only decide about passing and resigning, as KataGo's
/// guide to the human network advises: the move itself is drawn from what people play.
const JUDGE_VISITS: u32 = 60;
/// Enough where neither is in question, and a third of the work on a processor. Never one: then
/// there is no candidate at all, which would read as a pass.
const GLANCE_VISITS: u32 = 16;
/// A pass that costs less than this means there is nothing left to play for.
const PASS_COST: f64 = 0.5;
/// Own turns in a row that must look lost before resigning.
const LOST_TURNS: usize = 10;
const LOST: f64 = 0.01;

/// Who to play against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Level {
    /// "20k" to "1k", "1d" to "9d". Always valid.
    Rank(String),
    /// The strongest installed network at its best.
    Max,
}

impl std::str::FromStr for Level {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        let s = s.trim().to_lowercase();
        if s == "max" { return Ok(Level::Max); }
        let fits = |end: char, most: u32| s.strip_suffix(end).and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=most).contains(n)).map(|n| format!("{n}{end}"));
        fits('k', 20).or_else(|| fits('d', 9)).map(Level::Rank).ok_or_else(|| Error::Other(format!("\"{s}\" isn't a rank. Choose one from 20k to 9d.")))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "point")]
pub enum Action { Play(String), Pass, Resign }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub action: Action,
    /// Who chose, for the interface: "Human network, 8k" or "Engine, strong network".
    pub label: String,
}

/// A finished game counted with the engine's idea of which stones are dead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinalScore {
    pub black: f64,
    /// Komi and any handicap points included.
    pub white: f64,
    /// Black's lead.
    pub score: f64,
    /// As SGF writes it: "B+5.5", "W+0.5", "Draw".
    pub result: String,
    pub dead: Vec<String>,
    /// Empty points nobody owns.
    pub neutral: Vec<String>,
    /// False when the count and the engine's own score are more than three points apart: the
    /// borders are probably still open.
    pub settled: bool,
    /// Always "Estimate by the engine".
    pub label: String,
}

impl Engine {
    /// The next move for the side to play. A rank needs the human network and fails with
    /// `Error::Missing` without it: no other network plays like a person of that rank.
    pub async fn choose(&self, line: &Line, level: &Level) -> Result<Choice> {
        let board = Position::from_line(line).map_err(|e| Error::Position(e.to_string()))?;
        let (action, label) = match level {
            Level::Rank(rank) => (self.like_a_person(line, &board, rank).await?, format!("Human network, {rank}")),
            Level::Max => {
                let visits = self.checked_visits();
                let a = self.with_best_network(line, visits, visits.max(200)).await?;
                let name = if a.depth == Depth::Checked { "strong" } else { "quick" };
                let best = a.candidates.first().map_or("pass", |c| c.point.as_str()).to_string();
                (self.settle(line, &board, best, a.winrate, a.score).await?, format!("Engine, {name} network"))
            }
        };
        Ok(Choice { action, label })
    }

    /// Asks the strong network, or the quick one where the strong one is missing or fails.
    async fn with_best_network(&self, line: &Line, strong: u32, quick: u32) -> Result<Analysis> {
        let ask = |depth, visits| self.analyse_with(line, Ask { depth, priority: Priority::Current, visits: Some(visits) }, |_| {});
        if self.strong_runs() {
            match ask(Depth::Checked, strong).await {
                Err(Error::Failed(_)) => {}
                answer => return answer,
            }
        }
        ask(Depth::Quick, quick).await
    }

    async fn like_a_person(&self, line: &Line, board: &Position, rank: &str) -> Result<Action> {
        let glance = !nearly_over(board) && self.0.about().await?.on_cpu();
        let mut reply = self.like_people(line, rank, if glance { GLANCE_VISITS } else { JUDGE_VISITS }).await?;
        // A pass or a lost game is looked at properly before anything follows from it.
        if glance && (best(&reply).eq_ignore_ascii_case("pass") || reply.root_info.as_ref().is_some_and(|r| may_resign(line) && behind(line, r.winrate, r.score_lead))) {
            reply = self.like_people(line, rank, JUDGE_VISITS).await?;
        }
        let root = reply.root_info.as_ref().ok_or_else(|| Error::Other("The engine gave no answer for this position.".into()))?;
        let choice = if best(&reply).eq_ignore_ascii_case("pass") { "pass".into() } else { draw(&reply, board, line.to_play, chance())? };
        self.settle(line, board, choice, root.winrate, root.score_lead).await
    }

    /// The quick network's search, with how often people of the rank play each point.
    async fn like_people(&self, line: &Line, rank: &str, visits: u32) -> Result<Reply> {
        let mut query = position(line)?;
        query["maxVisits"] = json!(visits);
        query["includePolicy"] = json!(true);
        // Unlike analysis, people answer the last move: the history has to count.
        query["overrideSettings"] = json!({"humanSLProfile": format!("rank_{rank}"), "ignorePreRootHistory": false, "rootNumSymmetriesToSample": 2});
        self.0.search(Slot::Human, query, Priority::Current, |_| {}).await
    }

    /// Passes when nothing is left to play for, resigns when it has been hopeless for long, and
    /// otherwise plays `wanted`.
    async fn settle(&self, line: &Line, board: &Position, wanted: String, winrate: f64, score: f64) -> Result<Action> {
        let area = line.size as usize * line.size as usize;
        if may_resign(line) && behind(line, winrate, score) && self.lost_for_long(line).await? { return Ok(Action::Resign); }
        if wanted.eq_ignore_ascii_case("pass") { return Ok(Action::Pass); }
        // A long capturing dance in settled territory ends here at the latest.
        if line.moves.len() > area * 3 { return Ok(Action::Pass); }
        if nearly_over(board) && self.pass_costs(line, score).await? < PASS_COST { return Ok(Action::Pass); }
        Ok(Action::Play(wanted))
    }

    /// Whether the last own turns were all lost too. Asks the quick network, which mostly knows them from the graph.
    async fn lost_for_long(&self, line: &Line) -> Result<bool> {
        for back in 1..LOST_TURNS {
            let Some(turn) = line.moves.len().checked_sub(back * 2) else { return Ok(false) };
            let a = self.analyse(&cut(line, turn), Depth::Quick, Priority::Current).await?;
            if !behind(line, a.winrate, a.score) { return Ok(false); }
        }
        Ok(true)
    }

    async fn pass_costs(&self, line: &Line, score: f64) -> Result<f64> {
        let mut query = position(line)?;
        query["maxVisits"] = json!(JUDGE_VISITS);
        query["allowMoves"] = json!([{"player": if line.to_play == Color::Black { "B" } else { "W" }, "moves": ["pass"], "untilDepth": 1}]);
        let reply = self.0.search(Slot::Quick, query, Priority::Current, |_| {}).await?;
        let after = reply.root_info.map_or(f64::MAX, |r| r.score_lead);
        Ok((score - after) * line.to_play.sign())
    }

    /// Counts a game after both sides passed. An estimate: the engine decides which stones are dead.
    pub async fn final_score(&self, line: &Line) -> Result<FinalScore> {
        // The closing passes are left out: with them KataGo sees a clean-up phase, not the game.
        let mut end = line.moves.len();
        while end > 0 && line.moves[end - 1].point.eq_ignore_ascii_case("pass") { end -= 1; }
        let line = cut(line, end);
        let board = Position::from_line(&line).map_err(|e| Error::Position(e.to_string()))?;
        let a = self.with_best_network(&line, JUDGE_VISITS, JUDGE_VISITS).await?;
        count(&line, &board, &a)
    }
}

/// The first choice of the search, or a pass when it has none.
fn best(reply: &Reply) -> &str { reply.move_infos.iter().min_by_key(|m| m.order).map_or("pass", |m| m.r#move.as_str()) }

/// From here on a pass may be the right move, and is weighed against the best one.
fn nearly_over(board: &Position) -> bool { board.stone_count() * 2 > board.size() as usize * board.size() as usize || board.passes() > 0 }

/// Nobody gives up early in a game.
fn may_resign(line: &Line) -> bool { line.moves.len() * 10 > line.size as usize * line.size as usize * 4 }

/// Whether the side to play has all but lost.
fn behind(line: &Line, winrate: f64, score: f64) -> bool {
    let mine = if line.to_play == Color::Black { winrate } else { 1.0 - winrate };
    mine < LOST && -score * line.to_play.sign() > line.size as f64
}

/// A move drawn as often as people of the rank play it. Moves under one chance in a hundred are
/// made rarer still, as KataGo's example settings do, so that slips stay human.
fn draw(reply: &Reply, board: &Position, color: Color, chance: f64) -> Result<String> {
    const RARE: f64 = 0.01;
    const TEMPERATURE: f64 = 0.7;
    let area = board.size() as usize * board.size() as usize;
    if reply.human_policy.len() != area + 1 { return Err(Error::Other("The human network gave no answer. Check that it is the right file.".into())); }
    let mut moves: Vec<(Point, f64)> = board.points().filter_map(|p| {
        let w = reply.human_policy[board.index(p)];
        (w > 0.0).then(|| (p, if w < RARE { RARE * (w / RARE).powf(1.0 / TEMPERATURE) } else { w }))
    }).collect();
    let mut chance = chance;
    while !moves.is_empty() {
        let mut left = chance * moves.iter().map(|m| m.1).sum::<f64>();
        let at = moves.iter().position(|m| { left -= m.1; left < 0.0 }).unwrap_or(moves.len() - 1);
        let (p, _) = moves.swap_remove(at);
        if board.is_legal(color, p) { return Ok(p.gtp(board.size())); }
        // A superko the engine reads differently. Draw again.
        chance = self::chance();
    }
    Ok("pass".into())
}

/// A random number from 0 up to 1. The standard library's hash keys are random enough for this.
fn chance() -> f64 { (RandomState::new().hash_one(0u8) >> 11) as f64 / (1u64 << 53) as f64 }

fn count(line: &Line, board: &Position, a: &Analysis) -> Result<FinalScore> {
    let area = line.size as usize * line.size as usize;
    if a.ownership.len() != area { return Err(Error::Other("The engine gave no territory for this position.".into())); }
    let by_area = !matches!(line.rules, Rules::Japanese | Rules::Korean);
    let mut points = [0.0, 0.0];
    let mut dead = vec![];
    let mut is_dead = vec![false; area];
    for chain in board.chains() {
        let mean = chain.stones.iter().map(|&p| a.ownership[board.index(p)] as f64).sum::<f64>() / chain.stones.len() as f64;
        if mean * chain.color.sign() < -0.5 {
            for &p in &chain.stones { is_dead[board.index(p)] = true; dead.push(p.gtp(line.size)); }
            // As prisoners. Their points are counted below as territory.
            if !by_area { points[chain.color.other() as usize] += chain.stones.len() as f64; }
        } else if by_area {
            points[chain.color as usize] += chain.stones.len() as f64;
        }
    }
    let mut neutral = vec![];
    let mut seen: Vec<bool> = board.points().map(|p| board.at(p).is_some() && !is_dead[board.index(p)]).collect();
    for start in board.points() {
        if std::mem::replace(&mut seen[board.index(start)], true) { continue; }
        // One open region and the living colours around it.
        let (mut region, mut next, mut beside) = (vec![start], 0, [false; 2]);
        while let Some(&p) = region.get(next) {
            next += 1;
            for n in p.neighbours(line.size) {
                let i = board.index(n);
                match board.at(n) {
                    Some(c) if !is_dead[i] => beside[c as usize] = true,
                    _ => if !std::mem::replace(&mut seen[i], true) { region.push(n) },
                }
            }
        }
        // Between two colours lie the points nobody filled, where the engine still leans to one side.
        let sure = if beside == [true, true] { 0.8 } else { 0.5 };
        for p in region {
            match a.ownership[board.index(p)] {
                o if o > sure => points[Color::Black as usize] += 1.0,
                o if o < -sure => points[Color::White as usize] += 1.0,
                _ => neutral.push(p.gtp(line.size)),
            }
        }
    }
    if !by_area { for c in [Color::Black, Color::White] { points[c as usize] += board.captures(c) as f64; } }
    let [black, white] = points;
    let white = white + line.komi + handicap_points(line);
    let score = black - white;
    let result = match score { s if s > 0.0 => format!("B+{s}"), s if s < 0.0 => format!("W+{}", -s), _ => "Draw".into() };
    Ok(FinalScore { black, white, score, result, dead, neutral, settled: (score - a.score).abs() <= 3.0, label: "Estimate by the engine".into() })
}

/// Chinese and AGA rules pay White for handicap stones. KataGo counts the same way.
fn handicap_points(line: &Line) -> f64 {
    let stones = line.setup.len();
    if stones < 2 || line.setup.iter().any(|s| s.color == Color::White) { return 0.0; }
    match line.rules { Rules::Chinese => stones as f64, Rules::Aga => stones as f64 - 1.0, _ => 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ranks() {
        assert_eq!("10K".parse::<Level>().unwrap(), Level::Rank("10k".into()));
        assert_eq!("max".parse::<Level>().unwrap(), Level::Max);
        for bad in ["0k", "21k", "10d", "k", "5", "9p", "-1k"] { assert!(bad.parse::<Level>().is_err(), "{bad}"); }
    }

    #[test]
    fn draws_moves_as_often_as_people_play_them() {
        let board = Position::from_board("X.\n..", Rules::Japanese, 0.5, Color::White).unwrap();
        // The network calls B1 likely, B2 rare, and the taken point impossible.
        let reply = Reply { human_policy: vec![-1.0, 0.004, 0.2, 0.796, 0.0], ..Default::default() };
        let (mut b1, mut b2) = (0, 0);
        for i in 0..1000 {
            match draw(&reply, &board, Color::White, i as f64 / 1000.0).unwrap().as_str() { "B1" => b1 += 1, "B2" => b2 += 1, "A1" => {} other => panic!("{other}") }
        }
        assert!((790..=802).contains(&b1), "{b1}");
        assert!((1..4).contains(&b2), "rare moves stay possible but get rarer: {b2}");
    }

    #[test]
    fn counts_both_ways() {
        // Black holds the left two columns and White the right two; the white stone at A3 is dead.
        let rows = ".X.O.\n.X.O.\nOX.O.\n.X.O.\n.X.O.";
        let own: Vec<f32> = [0.9, 0.9, 0.1, -0.9, -0.9].repeat(5);
        let a = Analysis { depth: Depth::Checked, network: String::new(), visits: 1, winrate: 0.5, score: 1.5, score_stdev: 0.0, candidates: vec![], ownership: own, ownership_stdev: vec![] };
        let count = |rules, komi| {
            let line = Line { size: 5, rules, komi, setup: vec![], moves: vec![], to_play: Color::Black };
            count(&line, &Position::from_board(rows, rules, komi, Color::Black).unwrap(), &a).unwrap()
        };
        let japan = count(Rules::Japanese, 0.5);
        // Five points and a prisoner against five and komi.
        assert_eq!((japan.black, japan.white, japan.result.as_str()), (6.0, 5.5, "B+0.5"));
        assert_eq!((japan.dead.join(" "), japan.neutral.len()), ("A3".into(), 5));
        let china = count(Rules::Chinese, 0.0);
        assert_eq!((china.black, china.white, china.result.as_str()), (10.0, 10.0, "Draw"));
    }
}
