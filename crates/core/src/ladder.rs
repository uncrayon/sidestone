//! Reads ladders: can a chain be captured by giving atari with every move? The answer is exact.
//! When the reading would take too long or turns on a ko, it is `Unknown`, never a guess.
use crate::board::{Chain, Point, Position};

/// Enough for a ladder across a 19x19 board with a few side branches: a few milliseconds.
pub const NODES: u32 = 3000;
const DEPTH: u32 = 250;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ladder {
    /// Caught however the defender plays. The moves of one such line, first move first.
    Captured(Vec<Point>),
    /// Atari after atari does not catch it. A net or another slower move still might.
    Escapes,
    Unknown,
}

/// The attacker moves first against the chain at `target`.
pub fn attack(position: &Position, target: Point, nodes: u32) -> Ladder {
    let mut left = nodes;
    attacker(&position.for_reading(), target, &mut left, 0)
}

/// The owner of the chain at `target`, which is in atari, moves first.
pub fn defend(position: &Position, target: Point, nodes: u32) -> Ladder {
    let mut left = nodes;
    defender(&position.for_reading(), target, &mut left, 0)
}

/// Counts a node. False when the budget is spent.
fn spend(left: &mut u32, depth: u32) -> bool {
    if *left == 0 || depth > DEPTH {
        return false;
    }
    *left -= 1;
    true
}

fn attacker(p: &Position, target: Point, left: &mut u32, depth: u32) -> Ladder {
    let Some(chain) = p.chain(target) else { return Ladder::Captured(vec![]) };
    if chain.liberties.len() > 2 {
        return Ladder::Escapes;
    }
    if !spend(left, depth) {
        return Ladder::Unknown;
    }
    let by = chain.color.other();
    let mut unknown = false;
    // Trying the point with more room for the defender first finds most ladders at once.
    let mut tries = chain.liberties.clone();
    tries.sort_by_key(|&l| std::cmp::Reverse(room(p, l)));
    for l in tries {
        let mut next = p.clone();
        next.set_to_play(by);
        // `set_to_play` clears the ko point when the turn changes, so ask the position we came from.
        if p.ko() == Some(l) && p.to_play() == by {
            unknown = true;
            continue;
        }
        if next.play(by, Some(l)).is_err() {
            continue;
        }
        if chain.liberties.len() == 1 {
            return Ladder::Captured(vec![l]);
        }
        match defender(&next, target, left, depth + 1) {
            Ladder::Captured(line) => return Ladder::Captured([vec![l], line].concat()),
            Ladder::Unknown => unknown = true,
            Ladder::Escapes => {}
        }
    }
    if unknown { Ladder::Unknown } else { Ladder::Escapes }
}

fn defender(p: &Position, target: Point, left: &mut u32, depth: u32) -> Ladder {
    let Some(chain) = p.chain(target) else { return Ladder::Captured(vec![]) };
    if chain.liberties.len() > 1 {
        return Ladder::Escapes;
    }
    if !spend(left, depth) {
        return Ladder::Unknown;
    }
    let mut line = vec![];
    let mut unknown = false;
    for m in ways_out(p, &chain) {
        if p.ko() == Some(m) && p.to_play() == chain.color {
            unknown = true;
            continue;
        }
        let mut next = p.clone();
        next.set_to_play(chain.color);
        if next.play(chain.color, Some(m)).is_err() {
            continue;
        }
        match attacker(&next, target, left, depth + 1) {
            Ladder::Escapes => return Ladder::Escapes,
            Ladder::Unknown => unknown = true,
            Ladder::Captured(rest) if rest.len() >= line.len() => line = [vec![m], rest].concat(),
            Ladder::Captured(_) => {}
        }
    }
    if unknown {
        return Ladder::Unknown;
    }
    if line.is_empty() {
        line = chain.liberties;
    }
    Ladder::Captured(line)
}

/// The only moves that can end an atari: extend at the last liberty, or take a neighbouring chain
/// that is itself in atari.
fn ways_out(p: &Position, chain: &Chain) -> Vec<Point> {
    let mut moves = chain.liberties.clone();
    let mut seen: Vec<Point> = vec![];
    for n in chain.stones.iter().flat_map(|s| s.neighbours(p.size())) {
        if p.at(n) != Some(chain.color.other()) || seen.contains(&n) {
            continue;
        }
        let Some(c) = p.chain(n) else { continue };
        if let [last] = c.liberties[..]
            && !moves.contains(&last)
        {
            moves.push(last);
        }
        seen.extend(c.stones);
    }
    moves
}

