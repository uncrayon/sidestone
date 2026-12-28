//! Chains that belong together, and which of them are in danger.
use crate::board::{Chain, Point, Position};
use crate::ladder::{self, Ladder};
use crate::types::{Color, GroupFact};
use crate::words::{count, name};

/// Average ownership, from the owner's side, under which stones are weak and under which they are dead.
const WEAK: f64 = 0.25;
const DEAD: f64 = -0.75;
/// Fewer free points than this is weak when there is no engine to ask.
const FEW_LIBERTIES: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub color: Color,
    pub stones: Vec<Point>,
    pub liberties: Vec<Point>,
}

/// Merges the chains the opponent cannot separate with one move: they share two free points, or one
/// where an opponent's stone could be taken at once.
pub fn groups(p: &Position) -> Vec<Group> {
    let chains = p.chains();
    let mut root: Vec<usize> = (0..chains.len()).collect();
    fn find(root: &[usize], mut i: usize) -> usize {
        while root[i] != i {
            i = root[i];
        }
        i
    }
    for i in 0..chains.len() {
        for j in 0..i {
            let (a, b) = (find(&root, i), find(&root, j));
            if a != b && chains[i].color == chains[j].color && linked(p, &chains[i], &chains[j]) {
                root[a.max(b)] = a.min(b);
            }
        }
    }
    let mut groups: Vec<(usize, Group)> = vec![];
    for (i, c) in chains.into_iter().enumerate() {
        let r = find(&root, i);
        match groups.iter_mut().find(|(k, _)| *k == r) {
            Some((_, g)) => {
                g.stones.extend(c.stones);
                g.liberties.extend(c.liberties);
            }
            None => groups.push((r, Group { color: c.color, stones: c.stones, liberties: c.liberties })),
        }
    }
    groups
        .into_iter()
        .map(|(_, mut g)| {
            g.stones.sort();
            g.liberties.sort();
            g.liberties.dedup();
            g
        })
        .collect()
}

pub fn shared_liberties(a: &Chain, b: &Chain) -> Vec<Point> {
    a.liberties.iter().filter(|l| b.liberties.contains(l)).copied().collect()
}

fn linked(p: &Position, a: &Chain, b: &Chain) -> bool {
    if a.liberties.len() < 2 || b.liberties.len() < 2 {
        return false;
    }
    match shared_liberties(a, b)[..] {
        [] => false,
        [one] => !can_stay(p, a.color.other(), one),
        _ => true,
    }
}

/// Whether a stone can be played here and is not in atari at once.
pub fn can_stay(p: &Position, color: Color, at: Point) -> bool {
    let mut next = p.for_reading();
    next.play(color, Some(at)).is_ok_and(|taken| !taken.is_empty() || next.chain(at).is_some_and(|c| c.liberties.len() > 1))
}

/// Average ownership of some points from one colour's side. None without an ownership map.
pub fn hold(p: &Position, stones: &[Point], color: Color, ownership: &[f32]) -> Option<f64> {
    if stones.is_empty() || ownership.len() != p.size() as usize * p.size() as usize {
        return None;
    }
    let sum: f64 = stones.iter().map(|&s| ownership[p.index(s)] as f64).sum();
    Some(sum / stones.len() as f64 * color.sign())
}

/// Every group with its state, the ones in danger first. `ownership` may be empty.
pub fn group_facts(p: &Position, ownership: &[f32]) -> Vec<GroupFact> {
    let mut facts: Vec<(u8, GroupFact)> = groups(p).into_iter().map(|g| describe(p, g, ownership)).collect();
    facts.sort_by_key(|(rank, f)| (*rank, std::cmp::Reverse(f.stones.len())));
    facts.into_iter().map(|(_, f)| f).collect()
}

fn describe(p: &Position, g: Group, ownership: &[f32]) -> (u8, GroupFact) {
    let owner = name(g.color);
    let held = hold(p, &g.stones, g.color, ownership);
    let stones = count(g.stones.len(), "stone");
    let free = count(g.liberties.len(), "free point");
    let (rank, status, text) = if held.is_some_and(|h| h < DEAD) {
        (3, "dead", format!("KataGo expects {owner} to lose {}.", if g.stones.len() == 1 { "this stone".into() } else { format!("these {stones}") }))
    } else if g.liberties.len() == 1 {
        let caught = matches!(ladder::defend(p, g.stones[0], ladder::NODES), Ladder::Captured(_));
        let end = if caught { " It cannot get away by running." } else { "" };
        (0, "atari", format!("In atari: one free point left.{end}"))
    } else if matches!(ladder::attack(p, g.stones[0], ladder::NODES), Ladder::Captured(_)) && g.is_one_chain(p) {
        (1, "weak", format!("Only {free}. {} can catch it in a ladder.", name(g.color.other())))
    } else if let Some(h) = held {
        if h >= WEAK {
            (2, "settled", "Safe for now.".into())
        } else if touched(p, &g) {
            (1, "weak", format!("Not safe yet, with {free}."))
        } else {
            // A stone alone in the opening holds nothing yet, but nobody threatens it either.
            (2, "settled", "No enemy stone is close.".into())
        }
    } else if g.liberties.len() < FEW_LIBERTIES && g.stones.len() > 1 {
        (1, "weak", format!("Only {free}."))
    } else {
        (2, "settled", format!("Has {free}."))
    };
    let names = |ps: &[Point]| ps.iter().map(|q| q.gtp(p.size())).collect();
    (rank, GroupFact { color: g.color, stones: names(&g.stones), liberties: names(&g.liberties), status: status.into(), text })
}

/// Whether an enemy stone is close enough to put these under pressure.
fn touched(p: &Position, g: &Group) -> bool {
    p.points().any(|q| p.at(q) == Some(g.color.other()) && g.stones.iter().any(|s| s.distance(q) <= 2))
}

impl Group {
    fn is_one_chain(&self, p: &Position) -> bool {
        p.chain(self.stones[0]).is_some_and(|c| c.stones.len() == self.stones.len())
    }
}
