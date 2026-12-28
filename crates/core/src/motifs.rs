//! What a move does that the board alone proves. Few and true: when a fact would need an opinion,
//! it is not here. The sentences name the colours, so they read the same for either player.
use crate::board::{Chain, PlayError, Point, Position};
use crate::groups::{can_stay, groups, shared_liberties};
use crate::ladder::{self, Ladder};
use crate::types::{Color, Motif};
use crate::words::{capital, count, in_region, mark, marks, name, region};

/// Facts about playing `at`, the most telling first. An error when the move is not legal here.
pub fn motifs(before: &Position, color: Color, at: Point) -> Result<Vec<Motif>, PlayError> {
    let mut after = before.clone();
    after.play_record(color, Some(at)).and_then(|_| if after.at(at).is_some() { Ok(()) } else { Err(PlayError::Suicide) })?;
    let mut scene = Scene { before, after: &after, color, at, size: before.size(), found: vec![] };
    scene.captures();
    scene.own_atari();
    scene.gives_atari();
    scene.links();
    scene.leaves_a_cut();
    scene.extends();
    scene.shape();
    scene.corner();
    scene.contact();
    Ok(scene.found)
}

struct Scene<'a> {
    before: &'a Position,
    after: &'a Position,
    color: Color,
    at: Point,
    size: u8,
    found: Vec<Motif>,
}

