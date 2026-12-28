//! Turns a position and the engine's numbers into facts: who leads by how much, where the open areas
//! are, which groups are in danger, and what a played move cost. Everything the coach or a model says
//! about a game has to come from here.
use crate::board::{Point, Position, parse_move};
use crate::groups::group_facts;
use crate::motifs::motifs;
use crate::phase::PhaseReading;
use crate::types::{Analysis, Area, Candidate, Color, Depth, GroupFact, Motif, MoveFacts, PositionFacts, Rules, Verdict};
use crate::words::{capital, name, region};

/// Points a move must lose to be called slack, a mistake or a blunder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    pub slack: f64,
    pub mistake: f64,
    pub blunder: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self { slack: 2.0, mistake: 5.0, blunder: 10.0 }
    }
}

impl Thresholds {
    /// From the settings. A mistake can be set lower than slack, and then nothing is slack.
    pub fn new(mistake: f64, blunder: f64) -> Self {
        Self { mistake, blunder: blunder.max(mistake), ..Self::default() }
    }

    fn verdict(&self, loss: f64) -> Verdict {
        match loss {
            l if l >= self.blunder => Verdict::Blunder,
            l if l >= self.mistake => Verdict::Mistake,
            l if l >= self.slack => Verdict::Slack,
            _ => Verdict::Good,
        }
    }
}

/// Share of `stdev / sqrt(visits)` an estimate moves by itself. When the engine's own first choice was
/// played, the score should not change: over 265 such moves in two games, searched with the quick
/// network, more than nine in ten changes were smaller than this. Not yet measured for the strong one.
const NOISE: f64 = 0.5;

/// How many points the engine's estimate moves by itself at this depth. A smaller loss proves nothing.
pub fn noise(a: &Analysis) -> f64 {
    NOISE * a.score_stdev / (a.visits.max(1) as f64).sqrt()
}

/// Both analyses, when a verdict may rest on them: Checked, and by the same network.
pub fn comparable<'a>(before: Option<&'a Analysis>, after: Option<&'a Analysis>) -> Option<(&'a Analysis, &'a Analysis)> {
    let (b, a) = (before?, after?);
    let sound = |x: &Analysis| x.depth == Depth::Checked && x.score.is_finite();
    (sound(b) && sound(a) && b.network == a.network).then_some((b, a))
}

/// What a played move did. `before` is the position it was played in, `point` GTP text or "pass".
pub fn move_facts(
    before: &Position,
    color: Color,
    point: &str,
    before_analysis: Option<&Analysis>,
    after_analysis: Option<&Analysis>,
    thresholds: &Thresholds,
) -> MoveFacts {
    let at = parse_move(point, before.size()).flatten();
    let captured = at.and_then(|p| before.clone().play_record(color, Some(p)).ok()).map_or(0, |c| c.len() as u32);
    let best = before_analysis.filter(|a| a.depth == Depth::Checked).and_then(|a| a.candidates.first()).cloned();
    let played_best = best.as_ref().is_some_and(|b| b.point.eq_ignore_ascii_case(point));
    let pair = comparable(before_analysis, after_analysis);
    let loss = pair.map(|(b, a)| ((b.score - a.score) * color.sign()).max(0.0));
    let verdict = pair.zip(loss).map(|((b, a), loss)| match thresholds.verdict(loss) {
        _ if played_best => Verdict::Best,
        _ if loss <= noise(b).max(noise(a)) => Verdict::Good,
        v => v,
    });
    let punish = match (verdict, pair) {
        (Some(v), Some((_, a))) if v >= Verdict::Slack => a.candidates.first().map_or(vec![], |c| c.pv.iter().take(6).cloned().collect()),
        _ => vec![],
    };
    let motifs_at = |p: Option<Point>| p.and_then(|p| motifs(before, color, p).ok()).unwrap_or_default();
    MoveFacts {
        move_number: before.move_number() + 1,
        color,
        point: at.map_or("pass".into(), |p| p.gtp(before.size())),
        verdict,
        loss,
        score_before: pair.map(|(b, _)| b.score),
        score_after: pair.map(|(_, a)| a.score),
        punish,
        motifs: motifs_at(at),
        best_motifs: motifs_at(best.as_ref().and_then(|b| Point::from_gtp(&b.point, before.size()))),
        best,
        captured,
    }
}

