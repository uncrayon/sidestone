//! What is said about the stones on the board: whose they are, their free points, what was taken.
use super::Known;
use super::text::{BE, FILLERS, GENERAL, Named, Sentence};
use crate::board::Point;
use crate::groups::{Group, groups};
use crate::ladder::{self, Ladder};
use crate::types::Color;

const OPEN: [&str; 4] = ["empty", "vacant", "unoccupied", "playable"];
const TAKEN: [&str; 10] = ["captured", "gone", "removed", "lost", "dead", "doomed", "taken", "die", "dying", "killed"];
const DESCRIBED: [&str; 24] = [
    "has", "have", "single", "lone", "weak", "strong", "last", "corner", "cutting", "key", "big", "small", "solid", "a", "an", "the", "already", "still", "two", "other", "nearby",
    "surrounded", "thin", "lonely",
];
const STONES: [&str; 5] = ["stone", "stones", "group", "chain", "groups"];
/// Between a verb and the points it is about: "takes your four stones at".
const TO_POINTS: [&str; 17] =
    ["the", "a", "all", "both", "off", "out", "at", "on", "point", "stone", "stones", "group", "chain", "black", "white", "lone", "single"];
/// What stands before a verb that tells somebody to play.
const ASKED: [&str; 11] = ["can", "could", "should", "must", "may", "might", "to", "now", "you", "white", "black"];
const SOON: [&str; 5] = ["now", "once", "immediately", "one", "next"];

pub fn stones_are_right(t: &Sentence, known: &Known, chains: &Chains) -> bool {
    let c = Claims { t, known, chains };
    (0..t.words.len()).all(|i| {
        c.empty_point(i) && c.subject(i) && c.fate(i) && c.atari(i) && c.free_points(i) && c.captures(i) && c.plays(i) && c.owner(i) && c.cuts(i) && c.joins(i) && c.ladder(i)
    })
}

/// The groups of the position, worked out when a sentence first needs them.
pub struct Chains(std::cell::OnceCell<Vec<Group>>);

impl Chains {
    pub fn new() -> Self {
        Self(std::cell::OnceCell::new())
    }
}

struct Claims<'a> {
    t: &'a Sentence<'a>,
    known: &'a Known<'a>,
    chains: &'a Chains,
}