impl Scene<'_> {
    fn add(&mut self, kind: &str, text: String, points: &[Point]) {
        self.found.push(Motif { kind: kind.into(), text: capital(&text), points: points.iter().map(|p| p.gtp(self.size)).collect() });
    }

    fn has(&self, kind: &str) -> bool {
        self.found.iter().any(|m| m.kind == kind)
    }

    /// "White's stone at [[C3]]", "White's four stones at [[C3]]".
    fn stones(&self, c: &Chain) -> String {
        let what = if c.stones.len() == 1 { "stone".into() } else { count(c.stones.len(), "stone") };
        format!("{}'s {what} at {}", name(c.color), mark(self.nearest(&c.stones), self.size))
    }

    /// One stone stands for its chain: the one closest to the move, so that a reader finds it.
    fn nearest(&self, stones: &[Point]) -> Point {
        let far = |p: &Point| (p.x.abs_diff(self.at.x) as u32).pow(2) + (p.y.abs_diff(self.at.y) as u32).pow(2);
        *stones.iter().min_by_key(|p| far(p)).expect("a chain has a stone")
    }

    fn captures(&mut self) {
        let taken: Vec<Chain> =
            self.before.chains_beside(self.at, self.color.other()).into_iter().filter(|c| self.after.at(c.stones[0]).is_none()).collect();
        if taken.is_empty() {
            return;
        }
        let what: Vec<String> = taken.iter().map(|c| self.stones(c)).collect();
        let points: Vec<Point> = taken.iter().flat_map(|c| c.stones.clone()).collect();
        self.add("capture", format!("captures {}.", crate::words::list(&what)), &points);
        if let Some(ko) = self.after.ko() {
            let other = name(self.color.other());
            self.add("ko", format!("takes a ko: {other} may not play {} at once.", mark(ko, self.size)), &[ko]);
        }
    }

    /// The mover's own stones in atari, before and after.
    fn own_atari(&mut self) {
        let own = self.after.chain(self.at).expect("the move is on the board");
        let other = name(self.color.other());
        if own.liberties.len() == 1 {
            // A throw-in or a ko is meant to be in atari, but it is so all the same.
            let what = if own.stones.len() == 1 { "this stone".into() } else { count(own.stones.len(), "stone") };
            self.add("selfAtari", format!("leaves {what} in atari: {other} can take at {}.", mark(own.liberties[0], self.size)), &own.liberties);
        }
        let color = self.color;
        for c in self.before.chains().into_iter().filter(|c| c.color == color && c.liberties.len() == 1) {
            let now = self.after.chain(c.stones[0]).expect("own stones stay on the board");
            let stones = self.stones(&c);
            if now.liberties.len() == 1 {
                // Stones that could not be saved anyway were not left behind by this move.
                let savable = ladder::defend(self.before, c.stones[0], ladder::NODES) == Ladder::Escapes;
                if savable && !now.stones.contains(&self.at) && self.after.is_legal(self.color.other(), now.liberties[0]) {
                    self.add("leftInAtari", format!("leaves {stones} in atari."), &c.stones);
                }
                continue;
            }
            match ladder::attack(self.after, c.stones[0], ladder::NODES) {
                Ladder::Escapes => self.add("saveFromAtari", format!("saves {stones} from atari."), &c.stones),
                Ladder::Captured(_) => {
                    self.add("ladderAgainst", format!("runs with {stones}, but {other} can still catch it in a ladder."), &c.stones)
                }
                Ladder::Unknown => {}
            }
        }
    }

    fn gives_atari(&mut self) {
        let hit: Vec<Chain> = self
            .after
            .chains_beside(self.at, self.color.other())
            .into_iter()
            .filter(|c| c.liberties.len() == 1 && self.before.chain(c.stones[0]).is_some_and(|b| b.liberties.len() > 1))
            .collect();
        match &hit[..] {
            [] => {}
            [c] => {
                self.add("atari", format!("puts {} in atari.", self.stones(c)), &c.stones);
                self.follow_ladder(c);
            }
            many => {
                let what: Vec<String> = many.iter().map(|c| self.stones(c)).collect();
                let points: Vec<Point> = many.iter().flat_map(|c| c.stones.clone()).collect();
                self.add("doubleAtari", format!("puts {} in atari at the same time.", crate::words::list(&what)), &points);
            }
        }
    }

    /// Says how the atari ends, but only when the stones would really be chased.
    fn follow_ladder(&mut self, c: &Chain) {
        let other = name(c.color);
        let run = c.liberties[0];
        let mut next = self.after.for_reading();
        next.set_to_play(c.color);
        let chased = next.play(c.color, Some(run)).is_ok() && next.chain(run).is_some_and(|n| n.liberties.len() == 2);
        match ladder::defend(self.after, c.stones[0], ladder::NODES) {
            Ladder::Captured(_) => self.add("ladderWorks", format!("{other} cannot get out by running: the ladder works."), &c.stones),
            Ladder::Escapes if chased => self.add("ladderBroken", format!("{other} can get out: the ladder does not work."), &c.stones),
            _ => {}
        }
    }

    /// Joining own chains, and keeping the opponent's apart.
    fn links(&mut self) {
        let own = self.before.chains_beside(self.at, self.color);
        if own.len() > 1 {
            let ends: Vec<Point> = own.iter().map(|c| self.nearest(&c.stones)).collect();
            // Only a link the opponent could have broken is worth calling a connection.
            let needed = can_stay(self.before, self.color.other(), self.at) && !same_group(self.before, &ends);
            if needed {
                self.add("connect", format!("connects {}'s stones at {}.", name(self.color), marks(&ends, self.size)), &ends);
            }
        }
        let apart: Vec<Point> = separated(self.before, self.after, self.color.other(), self.at);
        if apart.len() > 1 {
            self.add("cut", format!("cuts between {}'s stones at {}.", name(self.color.other()), marks(&apart, self.size)), &apart);
        }
    }

    /// An empty point beside the played chain where the opponent can now cut.
    fn leaves_a_cut(&mut self) {
        let own = self.after.chain(self.at).expect("the move is on the board");
        let other = self.color.other();
        for &l in &own.liberties {
            let mut next = self.after.for_reading();
            if next.play(other, Some(l)).is_err() {
                continue;
            }
            let apart = separated(self.after, &next, self.color, l);
            if apart.len() > 1 && apart.iter().any(|a| own.stones.contains(a)) {
                let text = format!("leaves a cutting point: {} can play {} between {}.", name(other), mark(l, self.size), marks(&apart, self.size));
                let points = [vec![l], apart].concat();
                self.add("cuttingPoint", text, &points);
                return;
            }
        }
    }

    fn extends(&mut self) {
        let [c] = &self.before.chains_beside(self.at, self.color)[..] else { return };
        let now = self.after.chain(self.at).expect("the move is on the board").liberties.len();
        let touched = c.stones.iter().flat_map(|s| s.neighbours(self.size)).any(|n| self.before.at(n) == Some(self.color.other()));
        // With four or more free points a chain is in no hurry, and one more says nothing.
        if touched && matches!(c.liberties.len(), 2 | 3) && now > c.liberties.len() {
            let text = format!("extends from {}, from {} free points to {now}.", mark(self.nearest(&c.stones), self.size), c.liberties.len());
            self.add("extend", text, &[self.nearest(&c.stones)]);
        }
    }

    fn shape(&mut self) {
        let quiet = !["capture", "saveFromAtari", "atari", "doubleAtari", "connect"].iter().any(|k| self.has(k));
        let beside = self.before.chains_beside(self.at, self.color);
        let walled = self.at.neighbours(self.size).all(|n| self.before.at(n) == Some(self.color));
        if quiet && walled && beside.len() == 1 && beside[0].liberties.len() > 1 {
            self.add("ownEye", format!("fills a point that {}'s own stones already surround.", name(self.color)), &[self.at]);
        }
        if self.at.line(self.size) == 1 && self.size > 5 {
            self.add("firstLine", "is on the first line, the edge of the board.".into(), &[self.at]);
        }
    }

    /// Opening moves in a corner that holds at most one other stone.
    fn corner(&mut self) {
        let size = self.size;
        let reach = (size / 2).saturating_sub(2).min(7);
        let from_edge = |v: u8| v.min(size - 1 - v) + 1;
        let (a, b) = (from_edge(self.at.x), from_edge(self.at.y));
        if size < 9 || a > reach || b > reach || a.min(b) < 2 {
            return;
        }
        let near = |p: &Point| p.x.abs_diff(self.at.x) < size / 2 && p.y.abs_diff(self.at.y) < size / 2 && from_edge(p.x) <= reach && from_edge(p.y) <= reach;
        let same = |p: &Point| (p.x < size / 2) == (self.at.x < size / 2) && (p.y < size / 2) == (self.at.y < size / 2);
        let stones: Vec<Point> = self.before.points().filter(|p| near(p) && same(p) && self.before.at(*p).is_some()).collect();
        let corner = region(self.at, size);
        match stones[..] {
            [] if a.max(b) <= 5 && a.min(b) >= 3 && corner.contains(' ') && !corner.ends_with("side") => {
                self.add("cornerOpen", format!("takes the empty {corner} corner."), &[self.at])
            }
            [stone] if size > 9 => {
                let (dx, dy) = (stone.x.abs_diff(self.at.x), stone.y.abs_diff(self.at.y));
                let (far, close) = (dx.max(dy), dx.min(dy));
                let keima = (2..=3).contains(&far) && close <= 1;
                let corner_stone = (3..=5).contains(&from_edge(stone.x)) && (3..=5).contains(&from_edge(stone.y));
                if !keima || !corner_stone || a.min(b) > 4 {
                    return;
                }
                if self.before.at(stone) == Some(self.color) {
                    self.add("cornerEnclosure", format!("closes the corner {} together with {}.", in_region(corner), mark(stone, size)), &[stone]);
                } else if a.max(b) > 4 {
                    let owner = name(self.color.other());
                    self.add("cornerApproach", format!("approaches {owner}'s corner stone at {}.", mark(stone, size)), &[stone]);
                }
            }
            _ => {}
        }
    }

    fn contact(&mut self) {
        let touching: Vec<Point> = self.at.neighbours(self.size).filter(|&n| self.before.at(n) == Some(self.color.other())).collect();
        let own_near = self.at.neighbours(self.size).chain(self.at.diagonals(self.size)).any(|n| self.before.at(n) == Some(self.color));
        if !touching.is_empty() && !own_near && !self.has("capture") {
            self.add("contact", format!("touches {}'s stone at {}.", name(self.color.other()), mark(touching[0], self.size)), &touching[..1]);
        }
        let around = self.at.neighbours(self.size).chain(self.at.diagonals(self.size)).all(|n| self.before.at(n).is_none());
        if around && self.before.stone_count() > 0 {
            self.add("noContact", "touches no other stone.".into(), &[self.at]);
        }
    }
}

