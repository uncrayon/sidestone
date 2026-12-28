//! Opening, middle game or endgame, and why. The label follows a game move by move and changes only
//! when several positions in a row agree, so it does not flicker.
use crate::board::Position;
use crate::groups::group_facts;
use crate::types::{Analysis, Phase};
use crate::words::{capital, count, points};

/// How many positions in a row must point to a new phase.
const AGREE: u32 = 3;
/// The board counts as still open while this share of it is undecided by the ownership map.
const OPEN: f64 = 0.68;
/// The opening ends by this share of stones on the board even when the map is still open.
const OPENING_MAX: f64 = 0.17;
const OPENING_MIN: f64 = 0.10;
/// The endgame begins when this little is undecided, and is taken back when this much opens up again.
const CLOSED: f64 = 0.16;
const REOPENED: f64 = 0.30;
/// Score spread per board line. A fight that decides the game keeps it high while the map looks calm.
const CALM: f64 = 1.1;
/// Points the worst of the engine's own candidates loses while a fight goes on. Under it the borders are left.
const FIGHT: f64 = 5.0;
/// Without an engine: the share of the board under stones, or that together with small areas one
/// colour encloses.
const FILLED: f64 = 0.55;
const ENCLOSED: f64 = 0.80;

/// The numbers a phase is read from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Signals {
    /// Stones on the board, 0 to 1.
    pub fullness: f64,
    /// Average doubt of the ownership map, 0 to 1.
    pub undecided: Option<f64>,
    /// The engine's score spread divided by the board size.
    pub spread: Option<f64>,
    /// Without an engine: stones and points only one colour touches, 0 to 1.
    pub enclosed: f64,
    /// Points the worst of the engine's own candidates loses.
    pub swing: Option<f64>,
}

impl Signals {
    pub fn read(p: &Position, analysis: Option<&Analysis>) -> Self {
        let area = p.size() as f64 * p.size() as f64;
        let map = analysis.map(|a| &a.ownership).filter(|o| o.len() as f64 == area);
        Self {
            fullness: p.stone_count() as f64 / area,
            undecided: map.map(|o| o.iter().map(|v| 1.0 - v.abs().min(1.0) as f64).sum::<f64>() / area),
            spread: analysis.map(|a| a.score_stdev / p.size() as f64),
            enclosed: enclosed(p) / area,
            swing: analysis.and_then(|a| a.candidates.iter().filter(|c| c.visits > 1).map(|c| c.loss).reduce(f64::max)),
        }
    }

    fn opening_over(&self) -> bool {
        self.fullness >= OPENING_MAX || self.fullness >= OPENING_MIN && self.undecided.map_or(self.fullness >= 0.133, |u| u < OPEN)
    }

    fn endgame(&self) -> bool {
        match (self.undecided, self.spread) {
            (Some(u), Some(s)) => u <= CLOSED && s <= CALM && !self.fight(),
            _ => self.fullness >= FILLED || self.fullness >= 0.35 && self.enclosed >= ENCLOSED,
        }
    }

    fn fighting_again(&self) -> bool {
        self.undecided.is_some_and(|u| u >= REOPENED) || self.fight()
    }

    fn fight(&self) -> bool {
        self.swing.is_some_and(|v| v >= FIGHT)
    }
}

/// Stones, and empty areas of at most a quarter of the board that touch one colour only.
fn enclosed(p: &Position) -> f64 {
    let mut seen = vec![false; p.size() as usize * p.size() as usize];
    let limit = seen.len() / 4;
    let mut total = p.stone_count();
    for start in p.points() {
        if p.at(start).is_some() || std::mem::replace(&mut seen[p.index(start)], true) {
            continue;
        }
        let (mut area, mut next, mut touched) = (vec![start], 0, [false; 2]);
        while let Some(&q) = area.get(next) {
            next += 1;
            for n in q.neighbours(p.size()) {
                match p.at(n) {
                    Some(c) => touched[c as usize] = true,
                    None if !std::mem::replace(&mut seen[p.index(n)], true) => area.push(n),
                    None => {}
                }
            }
        }
        if touched[0] != touched[1] && area.len() <= limit {
            total += area.len();
        }
    }
    total as f64
}