/// What is known about a position. Works without an analysis, from the board alone.
pub fn position_facts(p: &Position, analysis: Option<&Analysis>, phase: &PhaseReading) -> PositionFacts {
    let ownership = analysis.map_or(&[][..], |a| &a.ownership);
    let groups = group_facts(p, ownership);
    let points = analysis.and_then(|a| estimate_points(p, a));
    PositionFacts {
        move_number: p.move_number(),
        to_play: p.to_play(),
        phase: phase.phase,
        phase_text: phase.text.clone(),
        depth: analysis.map(|a| a.depth),
        score: analysis.map(|a| a.score),
        winrate: analysis.map(|a| a.winrate),
        black_points: points.map(|t| t.0),
        white_points: points.map(|t| t.1),
        opportunities: analysis.map_or(vec![], |a| opportunities(p, a, &groups)),
        groups,
    }
}

/// Black's and White's points by the ownership map, White's with komi. Shared out so that their
/// difference is exactly the engine's score.
fn estimate_points(p: &Position, a: &Analysis) -> Option<(f64, f64)> {
    if a.ownership.len() != p.size() as usize * p.size() as usize {
        return None;
    }
    let area = !matches!(p.rules(), Rules::Japanese | Rules::Korean);
    let mut points = [0.0, p.komi()];
    if !area {
        points[0] += p.captures(Color::Black) as f64;
        points[1] += p.captures(Color::White) as f64;
    }
    for q in p.points() {
        let owned = a.ownership[p.index(q)] as f64;
        let owner = if owned > 0.0 { Color::Black } else { Color::White };
        // By territory a stone on its own ground counts nothing, and a dead one counts twice.
        let worth = match p.at(q) {
            _ if area => 1.0,
            None => 1.0,
            Some(c) if c == owner => 0.0,
            Some(_) => 2.0,
        };
        points[owner as usize] += owned.abs() * worth;
    }
    let off = (a.score - (points[0] - points[1])) / 2.0;
    let (black, white) = (points[0] + off, points[1] - off);
    let lift = (-black.min(white)).max(0.0);
    Some((black + lift, white + lift))
}

// --- Opportunities ---------------------------------------------------------------------------

const AREAS: usize = 3;
/// Moves this close together belong to one area: a fifth of the board, or a small one would be all one area.
fn near(size: u8) -> u8 {
    (f64::from(size) / 5.0).round() as u8
}

struct Cluster<'a> {
    points: Vec<Point>,
    best: &'a Candidate,
    visits: u32,
}

/// Up to three areas worth a look, best first, from the engine's candidates. They say where and why,
/// not which point: the ring is never centred on the move itself.
fn opportunities(p: &Position, a: &Analysis, groups: &[GroupFact]) -> Vec<Area> {
    let mut clusters: Vec<Cluster> = vec![];
    for (i, c) in a.candidates.iter().enumerate() {
        let Some(at) = Point::from_gtp(&c.point, p.size()) else { continue };
        // One visit is only the network's first guess.
        if i > 0 && c.visits < 2 {
            continue;
        }
        match clusters.iter_mut().find(|k| k.points[0].distance(at) <= near(p.size())) {
            Some(k) => {
                k.points.push(at);
                k.visits += c.visits;
            }
            None => clusters.push(Cluster { points: vec![at], best: c, visits: c.visits }),
        }
    }
    let worst = Thresholds::default().mistake.max(noise(a));
    clusters.retain(|k| k.best.loss <= worst && k.visits > 0);
    clusters.iter().take(AREAS).enumerate().map(|(i, k)| area(p, a, groups, k, i)).collect()
}

