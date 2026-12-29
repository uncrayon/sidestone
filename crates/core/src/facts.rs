//! Turns a position and the engine's numbers into facts: who leads by how much, where the open areas
//! are, which groups are in danger, and what a played move cost. Everything the coach or a model says
//! about a game has to come from here.
use crate::board::{Point, Position, parse_move};
use crate::groups::group_facts;
use crate::motifs::motifs;
use crate::phase::PhaseReading;
use crate::types::{Analysis, Area, Candidate, Color, Depth, GroupFact, Motif, MoveFacts, PositionFacts, Rules, Verdict};
use crate::words::{self, capital, name, region};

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

    /// From this loss on a first look proves nothing, and both sides of the move are looked at again.
    /// At 4 visits large losses are often seen too small: with a limit of 6, asking from 4 points on
    /// missed one mistake more than asking from 3 (21 mistakes in 176 moves, judged by another network).
    pub fn doubt(&self) -> f64 {
        (self.mistake / 2.0).min(3.0)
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

/// Both analyses, when a verdict may rest on them: by the strong network, the same one, and equally deep.
pub fn comparable<'a>(before: Option<&'a Analysis>, after: Option<&'a Analysis>) -> Option<(&'a Analysis, &'a Analysis)> {
    let (b, a) = (before?, after?);
    let sound = |x: &Analysis| x.depth != Depth::Quick && x.score.is_finite();
    (sound(b) && sound(a) && b.depth == a.depth && b.network == a.network).then_some((b, a))
}

/// What a played move did. `before` is the position it was played in, `point` GTP text or "pass".
/// Two first looks that see a loss worth a doubt say nothing: no verdict and no points.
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
    let best = before_analysis.filter(|a| a.depth != Depth::Quick).and_then(|a| a.candidates.first()).cloned();
    let played_best = best.as_ref().is_some_and(|b| b.point.eq_ignore_ascii_case(point));
    let lost = |b: &Analysis, a: &Analysis| ((b.score - a.score) * color.sign()).max(0.0);
    let pair = comparable(before_analysis, after_analysis).filter(|(b, a)| b.depth == Depth::Checked || lost(b, a) < thresholds.doubt());
    let loss = pair.map(|(b, a)| lost(b, a));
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
    let mut rings: Vec<(Point, f64)> = vec![];
    let mut areas = vec![];
    for k in &clusters {
        // On a small board the places are close together: a ring that would lie over another one
        // shrinks to its best move, or is left out.
        let free = |r: &(Point, f64)| rings.iter().all(|o| apart(r.0, o.0) >= r.1 + o.1);
        let Some(ring) = [&k.points[..], &k.points[..1]].into_iter().map(|points| ring(p, points)).find(free) else { continue };
        areas.push(area(p, a, groups, k, ring, areas.len()));
        rings.push(ring);
        if areas.len() == AREAS { break }
    }
    areas
}

/// As the crow flies.
fn apart(a: Point, b: Point) -> f64 {
    (f64::from(a.x) - f64::from(b.x)).hypot(f64::from(a.y) - f64::from(b.y))
}

fn area(p: &Position, a: &Analysis, groups: &[GroupFact], k: &Cluster, (center, radius): (Point, f64), nth: usize) -> Area {
    let size = p.size();
    let best = k.points[0];
    let around: Vec<Point> = p.points().filter(|q| q.distance(center) as f64 <= radius + 1.0).collect();
    let doubt = |q: &Point| a.ownership.get(p.index(*q)).map_or(0.0, |v| 1.0 - v.abs().min(1.0) as f64);
    let value: f64 = around.iter().map(doubt).sum();
    Area {
        label: ["A", "B", "C"][nth].into(),
        name: capital(region(best, size)),
        center: center.gtp(size),
        radius,
        text: why(p, best, groups, value / around.len() as f64, elsewhere(p, a, k)),
        value,
    }
}

/// Under about this many points the engine's numbers say nothing: a move that loses less is fine.
const FINE: f64 = 1.5;

/// A move is urgent when every other place costs at least this much more, by moves the engine did look at.
const URGENT: f64 = 3.0;

/// What playing far away instead would cost. None when the engine did not look at a move there twice,
/// which proves nothing about what it would cost.
fn elsewhere(p: &Position, a: &Analysis, k: &Cluster) -> Option<f64> {
    let far = |c: &&Candidate| Point::from_gtp(&c.point, p.size()).is_none_or(|at| at.distance(k.points[0]) > near(p.size()));
    a.candidates.iter().filter(|c| c.visits >= 2).filter(far).map(|c| c.loss - k.best.loss).reduce(f64::min)
}