/// The phase of one position and the sentence that explains it.
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseReading {
    pub phase: Phase,
    /// The move after which this phase began.
    pub since: u32,
    pub text: String,
}

/// Follows one line of a game. Feed it every position in order, from the start.
#[derive(Debug, Clone)]
pub struct PhaseTracker {
    phase: Phase,
    since: u32,
    streak: u32,
}

impl Default for PhaseTracker {
    fn default() -> Self {
        Self { phase: Phase::Opening, since: 0, streak: 0 }
    }
}

impl PhaseTracker {
    pub fn next(&mut self, p: &Position, analysis: Option<&Analysis>) -> PhaseReading {
        let signals = Signals::read(p, analysis);
        let phase = if p.passes() >= 2 { Phase::Finished } else { self.advance(&signals, p.move_number()) };
        let since = if phase == Phase::Finished { p.move_number() } else { self.since };
        PhaseReading { phase, since, text: reason(phase, since, &signals, p, analysis) }
    }

    /// The label for these numbers, given everything seen before them.
    pub fn advance(&mut self, s: &Signals, move_number: u32) -> Phase {
        let wanted = match self.phase {
            Phase::Opening if s.endgame() => Phase::Endgame,
            Phase::Opening if s.opening_over() => Phase::Middle,
            Phase::Middle if s.endgame() => Phase::Endgame,
            Phase::Endgame if s.fighting_again() => Phase::Middle,
            same => same,
        };
        if wanted == self.phase {
            self.streak = 0;
            return self.phase;
        }
        self.streak += 1;
        if self.streak >= AGREE {
            (self.phase, self.since, self.streak) = (wanted, move_number, 0);
        }
        self.phase
    }
}

/// Follows a whole line at once: one reading for each position.
pub fn along<'a>(line: impl IntoIterator<Item = (&'a Position, Option<&'a Analysis>)>) -> Vec<PhaseReading> {
    let mut tracker = PhaseTracker::default();
    line.into_iter().map(|(p, a)| tracker.next(p, a)).collect()
}

/// One position on its own, with no game before it, as when a set-up position is opened.
pub fn alone(p: &Position, analysis: Option<&Analysis>) -> PhaseReading {
    let mut tracker = PhaseTracker::default();
    for _ in 1..AGREE * 2 {
        tracker.next(p, analysis);
    }
    tracker.since = 0;
    tracker.next(p, analysis)
}

fn reason(phase: Phase, since: u32, s: &Signals, p: &Position, analysis: Option<&Analysis>) -> String {
    let swing = s.swing.filter(|&v| v >= 1.5).map_or(String::new(), |v| format!(" The wrong move can cost about {}.", points(v)));
    match phase {
        Phase::Finished => "Both players passed, so the game is over.".into(),
        Phase::Opening => "Most of the board is still open.".into(),
        Phase::Middle => {
            let owned = analysis.map_or(&[][..], |a| &a.ownership);
            let weak = group_facts(p, owned).iter().filter(|g| g.stones.len() > 1 && matches!(g.status.as_str(), "atari" | "weak")).count();
            let fights = match weak {
                0 if s.undecided.is_some_and(|u| u < REOPENED) => "Some areas are still open.".into(),
                0 => "Large areas are still open.".into(),
                1 => "One group is not safe yet.".into(),
                n => format!("{} are not safe yet.", capital(&count(n, "group"))),
            };
            format!("{fights}{swing}")
        }
        Phase::Endgame => {
            let start = if since > 0 { format!("Endgame since move {since}.") } else { "This is the endgame.".into() };
            let state = if s.undecided.is_some() { "Most areas are decided, and the borders are left." } else { "Most of the board is filled." };
            format!("{start} {state}{swing}")
        }
    }
}