fn area(p: &Position, a: &Analysis, groups: &[GroupFact], k: &Cluster, nth: usize) -> Area {
    let size = p.size();
    let best = k.points[0];
    let (center, radius) = ring(p, &k.points);
    let around: Vec<Point> = p.points().filter(|q| q.distance(center) as f64 <= radius + 1.0).collect();
    let doubt = |q: &Point| a.ownership.get(p.index(*q)).map_or(0.0, |v| 1.0 - v.abs().min(1.0) as f64);
    let value: f64 = around.iter().map(doubt).sum();
    Area {
        label: ["A", "B", "C"][nth].into(),
        name: capital(region(best, size)),
        center: center.gtp(size),
        radius,
        text: why(p, best, groups, value / around.len() as f64, pressing(p, a, k)),
        value,
    }
}

/// Whether the move there can't wait: playing far away instead would cost something.
fn pressing(p: &Position, a: &Analysis, k: &Cluster) -> bool {
    let far = |c: &&Candidate| c.visits >= 3 && Point::from_gtp(&c.point, p.size()).is_none_or(|at| at.distance(k.points[0]) > near(p.size()));
    a.candidates.iter().filter(far).all(|c| c.loss >= k.best.loss + 0.5)
}

/// A ring that holds the points but is not centred on the best one.
fn ring(p: &Position, points: &[Point]) -> (Point, f64) {
    let size = p.size();
    let mean = |f: fn(&Point) -> u8| (points.iter().map(|q| f(q) as f64).sum::<f64>() / points.len() as f64).round() as u8;
    let mut center = Point::new(mean(|q| q.x), mean(|q| q.y));
    if center == points[0] {
        // Which side the ring leans to depends on the board, so it cannot be learnt as a rule.
        let sides: Vec<Point> = center.neighbours(size).chain(center.diagonals(size)).collect();
        let pick = p.stone_count() * 7 + p.index(center);
        center = sides[pick % sides.len()];
    }
    let far = points.iter().map(|q| ((q.x as f64 - center.x as f64).powi(2) + (q.y as f64 - center.y as f64).powi(2)).sqrt()).fold(0.0, f64::max);
    (center, (far + 0.6).clamp(2.0, 4.0))
}

/// Why the area matters, from what the best move there does and which groups stand near it.
fn why(p: &Position, best: Point, groups: &[GroupFact], doubt: f64, pressing: bool) -> String {
    let (me, you) = (name(p.to_play()), name(p.to_play().other()));
    let urgent = if pressing { "Urgent. " } else { "" };
    let found: Vec<Motif> = motifs(p, p.to_play(), best).unwrap_or_default();
    let does = |kinds: &[&str]| found.iter().any(|m| kinds.contains(&m.kind.as_str()));
    let near = |color: Color, status: &[&str]| {
        groups.iter().any(|g| {
            let close = |s: &String| Point::from_gtp(s, p.size()).is_some_and(|s| s.distance(best) <= 2);
            g.color == color && status.contains(&g.status.as_str()) && g.stones.iter().any(close)
        })
    };
    if does(&["saveFromAtari"]) {
        format!("{urgent}{me}'s stones here are in atari.")
    } else if does(&["capture"]) {
        format!("{urgent}{me} can capture here.")
    } else if does(&["connect"]) {
        format!("{urgent}{me}'s stones here can be cut apart.")
    } else if does(&["cut"]) {
        format!("{urgent}{you}'s stones here can be cut apart.")
    } else if near(p.to_play(), &["atari", "weak"]) {
        format!("{urgent}{me}'s stones here are not safe yet.")
    } else if near(p.to_play().other(), &["atari", "weak"]) {
        format!("{you}'s stones here are not safe yet.")
    } else if does(&["cornerOpen", "cornerEnclosure", "cornerApproach"]) {
        "Big. The corner is still open.".into()
    } else if doubt >= 0.45 {
        "Big. This area is not decided yet.".into()
    } else if doubt >= 0.2 {
        "The border here is still open.".into()
    } else {
        "Small. Most of this area is decided.".into()
    }
}