impl Claims<'_> {
    fn stone(&self, p: &Named) -> Option<Color> {
        self.known.position.at(p.at?)
    }

    fn liberties(&self, p: &Named) -> Option<usize> {
        self.known.position.chain(p.at?).map(|c| c.liberties.len())
    }

    fn group(&self, p: &Named) -> Option<&Group> {
        let at = p.at?;
        self.chains.0.get_or_init(|| groups(self.known.position)).iter().find(|g| g.stones.contains(&at))
    }

    /// The stones of its chain, and of its group.
    fn sizes(&self, p: &Named) -> [usize; 2] {
        let chain = p.at.and_then(|at| self.known.position.chain(at)).map_or(0, |c| c.stones.len());
        [chain, self.group(p).map_or(0, |g| g.stones.len())]
    }

    fn together(&self, a: &Named, b: &Named) -> bool {
        self.group(a).is_some_and(|g| b.at.is_some_and(|b| g.stones.contains(&b)))
    }

    fn taken(&self, p: &Named, from: Option<Color>) -> bool {
        self.stone(p).is_none() && self.known.proof.taken.iter().any(|(at, c)| *at == p.text && from.is_none_or(|f| f == *c))
    }

    fn supposed(&self, i: usize) -> bool {
        self.t.supposed(i, self.known.position) || self.t.follows(i)
    }

    /// Whether the opponent can catch these stones by atari after atari, or with one move.
    fn catchable(&self, p: &Named, at_once: bool) -> bool {
        let (Some(at), Some(n)) = (p.at, self.liberties(p)) else { return false };
        n == 1 || !at_once && n == 2 && matches!(ladder::attack(self.known.position, at, ladder::NODES), Ladder::Captured(_))
    }

    /// The points named closest to word `i` in its part: before it, or else after "at" or "for". A
    /// part that starts with "it" is about what came before.
    fn meant(&self, i: usize) -> Vec<&Named> {
        let mut part = self.t.part(i);
        if part.start > 0 && self.t.is(self.t.skip(part.start, &["and", "so", "because"]), &["it", "they", "which", "with"]) {
            part.start = 0;
        }
        if let Some(end) = (part.start..i).rev().find(|&j| self.t.named(j).is_some()) {
            let mut from = end;
            while from > part.start && (self.t.named(from - 1).is_some() || self.t.is(from - 1, &["and", "or"]) && from > 1 && self.t.named(from - 2).is_some()) {
                from -= 1;
            }
            return self.t.list(from).0;
        }
        let after = (i + 1..part.end).find(|&j| self.t.is(j, &["at", "for", "around"])).map(|j| self.t.skip(j + 1, &TO_POINTS));
        after.map_or(vec![], |j| self.t.list(j).0)
    }

    /// "the empty point R15", "no stone at R15"
    fn empty_point(&self, i: usize) -> bool {
        let t = self.t;
        if t.is(i, &["nothing"]) || t.is(i, &["no"]) && t.is(i + 1, &["stone", "stones"]) {
            let on = t.skip(i + 1, &["stone", "stones", "is", "stands"]);
            return !t.is(on, &["at", "on"]) || t.past(i) || self.supposed(i) || t.list(on + 1).0.iter().all(|p| self.stone(p).is_none());
        }
        if !t.is(i, &OPEN[..3]) || self.supposed(i) || t.past(i) || t.denied(i) {
            return true;
        }
        let j = t.skip(i + 1, &["point", "points", "intersection", "spot", "spots", "space", "at", "on"]);
        t.list(j).0.iter().all(|p| self.stone(p).is_none())
    }

    /// "R14 is ...", "Q15 and R14 are ...": what the points themselves are said to be.
    fn subject(&self, i: usize) -> bool {
        let t = self.t;
        if t.named(i).is_none() || i > 0 && (t.named(i - 1).is_some() || t.is(i - 1, &["and", "or"]) && i > 1 && t.named(i - 2).is_some()) {
            return true;
        }
        let (mut list, mut after) = t.list(i);
        // "R16 (White)"
        if t.gap(after - 1).trim() == "(" && let Some(side) = t.side(after) {
            if list.iter().any(|p| self.stone(p) != Some(side.color)) { return false }
            after += 1;
        }
        after = t.skip(after, &["still", "also", "now", "already", "stone", "stones"]);
        if !t.is(after, &["is", "are", "remains", "remain", "stays", "stay", "looks", "look", "was", "were", "has", "have", "will", "can"]) {
            return true;
        }
        // "Q15 and R12 has ..." speaks of the last.
        if t.is(after, &["is", "has", "remains", "looks", "was"]) && list.len() > 1 {
            list.drain(..list.len() - 1);
        }
        let not = &["not", "no", "longer", "never", "yet"];
        let j = t.skip(after + 1, &[&FILLERS[..], &not[..], &["been", "be", "is", "completely", "fully", "both", "about", "to", "going"][..]].concat());
        let denied = t.denied(j);
        let all = |test: &dyn Fn(&Named) -> bool| if denied { !list.iter().all(|p| test(p)) } else { list.iter().all(|p| test(p)) };
        let past = t.is(after, &["was", "were"]);
        // "S14 has three stones"
        if t.is(after, &["has", "have"]) && let Some((n, last)) = t.number(after + 1) && t.is(last + 1, &["stone", "stones"]) && t.ends(last + 1) {
            return list.iter().all(|p| self.sizes(p).contains(&(n as usize)));
        }
        if t.is(j, &["saved"]) && denied {
            return self.supposed(j) || list.iter().all(|p| self.known.proof.dead.contains(&p.text));
        }
        // Taken stones stay taken, however it is said.
        if t.is(j, &TAKEN) && !self.supposed(j) && !(t.is(j, &["lost"]) && !t.ends(j)) {
            let occupied = t.is(j, &["taken"]) && !past;
            let gone = |p: &Named| self.taken(p, None) || self.known.proof.dead.contains(&p.text) || occupied && self.stone(p).is_some();
            return if t.is(after, &["can", "will"]) || (after..j).any(|j| t.is(j, &["to"])) { denied || list.iter().all(|p| gone(p) || self.catchable(p, false)) } else { all(&gone) };
        }
        if past || t.is(after, &["will", "can"]) || self.supposed(i) {
            return true;
        }
        let open = t.is(j, &OPEN) || t.is(j, &["free", "open", "available"]) && (t.ends(j) || t.is(j + 1, &["for", "point", "now"]));
        if open {
            return all(&|p| self.stone(p).is_none());
        }
        if t.is(j, &["occupied"]) {
            return all(&|p| self.stone(p).is_some());
        }
        if t.is(j, &["safe", "alive", "settled"]) && !denied {
            return list.iter().all(|p| self.liberties(p) != Some(1) && !self.known.proof.dead.contains(&p.text));
        }
        let whose = t.skip(j, &["your"]);
        if let Some(side) = t.side(whose) && (t.is(whose + 1, &STONES) || t.ends(whose) || side.possessive && t.is(whose + 1, &["point", "now"])) {
            return all(&|p| self.stone(p) == Some(side.color));
        }
        // Points that are no one group are not connected, and an empty point is part of none.
        let one = t.is(j, &["one", "part"]) && t.is(j + 1, &["group", "chain"]);
        if t.is(j, &["connected", "joined", "linked"]) || one {
            let to = if t.is(j + 1, &["to", "with"]) { t.list(t.skip(j + 2, &["the", "your", "stone", "stones", "at"])).0 } else { vec![] };
            let every: Vec<&Named> = list.iter().copied().chain(to).collect();
            let whole = every.len() < 2 || every[1..].iter().all(|p| self.together(every[0], p));
            return whole != denied || every.len() < 2;
        }
        true
    }

    /// "This group will die": with no point named, some stones have to be lost.
    fn fate(&self, i: usize) -> bool {
        let t = self.t;
        let from = t.part(i).start;
        let group = |j: usize| t.is(j, &STONES) && (from..j).any(|j| t.is(j, &["this", "that", "these", "those", "your"]) || t.side(j).is_some());
        if !t.is(i, &["dead", "die", "dies", "dying", "doomed"]) || !t.points.is_empty() || !(from..i).any(group) {
            return true;
        }
        t.denied(i) || self.supposed(i) || t.near(i, &["can", "not"]) || t.s.contains(GENERAL) || !self.known.proof.dead.is_empty()
    }

    /// "S14 is in atari", "White has you in atari at S14"
    fn atari(&self, i: usize) -> bool {
        let t = self.t;
        if !t.is(i, &["atari"]) || i == 0 || !t.is(i - 1, &["in"]) || self.supposed(i) || t.past(i) || t.near(i, &["can", "will"]) {
            return true;
        }
        let list = self.meant(i);
        let denied = t.denied(i);
        // "White is in atari at C3"
        if let Some((j, side)) = t.before(i) && !side.possessive && (j + 1..i - 1).all(|j| t.is(j, &BE) || t.is(j, &FILLERS)) && list.iter().any(|p| self.stone(p) != Some(side.color)) {
            return false;
        }
        if list.is_empty() {
            // "Your stones are in atari": some have to be.
            let side = t.before(i).filter(|_| !denied && !t.near(i, &["this"]) && !t.s.contains(GENERAL)).map(|(_, s)| s.color);
            return side.is_none() || self.known.position.chains().iter().any(|c| c.liberties.len() == 1);
        }
        list.iter().all(|p| (self.liberties(p) == Some(1)) != denied)
    }

    /// "S14 has two free points", "down to its last liberty"
    fn free_points(&self, i: usize) -> bool {
        let t = self.t;
        let (count, last) = if t.is(i, &["last"]) { (1.0, i) } else if t.is(i, &["no"]) { (0.0, i) } else { match t.number(i) { Some(n) => n, None => return true } };
        let j = t.skip(last + 1, &["single"]);
        let free = t.is(j, &["left"]) && t.has(&["liberties"]) || t.is(j, &["liberty", "liberties"]) || t.is(j, &["free"]) && t.is(j + 1, &["point", "points"]);
        // "from two free points to four" is what a move did.
        if !free || self.supposed(i) || t.past(i) || t.near(i, &["will", "can", "gains", "gives", "from"]) {
            return true;
        }
        let (list, count) = (self.meant(i), count as usize);
        let has = |p: &Named| self.liberties(p) == Some(count) || self.group(p).is_some_and(|g| g.liberties.len() == count);
        if list.is_empty() {
            let position = self.known.position;
            return t.s.contains(GENERAL) || t.before(i).is_none() || position.chains().iter().any(|c| c.liberties.len() == count) || position.points().any(|q| has(&at(q, position.size())));
        }
        list.iter().all(|p| has(p)) != t.denied(i)
    }

    /// "White captured S14", "R15 takes your stone at R16", "you lost your stone at R16"
    fn captures(&self, i: usize) -> bool {
        let t = self.t;
        let killed = t.is(i, &["killed", "kills"]);
        let done = killed || t.is(i, &["captured", "took", "taken", "removed"]);
        let lost = t.is(i, &["lost", "lose", "loses"]);
        if !done && !lost && !t.is(i, &["kill", "capture", "captures", "capturing", "take", "takes", "taking", "remove", "removes"]) {
            return true;
        }
        let part = t.part(i);
        let mut victims: Vec<(&Named, Option<Color>)> = vec![];
        let mut j = i + 1;
        let (mut at, mut stones) = (false, false);
        loop {
            let mut owner = None;
            while t.is(j, &TO_POINTS) || t.side(j).is_some() || t.is(j, &["your"]) || t.number(j).is_some() {
                at |= t.is(j, &["at", "on"]);
                stones |= t.is(j, &STONES);
                owner = owner.or(t.side(j).map(|s| s.color));
                j += 1;
            }
            let (list, after) = t.list(j);
            if list.is_empty() {
                break;
            }
            victims.extend(list.into_iter().map(|p| (p, owner)));
            // "... and White's stone at A14"
            if !(t.is(after, &["and"]) || t.side(after).is_some()) {
                break;
            }
            j = after + t.is(after, &["and"]) as usize;
            if t.side(j).is_none_or(|s| !s.possessive) {
                break;
            }
        }
        if victims.is_empty() || lost && !stones {
            return true;
        }
        let move_made = (part.start..i).rev().find_map(|j| t.named(j)).and_then(|p| self.stone(p));
        let who = (part.start..i).rev().find_map(|j| t.side(j)).filter(|s| !s.possessive).map(|s| s.color);
        let captor = if lost { who.map(Color::other) } else { who.or(move_made) };
        let supposed = self.supposed(i);
        victims.iter().all(|(p, owner)| {
            let from = owner.or(captor.map(Color::other));
            let gone = self.taken(p, from) || (lost || killed) && self.known.proof.dead.contains(&p.text);
            if t.denied(i) {
                return !(done || lost) || !gone;
            }
            if gone || supposed {
                return true;
            }
            // "White took R12" may say that White played there.
            let place = t.is(i, &["took", "taken", "take", "takes", "taking"]) && !stones;
            match self.stone(p) {
                Some(c) if place && done && captor == Some(c) => true,
                Some(c) => !done && !lost && from.is_none_or(|f| f == c) && self.catchable(p, (i..part.end).any(|j| t.is(j, &SOON))),
                None => !done && !lost && !stones && (place || at),
            }
        })
    }

    /// A stone may only go on an empty point, and what was played is there.
    fn plays(&self, i: usize) -> bool {
        let t = self.t;
        let object = |j: usize| t.list(t.skip(j, &["at", "on", "the", "point"])).0;
        let full = |list: Vec<&Named>| list.iter().any(|p| self.stone(p).is_some());
        let sorry = t.denied(i) || t.past(i) || t.near(i, &["again", "instead"]);
        // An earlier part may have taken the stone away.
        let later = t.part(i).start > 0 && t.supposed(t.part(i).start, self.known.position);
        let asked = i == t.part(i).start || t.is(i - 1, &ASKED);
        let onto = asked
            && (t.is(i, &["extend", "jump", "move"]) && t.is(i + 1, &["to", "at"])
                || t.is(i, &["push", "reply", "answer", "respond", "connect", "cut", "fill"]) && t.is(t.skip(i + 1, &["in"]), &["at"])
                || t.is(i, &["put", "place"]) && t.is(t.skip(i + 1, &["a", "your", "stone"]), &["at", "on"])
                || t.is(i, &["try", "consider"]));
        if t.is(i, &["play"]) || onto {
            let own = t.before(i).map(|(_, s)| s.color).filter(|_| t.is(i, &["cut", "put"]));
            let list = t.list(t.skip(i + 1, &["at", "on", "in", "to", "the", "point", "a", "your", "stone", "playing"])).0;
            return sorry || later || list.iter().all(|p| self.stone(p).is_none() || own.is_some() && self.stone(p) == own);
        }
        if t.is(i, &["move", "point", "reply", "answer"]) && t.is(i + 1, &["is"]) {
            let list = object(i + 2);
            let last = i > 0 && t.is(i - 1, &["last", "latest", "previous"]);
            if last && let Some((_, side)) = t.before(i) {
                return list.iter().all(|p| self.stone(p) == Some(side.color));
            }
            return sorry || last || later || !(i > 0 && t.is(i - 1, &["best", "right", "next", "correct", "better", "key", "vital", "urgent", "biggest", "only"])) || !full(list);
        }
        if t.is(i, &["move"]) && t.is(i + 1, &["was", "at", "on"]) && i > 0 && t.is(i - 1, &["last", "latest", "previous"]) && let Some((_, side)) = t.before(i) {
            return object(i + 2).iter().all(|p| self.stone(p) == Some(side.color));
        }
        // "Playing S14 made it solid" speaks of the move that was played, "playing S14 now" can't.
        if t.is(i, &["playing"]) && !t.near(i, &["not", "again"]) {
            let (list, after) = t.list(t.skip(i + 1, &["at", "on"]));
            let ahead = ["now", "next", "will", "would", "can", "could", "saves", "connects", "joins", "captures", "cuts", "kills", "wins", "takes", "lets", "keeps"];
            let how = i > 0 && t.is(i - 1, &["by"]) && t.near(i, &["can", "could"]);
            return !(t.is(after, &ahead) || how) || !full(list);
        }
        if t.is(i, &["played"]) {
            let list = object(i + 1);
            if t.near(i, &["nobody"]) {
                return !full(list);
            }
            // "You played S14 when you could have waited" states a fact all the same.
            let from = t.part(i).start;
            let unsure = t.denied(i) || (from..i).any(|j| t.is(j, &["if", "had", "would", "could", "when", "once", "after", "before", "was", "were"]));
            let Some((_, side)) = t.before(i).filter(|(_, s)| !s.possessive && !unsure && !later) else { return true };
            // A stone that was played and is gone was taken.
            return list.iter().all(|p| self.stone(p) == Some(side.color) || self.taken(p, Some(side.color)));
        }
        true
    }

    /// "White's two stones at Q15", "a white stone on Q15", "White holds Q15", "Black's R12", "Q15 belongs to White"
    fn owner(&self, i: usize) -> bool {
        let t = self.t;
        if t.is(i, &["belongs", "belong"]) && t.is(i + 1, &["to"]) && !self.supposed(i) {
            let Some(side) = t.side(t.skip(i + 2, &["your"])) else { return true };
            return self.meant(i).iter().all(|p| (self.stone(p) == Some(side.color)) != t.denied(i));
        }
        // "The chain Q15, S15" has one colour.
        if t.is(i, &["chain", "group", "stones"]) && t.side(i.wrapping_sub(1)).is_none() && !self.supposed(i) && !t.past(i) {
            let (list, _) = t.list(i + 1);
            if t.is(i, &["chain", "group"]) && list.iter().any(|p| self.stone(p).is_none() || self.stone(p) != self.stone(list[0])) {
                return false;
            }
        }
        let Some(side) = t.side(i) else { return true };
        let wrong = |p: &&Named| self.stone(p) != Some(side.color);
        let against = |p: &&Named| self.stone(p) == Some(side.color.other());
        let mut j = i + 1;
        let mut count = None;
        while t.is(j, &DESCRIBED) || t.number(j).is_some() {
            count = t.number(j).map(|n| n.0 as usize).or(count);
            j += 1;
        }
        // "yours at S14"
        let yours = t.is(i, &["yours"]) && t.is(i + 1, &["at"]);
        if t.is(j, &STONES) || yours {
            // Stones that were taken stand there no more, and the sentence may say so.
            let taking = t.near(i, &["capture", "captures", "captured", "take", "takes", "took", "taken", "remove", "removes", "removed", "lost", "lose", "loses", "gone"]);
            let k = if yours { i + 2 } else { t.skip(j + 1, &["at", "on"]) };
            let around = t.is(k, &["around"]);
            let list = t.list(k + around as usize).0;
            if t.denied(i) || self.supposed(i) || t.past(i) && !list.iter().any(against) {
                return t.denied(i) && !t.near(i, &["no"]) || !t.denied(i) || !list.iter().any(|p| self.stone(p) == Some(side.color));
            }
            if list.iter().any(|p| if around { against(p) } else { wrong(p) && !(taking && self.taken(p, Some(side.color))) }) {
                return false;
            }
            // "your four stones at S14"
            if let (Some(n), [p], false, false) = (count, &list[..], around, taking) && !t.is(i + 1, &["has", "have"]) {
                // The stones that were saved are part of a longer chain now.
                let sizes = self.sizes(p);
                return sizes.contains(&n) || t.near(i, &["saves", "saved", "runs", "extends"]) && n <= sizes[1];
            }
            return true;
        }
        if t.denied(i + 1) || t.past(i) {
            return true;
        }
        if side.possessive && t.named(i + 1).is_some() {
            let list = t.list(i + 1).0;
            return !list.iter().any(against) && (self.supposed(i + 2) || t.near(i, &["will", "can"]) || !list.iter().any(wrong));
        }
        let j = t.skip(i + 1, &["still", "also", "now", "already"]);
        if !side.possessive && t.is(j, &["has", "have", "holds", "hold", "occupies", "occupy", "owns", "own"]) && !t.is(j + 1, &["not"]) && !self.supposed(j) {
            return !t.list(j + 1).0.iter().any(wrong);
        }
        // "White is at R16"
        if !side.possessive && t.is(j, &["is", "are"]) && !self.supposed(j) {
            let on = t.skip(j + 1, &["still", "also", "now", "already"]);
            return !t.is(on, &["at", "on"]) || !t.list(on + 1).0.iter().any(wrong);
        }
        true
    }

    /// "R17 connects to S14"
    fn joins(&self, i: usize) -> bool {
        let t = self.t;
        if !t.is(i, &["connects", "joins", "links"]) || t.denied(i) || self.supposed(i) || i == 0 || t.named(i - 1).is_none() {
            return true;
        }
        let to = t.list(t.skip(i + 1, &["to", "with", "the", "your", "stone", "stones", "at"])).0;
        let from = t.named(i - 1).expect("asked above");
        to.iter().all(|p| self.stone(p).is_none() || self.together(from, p))
    }

    /// "White cut R14 from R13", "your stones S14 and R14 are cut apart"
    fn cuts(&self, i: usize) -> bool {
        let t = self.t;
        if !t.is(i, &["cut", "cuts", "separated", "split", "splits"]) || t.denied(i) {
            return true;
        }
        let skip = |j: usize| (j..t.words.len()).find(|&j| !(t.is(j, &TO_POINTS) || t.side(j).is_some() || t.is(j, &["your", "from", "between", "apart"]))).unwrap_or(t.words.len());
        let (mut list, after) = t.list(skip(i + 1));
        if list.is_empty() && t.ends(i) || t.is(i + 1, &["apart"]) {
            list = self.meant(i);
        } else if t.is(t.skip(after, &["off"]), &["from"]) {
            list.extend(t.list(skip(after)).0);
        }
        // One chain can never be cut, whoever moves; one group is not cut now.
        let could = self.supposed(i) || t.near(i, &["can", "will"]);
        let chain = |p: &Named| p.at.and_then(|at| self.known.position.chain(at)).map(|c| c.stones);
        !list.iter().skip(1).any(|p| if could { chain(p).is_some() && chain(p) == chain(list[0]) } else { self.together(list[0], p) })
    }

    /// "The ladder catches S14", "S14 is caught in a ladder"
    fn ladder(&self, i: usize) -> bool {
        let t = self.t;
        if !t.is(i, &["catches", "catch", "caught"]) || self.supposed(i) {
            return true;
        }
        let mut list = t.list(t.skip(i + 1, &[&TO_POINTS[..], &["your"][..]].concat())).0;
        if list.is_empty() {
            list = self.meant(i);
        }
        list.iter().all(|p| self.stone(p).is_none() || self.catchable(p, false) != t.denied(i) || self.known.proof.dead.contains(&p.text))
    }
}

fn at(p: Point, size: u8) -> Named {
    Named { word: 0, text: p.gtp(size), at: Some(p) }
}