fn room(p: &Position, at: Point) -> usize {
    at.neighbours(p.size()).filter(|&n| p.at(n).is_none()).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Color, Rules};

    fn position(size: u8, black: &str, white: &str) -> Position {
        let mut p = Position::new(size, Rules::Japanese, 6.5).unwrap();
        for (stones, color) in [(black, Color::Black), (white, Color::White)] {
            for s in stones.split_whitespace() {
                p.set_up(Point::from_gtp(s, size).unwrap(), Some(color)).unwrap();
            }
        }
        p
    }

    fn at(p: &Position, text: &str) -> Point {
        Point::from_gtp(text, p.size()).unwrap()
    }

    /// White D4 has two free points, D3 and E4.
    const BLACK: &str = "C4 D5 E5 C3";

    #[test]
    fn a_ladder_runs_to_the_edge_and_every_move_of_its_line_is_legal() {
        let p = position(19, BLACK, "D4");
        let Ladder::Captured(line) = attack(&p, at(&p, "D4"), NODES) else { panic!("the ladder works") };
        assert!(line.len() > 10, "it runs a long way: {line:?}");
        let (mut q, mut color) = (p.clone(), Color::Black);
        for &m in &line {
            q.set_to_play(color);
            q.play(color, Some(m)).unwrap();
            color = color.other();
        }
        assert_eq!(q.at(at(&p, "D4")), None, "the last move takes the stones off");
    }

    #[test]
    fn a_ladder_breaker_on_its_path_lets_the_stone_out() {
        // Every point White runs through in the open ladder breaks it when White already has a stone there.
        let p = position(19, BLACK, "D4");
        let Ladder::Captured(line) = attack(&p, at(&p, "D4"), NODES) else { panic!() };
        let breaker = line[7].gtp(19);
        let broken = position(19, BLACK, &format!("D4 {breaker}"));
        assert_eq!(attack(&broken, at(&broken, "D4"), NODES), Ladder::Escapes);
        let aside = position(19, BLACK, "D4 Q16");
        assert!(matches!(attack(&aside, at(&aside, "D4"), NODES), Ladder::Captured(_)));
    }

    #[test]
    fn a_chain_that_can_take_its_attacker_is_not_caught() {
        // White D4 is in atari at D3, but Black's D5 is in atari too.
        let p = position(9, "C4 E4 D5", "D4 C5 E5");
        assert_eq!(defend(&p, at(&p, "D4"), NODES), Ladder::Escapes);
        // Without that capture White has only the edge to run along.
        let q = position(9, "A2 C2 B3", "B2");
        assert!(matches!(defend(&q, at(&q, "B2"), NODES), Ladder::Captured(_)));
    }

    #[test]
    fn too_few_nodes_give_no_answer() {
        let p = position(19, BLACK, "D4");
        assert_eq!(attack(&p, at(&p, "D4"), 5), Ladder::Unknown);
    }

    /// The same question the slow way: the defender may play anywhere. None when it goes too deep or
    /// a ko decides.
    fn slow(p: &Position, target: Point, attacking: bool, depth: u32) -> Option<bool> {
        let Some(chain) = p.chain(target) else { return Some(true) };
        if chain.liberties.len() > if attacking { 2 } else { 1 } {
            return Some(false);
        }
        if depth == 0 || p.ko().is_some() {
            return None;
        }
        let color = if attacking { chain.color.other() } else { chain.color };
        let tries: Vec<Point> = if attacking { chain.liberties } else { p.points().collect() };
        let mut unsure = false;
        for m in tries {
            let mut next = p.clone();
            next.set_to_play(color);
            if next.play(color, Some(m)).is_err() {
                continue;
            }
            match slow(&next, target, !attacking, depth - 1) {
                Some(caught) if caught == attacking => return Some(attacking),
                Some(_) => {}
                None => unsure = true,
            }
        }
        if unsure { None } else { Some(!attacking) }
    }

    #[test]
    fn it_agrees_with_a_search_that_lets_the_defender_play_anywhere() {
        let mut seed = 7u64;
        let mut random = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let (mut caught, mut free) = (0, 0);
        for _ in 0..400 {
            let mut p = Position::new(6, Rules::Japanese, 0.5).unwrap();
            for _ in 0..22 {
                let (at, color) = (Point::new(random(6) as u8, random(6) as u8), if random(2) == 0 { Color::Black } else { Color::White });
                let _ = p.play(color, Some(at));
            }
            p.set_to_play(Color::Black);
            for chain in p.chains().into_iter().filter(|c| c.color == Color::White && c.liberties.len() == 2) {
                let target = chain.stones[0];
                let Some(truth) = slow(&p, target, true, 7) else { continue };
                match attack(&p, target, NODES) {
                    Ladder::Captured(_) => assert!(truth, "{} {target:?}", p.board_string()),
                    Ladder::Escapes => assert!(!truth, "{} {target:?}", p.board_string()),
                    Ladder::Unknown => continue,
                }
                if truth { caught += 1 } else { free += 1 }
            }
        }
        assert!(caught > 30 && free > 30, "both answers must come up: {caught} and {free}");
    }
}