/// A ring that holds the points, as far as they fit, but is not centred on the best one. Its size goes
/// with the board: two to four lines on a large one, not half of a small one.
fn ring(p: &Position, points: &[Point]) -> (Point, f64) {
    let size = p.size();
    let scale = f64::from(size) / 19.0;
    // Room for the best point beside the centre at least.
    let (least, most) = ((2.0 * scale).max(1.2), (4.0 * scale).max(2.05));
    let mean = |f: fn(&Point) -> u8| (points.iter().map(|q| f(q) as f64).sum::<f64>() / points.len() as f64).round() as u8;
    let mut center = Point::new(mean(|q| q.x), mean(|q| q.y));
    if center == points[0] {
        // Which side the ring leans to depends on the board, so it cannot be learnt as a rule.
        let sides: Vec<Point> = center.neighbours(size).chain(center.diagonals(size)).collect();
        let pick = p.stone_count() * 7 + p.index(center);
        center = sides[pick % sides.len()];
    }
    let far = points.iter().map(|q| apart(*q, center)).fold(0.0, f64::max);
    // Moves too far apart for one ring: it goes round the best one.
    if far + 0.6 > most && points.len() > 1 {
        return ring(p, &points[..points.len() - 1]);
    }
    (center, (far + 0.6).clamp(least, most))
}

/// Why the area matters, from what the best move there does and which groups stand near it.
fn why(p: &Position, best: Point, groups: &[GroupFact], doubt: f64, elsewhere: Option<f64>) -> String {
    let (me, you) = (name(p.to_play()), name(p.to_play().other()));
    let urgent = if elsewhere.is_some_and(|cost| cost >= URGENT) { "Urgent. " } else { "" };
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
    } else if let Some(cost) = elsewhere.filter(|&cost| cost >= FINE) {
        // A calm map can still hold the one move that counts.
        format!("{}Playing elsewhere would cost about {}.", if cost >= Thresholds::default().mistake { "Big. " } else { "" }, words::points(cost))
    } else if elsewhere.is_none() {
        "KataGo looks for its move almost only here.".into()
    } else if doubt >= 0.45 {
        "Big. This area is not decided yet.".into()
    } else if doubt >= 0.2 {
        "The border here is still open.".into()
    } else {
        "Small. Most of this area is decided.".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phase::alone;

    /// Candidates as "E5 loss visits" on a board, with nothing decided on the map.
    fn seen(rows: &str, candidates: &[(&str, f64, u32)]) -> PositionFacts {
        let p = Position::from_board(rows, Rules::Japanese, 6.5, Color::Black).unwrap();
        let one = |&(point, loss, visits): &(&str, f64, u32)| Candidate { point: point.into(), visits, winrate: 0.5, score: -loss, loss, pv: vec![point.into()] };
        let a = Analysis {
            depth: Depth::Checked, network: "b18".into(), visits: 40, winrate: 0.5, score: 0.0, score_stdev: 1.0, candidates: candidates.iter().map(one).collect(),
            ownership: vec![0.1; p.points().count()], ownership_stdev: vec![],
        };
        position_facts(&p, Some(&a), &alone(&p, Some(&a)))
    }

    fn nine(stones: &str) -> String {
        format!(".........\n.........\n{stones}{}", "\n.........".repeat(6))
    }

    #[test]
    fn a_stone_alone_in_the_opening_is_neither_in_danger_nor_urgent() {
        let f = seen(&nine("..X......"), &[("D6", 0.0, 30), ("G3", 9.0, 1)]);
        assert_eq!((f.groups[0].status.as_str(), f.groups[0].text.as_str()), ("settled", "No enemy stone is close."));
        assert!(!f.opportunities[0].text.contains("safe") && !f.opportunities[0].text.contains("Urgent"), "{}", f.opportunities[0].text);
        let f = seen(&nine("..XO....."), &[("D6", 0.0, 30), ("G3", 2.0, 8)]);
        assert_eq!((f.groups[0].status.as_str(), f.opportunities[0].text.as_str()), ("weak", "Black's stones here are not safe yet."));
    }

    #[test]
    fn only_a_price_the_engine_found_makes_a_place_urgent() {
        let text = |candidates: &[(&str, f64, u32)]| seen(&nine("..XO....."), candidates).opportunities[0].text.clone();
        assert!(!text(&[("D6", 0.0, 39), ("G3", 9.0, 1)]).contains("Urgent"), "one visit is a guess");
        assert!(!text(&[("D6", 0.0, 39)]).contains("Urgent"), "no visit proves nothing");
        assert!(text(&[("D6", 0.0, 30), ("G3", 4.0, 8)]).starts_with("Urgent. "));
    }

    #[test]
    fn rings_do_not_lie_over_each_other_and_do_not_show_the_move() {
        let spots = [("E5", 0.0, 9), ("C7", 0.1, 8), ("G3", 0.2, 7), ("C3", 0.3, 6), ("G7", 0.4, 5), ("D5", 0.5, 4), ("F4", 0.6, 3)];
        for rows in [".........\n".repeat(9), "...................\n".repeat(19)] {
            let f = seen(rows.trim_end(), &spots);
            let size = if rows.len() < 100 { 9 } else { 19 };
            let rings: Vec<(Point, f64)> = f.opportunities.iter().map(|o| (Point::from_gtp(&o.center, size).unwrap(), o.radius)).collect();
            assert!(rings.iter().all(|r| r.1 <= f64::from(size) / 4.0), "{rings:?}");
            for (i, a) in rings.iter().enumerate() {
                assert!(rings[..i].iter().all(|b| apart(a.0, b.0) >= a.1 + b.1), "{rings:?}");
            }
            let best = Point::from_gtp("E5", size).unwrap();
            assert!(rings[0].0 != best && apart(rings[0].0, best) < rings[0].1);
        }
    }
}