fn same_group(p: &Position, stones: &[Point]) -> bool {
    groups(p).iter().any(|g| stones.iter().all(|s| g.stones.contains(s)))
}

/// The stones, one for each chain, that `color` could have joined at `at` and that no single move joins
/// now that the other side has played there. Empty when nothing was cut, or the cutting stone is itself
/// about to be taken.
fn separated(before: &Position, after: &Position, color: Color, at: Point) -> Vec<Point> {
    let cutter = after.chain(at);
    if cutter.is_none_or(|c| c.liberties.len() < 2 || matches!(ladder::attack(after, at, ladder::NODES), Ladder::Captured(_))) {
        return vec![];
    }
    let beside = before.chains_beside(at, color);
    // Stones in atari beside the cut could be taken, and that joins what was cut.
    let safe = after.chains().iter().filter(|c| c.color == color.other() && c.liberties.len() == 1).all(|c| {
        !beside.iter().any(|b| b.stones.iter().any(|s| s.neighbours(before.size()).any(|n| c.stones.contains(&n))))
    });
    if !safe {
        return vec![];
    }
    let now = groups(after);
    let group_of = |c: &Chain| now.iter().position(|g| g.stones.contains(&c.stones[0]));
    let mut apart: Vec<&Chain> = vec![];
    for c in &beside {
        let still = |d: &&Chain| {
            let (Some(a), Some(b)) = (after.chain(c.stones[0]), after.chain(d.stones[0])) else { return false };
            shared_liberties(&a, &b).is_empty() && group_of(c) != group_of(d)
        };
        if group_of(c).is_some() && apart.iter().all(still) {
            apart.push(c);
        }
    }
    if apart.len() < 2 {
        return vec![];
    }
    let near = |c: &Chain| at.neighbours(before.size()).find(|n| c.stones.contains(n)).expect("the chain is beside the point");
    apart.into_iter().map(near).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Rules;

    fn kinds(board: &str, color: Color, at: &str) -> Vec<String> {
        all(board, color, at).into_iter().map(|m| m.kind).collect()
    }

    fn all(board: &str, color: Color, at: &str) -> Vec<Motif> {
        let p = Position::from_board(board, Rules::Japanese, 6.5, color).unwrap();
        motifs(&p, color, Point::from_gtp(at, p.size()).unwrap()).unwrap()
    }

    const CUT: &str = "
        .........
        ...X.....
        ...XO....
        ....X....
        ..O.X....
        .........
        .........
        .........
        .........";

    #[test]
    fn a_shared_free_point_is_a_cut_for_one_side_and_a_connection_for_the_other() {
        // D6 is the only point that joins the two black chains.
        let black = all(CUT, Color::Black, "D6");
        assert_eq!(black[0].kind, "connect");
        assert_eq!(black[0].text, "Connects Black's stones at [[E6]] and [[D7]].");
        assert!(kinds(CUT, Color::White, "D6").contains(&"cut".into()));
        // Without a friend nearby the cutting stone falls in a ladder, so there is no cut to report.
        assert!(!kinds(&CUT.replace("..O.X", "....X"), Color::White, "D6").contains(&"cut".into()));
        // A move that lengthens one of them without joining leaves the cut open.
        let left = all(CUT, Color::Black, "E4");
        let cut = left.iter().find(|m| m.kind == "cuttingPoint").unwrap();
        assert_eq!(cut.points[0], "D6");
    }

    #[test]
    fn two_shared_free_points_are_no_cut() {
        let diagonal = "
            .........
            ...X.....
            ...X.....
            ....X....
            ....X....
            .........
            .........
            .........
            .........";
        assert!(!kinds(diagonal, Color::White, "D6").contains(&"cut".into()));
        assert!(!kinds(diagonal, Color::Black, "E4").contains(&"cuttingPoint".into()));
    }

    #[test]
    fn atari_moves_say_whose_stones_and_how_it_ends() {
        let edge = "
            .........
            .........
            .........
            .........
            .........
            .........
            ..X......
            .XO......
            .........";
        // White C2 has two free points, C1 and D2. Taking D2 leaves only the edge to run along.
        let found = all(edge, Color::Black, "D2");
        assert_eq!(found[0].text, "Puts White's stone at [[C2]] in atari.");
        assert_eq!(found[1].kind, "ladderWorks");
        let double = "
            .........
            .........
            ...X.....
            ..XO.....
            ...XOX...
            ....X....
            .........
            .........
            .........";
        // E6 is the last but one free point of both white stones.
        assert_eq!(kinds(double, Color::Black, "E6")[0], "capture");
    }

    #[test]
    fn stones_in_atari_are_saved_or_left() {
        let atari = "
            .........
            .........
            ....O....
            ...OX....
            ....O....
            .........
            .........
            .........
            .........";
        assert!(kinds(atari, Color::Black, "F6").contains(&"saveFromAtari".into()));
        let left = all(atari, Color::Black, "C3");
        assert_eq!(left.iter().find(|m| m.kind == "leftInAtari").unwrap().text, "Leaves Black's stone at [[E6]] in atari.");
    }
}
