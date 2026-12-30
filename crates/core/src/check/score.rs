//! Who leads, by how much, with what chance, and what a move cost.
use super::text::{BE, FILLERS, GENERAL, HEDGES, Sentence};
use super::{Known, Seen};
use crate::types::Color;
use crate::words::read_number;

pub fn scores_are_right(t: &Sentence, known: &Known) -> bool {
    let leads = leads(t, known);
    let mut measured = vec![false; leads.len()];
    let numbers = Numbers { t, known, leads: &leads };
    if !numbers.are_right(&mut measured) {
        return false;
    }
    t.s.contains('?') || is_even(t, known) && leads.iter().zip(measured).all(|(l, m)| lead_is_right(t, known, l, m))
}

/// The scores and chances a statement at word `i` may go by: the board now, unless the sentence
/// speaks of another time or of a board that is only imagined.
fn times<'a>(t: &Sentence, known: &Known<'a>, i: usize) -> Vec<&'a Seen> {
    let from = t.back(i, &HEDGES).is_some_and(|j| t.is(j, &["from"]));
    // "turned a 13-point lead into a 4-point lead"
    let turned = (i..t.part(i).end).any(|j| t.is(j, &["into"])) && t.near(i, &["turned", "turns"]);
    let other = from || turned || t.past(i) || t.supposed(i, known.position);
    let proof = known.proof;
    if other {
        vec![&proof.now, &proof.before, &proof.lines]
    } else if t.follows(i) {
        vec![&proof.now, &proof.lines]
    } else {
        vec![&proof.now]
    }
}

// --- Who leads -------------------------------------------------------------------------------

struct Lead {
    word: usize,
    color: Color,
    /// 1 when they are said to be ahead, -1 behind.
    sign: f64,
    denied: bool,
}

/// Words that may follow "ahead", "winning" and the like when the whole game is meant.
const GOES_ON: [&str; 36] = [
    "by", "now", "here", "overall", "clearly", "easily", "slightly", "at", "on", "in", "too", "again", "already", "anyway", "right", "for", "after", "because",
    "with", "despite", "if", "when", "unless", "until", "as", "than", "before", "only", "not", "still", "just", "even", "this", "once", "any", "comfortably",
];
const ADVERBS: [&str; 13] =
    ["well", "far", "clearly", "slightly", "comfortably", "easily", "barely", "narrowly", "not", "longer", "no", "much", "really"];
const SIZES: [&str; 18] = [
    "small", "big", "clear", "large", "slight", "huge", "comfortable", "solid", "narrow", "safe", "good", "tiny", "real", "nice", "winning", "point", "points", "of",
];
const TAKES: [&str; 24] = [
    "has", "have", "had", "holds", "hold", "keeps", "keep", "is", "are", "was", "were", "with", "takes", "took", "taken", "gains", "gained", "gets", "got", "enjoys", "regains",
    "regained", "in", "be",
];
const LOSES: [&str; 9] = ["lose", "loses", "lost", "losing", "gave", "gives", "threw", "given", "away"];
const LOCAL: [&str; 19] = [
    "corner", "corners", "lower", "bottom", "top", "centre", "center", "there", "locally", "fight", "fights", "race", "ladder", "battle", "liberties", "area",
    "region", "ko", "semeai",
];

/// The part speaks of a piece of the board, not of the game.
fn local(t: &Sentence, i: usize) -> bool {
    let within = |i: usize| {
        t.near(i, &LOCAL)
            || t.part(i).any(|j| {
                t.is(j, &["upper"]) && !t.is(j + 1, &["hand"]) || t.is(j, &["left", "right", "side"]) && j > 0 && t.is(j - 1, &["the", "left", "right"]) || t.is(j, &["at", "around", "near"]) && t.named(j + 1).is_some()
            })
    };
    let from = t.part(i).start;
    // "In the lower left, White is ahead."
    within(i) || from > 0 && { let p = t.part(from - 1); t.is(p.start, &["in", "on", "at", "around", "locally"]) && p.len() <= 6 && within(p.start) }
}

/// "White is winning", "you are 3.7 points behind", "a 13-point lead for White", "in your favour".
fn leads(t: &Sentence, known: &Known) -> Vec<Lead> {
    let mut found: Vec<Lead> = vec![];
    for k in 0..t.words.len() {
        let hit = lead_at(t, k).or_else(|| {
            // "You were ahead, but now White is."
            let part = t.part(k);
            let last = found.last()?;
            // "You had a lead and lost it."
            if t.is(k, &["lost"]) && t.is(k + 1, &["it"]) && last.sign > 0.0 {
                return Some((-1.0, last.color));
            }
            if last.word >= part.start {
                return None;
            }
            let short = k + 1 == part.end && part.len() <= 6 && t.is(k, &["is", "are", "does", "do", "not"]);
            let (_, s) = t.before(k).filter(|(_, s)| short && !s.possessive)?;
            Some((last.sign, s.color))
        });
        let Some((sign, color)) = hit else { continue };
        if local(t, k) || t.supposed(k, known.position) && !t.is(k + 1, &["by"]) && !beside_number(t, k) {
            continue;
        }
        found.push(Lead { word: k, color, sign, denied: t.denied(k) || t.is(k, &["not"]) });
    }
    found
}

/// "The game is even."
fn is_even(t: &Sentence, known: &Known) -> bool {
    const EVEN: f64 = 2.0;
    (0..t.words.len()).all(|k| {
        let said = t.is(k, &["even", "level", "balanced", "equal", "tied"]) && t.ends(k) && t.near(k, &BE) && t.near(k, &["game", "score", "position", "match", "sides"]);
        !said || local(t, k) || t.supposed(k, known.position) || times(t, known, k).iter().flat_map(|s| &s.scores).any(|s| (s.abs() <= EVEN) != t.denied(k))
    })
}

fn beside_number(t: &Sentence, k: usize) -> bool {
    t.part(k).any(|j| t.number(j).is_some())
}

fn lead_at(t: &Sentence, k: usize) -> Option<(f64, Color)> {
    let prev = |list: &[&str]| k > 0 && t.is(k - 1, list);
    let game = t.is(k + 1, &["the", "this"]) && t.is(k + 2, &["game", "match"]);
    let counted = prev(&["point", "points", "pts"]);
    let on = t.ends(k) || t.is(k + 1, &GOES_ON) && !(t.is(k + 1, &["this"]) && !game);
    let subject = || subject(t, k);
    // "is winning", "White winning", "is clearly winning"
    let stated = || t.back(k, &ADVERBS).is_some_and(|j| t.is(j, &BE) || t.is(j, &FILLERS) || t.person(j).is_some());
    let chances = t.near(k, &["chance", "chances", "percent", "probability", "odds"]) || t.part(k).any(|j| t.gap(j).starts_with('%'));
    let own_game = |j: usize| t.person(j).filter(|s| !s.possessive).map(|s| s.color);
    let both = |sign: f64, color: Option<Color>| color.map(|c| (sign, c));
    match t.words[k].text.as_str() {
        // "White, by about 4 points", "you are, by 4"
        "white" | "black" | "you" | "opponent" | "is" | "are" if t.is(k + 1, &["by"]) && t.number(t.skip(k + 2, &HEDGES)).is_some() => both(1.0, own_game(k).or_else(subject)),
        w @ ("more" | "fewer" | "less") if t.near(k, &["points", "point"]) && (prev(&["point", "points"]) || t.is(k + 1, &["points"])) && t.near(k, &["than"]) => {
            let than = (k..t.part(k).end).find(|&j| t.is(j, &["than"]))?;
            t.person(t.skip(than + 1, &["your"])).and_then(|_| both(if w == "more" { 1.0 } else { -1.0 }, subject()))
        }
        "catch" if prev(&["to"]) && t.person(t.skip(k + 1, &["your"])).is_some_and(|s| !s.possessive) => both(-1.0, subject()),
        "passed" if own_game(t.skip(k + 1, &["your"])).is_some() => both(1.0, subject()),
        "ahead" if !prev(&["look", "plan", "think", "read", "go", "moves", "move", "straight"]) && (on || counted || t.is(k + 1, &["of"]) && t.person(t.skip(k + 2, &["your"])).is_some()) => {
            both(1.0, subject())
        }
        "behind" if (k > 0 && t.person(k - 1).is_some() || !t.near(k, &["leave", "leaves", "leaving", "left"])) && (on || counted || t.person(t.skip(k + 1, &["your"])).is_some_and(|s| !s.possessive)) => both(-1.0, subject()),
        "winning" if (on || game || t.is(k + 1, &["position", "side"])) && (stated() || t.is(k + 1, &["position"])) => both(1.0, subject()),
        "losing" if (on || game || t.is(k + 1, &["position", "side"])) && (stated() || t.is(k + 1, &["position"])) => both(-1.0, subject()),
        "win" if t.is(k + 1, &["for"]) && prev(&SIZES) => both(1.0, own_game(t.skip(k + 2, &["your"]))),
        w @ ("win" | "wins" | "won" | "lose" | "loses" | "lost") if (!prev(&["to"]) || t.near(k, &["course", "likely", "going", "set"])) && !chances => {
            let whole = game && t.ends(k + 2) || t.ends(k) && t.back(k, &FILLERS).is_some_and(|j| t.is(j, &["will", "should", "to"]) || t.person(j).is_some_and(|s| !s.possessive));
            // "The game is lost" is said to the person.
            if matches!(w, "won" | "lost") && t.ends(k) && t.near(k, &["game"]) && t.near(k, &BE) && t.before(k).is_none() {
                // To two people "the game is not lost" says nothing that is false for one of them.
                return if t.knows_you() || !t.denied(k) { both(if w == "won" { 1.0 } else { -1.0 }, t.you_at(k)) } else { None };
            }
            if whole { both(if w.starts_with('w') { 1.0 } else { -1.0 }, subject()) } else { None }
        }
        "trail" | "trails" | "trailing" | "trailed" => both(-1.0, subject()),
        "leads" | "led" | "leading" | "lead" if verb(t, k) => {
            let away = t.is(k + 1, &["to", "into"]) || t.is(k + 1, &["the", "this", "a"]) && !game || !on && !game && t.words[k].text == "leading" && t.number(k + 1).is_none();
            if away { None } else { both(1.0, subject()) }
        }
        "lead" if t.is(t.skip(k + 1, &["now", "has"]), &["belongs", "passed", "passes", "goes", "went", "gone"]) => {
            both(1.0, (k + 2..t.part(k).end).find(|&j| t.is(j, &["to"])).and_then(|j| own_game(t.skip(j + 1, &["your"]))))
        }
        "lead" | "edge" | "advantage" => owned(t, k),
        "deficit" => owned(t, k).map(|(sign, c)| (-sign, c)),
        "hand" if prev(&["upper"]) => owned(t, k - 1),
        "front" if prev(&["in"]) && (!t.is(k + 1, &["of"]) || own_game(t.skip(k + 2, &["your"])).is_some()) => both(1.0, subject()),
        w @ ("up" | "down") if (t.is(k + 1, &["by"]) || counted || t.number(t.skip(k + 1, &HEDGES)).is_some_and(|(_, last)| t.is(last + 1, &["point", "points"]))) && stated_or_counted(t, k) => {
            both(if w == "up" { 1.0 } else { -1.0 }, subject())
        }
        w @ ("good" | "better" | "bad" | "worse") if t.is(k + 1, &["for"]) && t.near(k, &["game", "position", "score", "result", "situation", "outcome"]) => {
            both(if matches!(w, "good" | "better") { 1.0 } else { -1.0 }, own_game(t.skip(k + 2, &["your"])))
        }
        "turned" if t.near(k, &["around"]) && t.near(k, &["game", "tables"]) => both(1.0, subject()),
        w @ ("better" | "worse") if on || t.is(k + 1, &["off", "placed", "position", "score"]) => {
            let j = t.back(k, &ADVERBS).and_then(|j| if t.is(j, &["point", "points"]) { t.back(j, &["point", "points", "about", "roughly", "is", "are"]).map(|n| n + 1) } else { Some(j) })?;
            let says = t.is(j, &BE) || t.is(j, &FILLERS) || t.part(j).any(|j| t.is(j, &BE));
            if says { both(if w == "better" { 1.0 } else { -1.0 }, subject()) } else { None }
        }
        "favour" | "favor" if prev(&["in"]) && t.is(k + 1, &["of"]) => both(1.0, own_game(t.skip(k + 2, &["your"]))),
        "favour" | "favor" if k > 0 && t.person(k - 1).is_some_and(|s| s.possessive) => both(1.0, t.person(k - 1).map(|s| s.color)),
        "favour" | "favor" | "favours" | "favors" | "prefers" | "likes" => {
            let j = t.skip(k + 1, &["your"]);
            if t.named(j + 1).is_some() { None } else { both(1.0, own_game(j)) }
        }
        "favoured" | "favored" | "favourite" | "favorite" => both(1.0, subject()),
        "underdog" => both(-1.0, subject()),
        "overtook" | "overtakes" | "overtaken" => both(if t.is(k + 1, &["by"]) { -1.0 } else { 1.0 }, subject()),
        _ => None,
    }
}

fn stated_or_counted(t: &Sentence, k: usize) -> bool {
    t.near(k, &BE) || t.back(k, &ADVERBS).is_some_and(|j| t.person(j).is_some())
}

/// "Lead" and its kin as a verb: "White leads", "you no longer lead", "do you lead".
fn verb(t: &Sentence, k: usize) -> bool {
    match t.words[k].text.as_str() {
        "lead" => t.back(k, &[&FILLERS[..], &ADVERBS[..]].concat()).is_some_and(|j| t.is(j, &["do", "does", "will"]) || t.person(j).is_some_and(|s| !s.possessive)) && !t.is(k.wrapping_sub(1), &["a", "the", "an"]),
        _ => true,
    }
}

/// Whose lead it is: "White has a lead of 4 points", "your lead", "that cost you the lead".
fn owned(t: &Sentence, k: usize) -> Option<(f64, Color)> {
    if t.is(k + 1, &["of"]) && t.is(k + 2, &["the"]) {
        return None;
    }
    let size = |j: usize| t.is(j, &SIZES) || t.is(j, &FILLERS) || t.is(j, &HEDGES) || t.is(j, &["up"]) || t.number(j).is_some();
    if let Some(j) = (k + 1..t.part(k).end.min(k + 6)).find(|&j| t.is(j, &["for"])) && (k + 1..j).all(size) {
        return t.person(t.skip(j + 1, &["your"])).map(|s| (1.0, s.color));
    }
    let j = (t.part(k).start..k).rev().find(|&j| !size(j))?;
    if let Some(side) = t.person(j) {
        if side.possessive {
            let gone = j > 0 && t.is(j - 1, &["lost", "lose", "loses", "losing", "thrown"]);
            return Some((if gone { -1.0 } else { 1.0 }, side.color));
        }
        let by = |list: &[&str]| t.back(j, &["your"]).is_some_and(|i| t.is(i, list));
        return if by(&["cost", "costs"]) { Some((-1.0, side.color)) } else if by(&["gives", "gave", "leaves", "hands", "handed", "given"]) { Some((1.0, side.color)) } else { None };
    }
    let sign = if t.is(j, &TAKES) { 1.0 } else if t.is(j, &LOSES) { -1.0 } else { return None };
    // "White needs 4 points to take the lead"
    if t.back(j, &FILLERS).is_some_and(|i| t.is(i, &["to"])) {
        return None;
    }
    subject(t, j).map(|c| (sign, c))
}

/// Who the part of the sentence at word `k` is about.
fn subject(t: &Sentence, k: usize) -> Option<Color> {
    const OF_THE_GAME: [&str; 12] = ["position", "game", "side", "situation", "score", "lead", "point", "points", "chances", "board", "result", "has"];
    let from = t.part(k).start;
    for j in (from..k).rev() {
        let Some(side) = t.person(j) else { continue };
        let about = |i: usize| t.is(i, &OF_THE_GAME) || t.is(i, &BE) || t.is(i, &FILLERS) || t.is(i, &ADVERBS) || t.is(i, &HEDGES) || t.number(i).is_some();
        if !side.possessive || (j + 1..k).all(about) {
            return Some(side.color);
        }
    }
    // "White played well, and is now ahead": the part has no subject of its own.
    let bare = |i: usize| t.is(i, &BE) || t.is(i, &FILLERS) || t.is(i, &ADVERBS) || t.is(i, &HEDGES) || t.is(i, &["and", "but", "yet", "though", "has", "have", "point", "points"]) || t.number(i).is_some();
    if from == 0 || !(from..k).all(bare) {
        return None;
    }
    (0..from).rev().find_map(|j| t.person(j).filter(|s| !s.possessive)).map(|s| s.color)
}

fn lead_is_right(t: &Sentence, known: &Known, lead: &Lead, measured: bool) -> bool {
    // "You no longer lead by 13 points" is about the 13.
    if t.supposed(lead.word, known.position) || lead.denied && measured {
        return true;
    }
    let sign = lead.sign * lead.color.sign();
    let seen = times(t, known, lead.word);
    let mut sides = seen.iter().flat_map(|s| s.scores.iter().copied()).peekable();
    let holds = |v: f64| if lead.denied { v * sign <= 0.0 } else { v * sign > 0.0 };
    if sides.peek().is_some() { sides.any(holds) } else { seen.iter().flat_map(|s| &s.winrates).any(|w| holds(w - 0.5)) }
}

// --- Numbers ---------------------------------------------------------------------------------

/// Words that make a bare number of points a claim about the score.
const SCORE_WORDS: [&str; 45] = [
    "worth", "lose", "loses", "lost", "losing", "cost", "costs", "gain", "gains", "gained", "ahead", "behind", "lead", "leads", "leading", "win", "wins", "won",
    "winning", "score", "swing", "better", "worse", "territory", "profit", "loss", "drop", "drops", "dropped", "gap", "difference", "komi", "about", "around",
    "roughly", "estimate", "mistake", "blunder", "error", "slip", "advantage", "edge", "margin", "went", "gave",
];
const LOST: [&str; 13] = ["lose", "loses", "lost", "losing", "gave", "gives", "threw", "throws", "wasted", "dropped", "drops", "drop", "given"];
const FAULTS: [&str; 9] = ["loss", "losses", "mistake", "blunder", "slip", "error", "swing", "better", "worse"];
const COSTS: [&str; 3] = ["cost", "costs", "costing"];
const GAINED: [&str; 9] = ["gain", "gains", "gained", "won", "wins", "win", "profit", "profited", "earned"];
const LEADING: [&str; 13] =
    ["ahead", "behind", "lead", "leads", "leading", "gap", "margin", "difference", "score", "winning", "losing", "trails", "advantage"];
const LAND: [&str; 3] = ["territory", "area", "land"];
const CHANGES: [&str; 22] = [
    "cut", "cuts", "shrank", "shrinks", "shrunk", "closed", "closes", "reduced", "reduces", "fell", "falls", "dropped", "drops", "grew", "grows", "narrowed", "went", "goes",
    "moved", "moves", "down", "up",
];
const CHANCE_WORDS: [&str; 18] = [
    "win", "wins", "winning", "losing", "lose", "winrate", "chance", "chances", "probability", "odds", "likely", "favourite", "katago", "engine", "black", "white", "you",
    "your",
];
const LONG_AGO: [&str; 5] = ["earlier", "before", "previous", "previously", "another"];

/// What a number of points is said to measure.
#[derive(Clone, Copy, PartialEq)]
enum Measure { Lead, Loss, Land, Worth, Other }

struct Numbers<'a> {
    t: &'a Sentence<'a>,
    known: &'a Known<'a>,
    leads: &'a [Lead],
}

impl Numbers<'_> {
    fn are_right(&self, measured: &mut [bool]) -> bool {
        let t = self.t;
        if t.has(&["flip", "toss"]) && t.has(&["coin"]) && !self.chance(0, 0.5, 0.05, None) {
            return false;
        }
        let mut next = 0;
        while next < t.words.len() {
            let i = next;
            next += 1;
            // "half of the time", "your chances are even"
            let half = t.is(i, &["half"]) && t.is(t.skip(i + 1, &["of", "the"]), &["time", "games"]) || t.is(i, &["even"]) && t.ends(i) && t.near(i, &["chances", "odds"]);
            if half && t.has(&CHANCE_WORDS) && !self.chance(i, 0.5, 0.05, Some(i)) {
                return false;
            }
            // "It cost nothing", "a loss of a point"
            let cost = i > 0 && t.is(t.skip(i, &["a", "single"]), &["point"]) && t.is(i, &["a"]) && t.near(i, &["lost", "loss", "cost", "costs", "loses"]);
            if t.is(i, &["nothing"]) && i > 0 && (t.is(i - 1, &["lost", "lose", "loses"]) || t.is(i - 1, &COSTS) || t.is(i - 1, &GAINED)) || cost {
                let v = if cost { 1.0 } else { 0.0 };
                if !self.losses(i, i, i - 1).iter().any(|l| (l - v).abs() < 1.5) && !t.s.contains(GENERAL) {
                    return false;
                }
                continue;
            }
            let Some((value, last)) = t.number(i) else { continue };
            next = last + 1;
            // "one game in four", "50-50", "three to one against you"
            if let Some((ratio, end)) = self.ratio(value, last) {
                next = end + 1;
                if !ratio { return false }
                continue;
            }
            if !self.number_is_right(i, value, last, measured) {
                return false;
            }
        }
        true
    }

    fn number_is_right(&self, i: usize, value: f64, last: usize, measured: &mut [bool]) -> bool {
        let (t, known) = (self.t, self.known);
        let w = &t.words[i];
        let digits = w.text.starts_with(|c: char| c.is_ascii_digit());
        let decimals = w.text.split_once('.').map_or(0, |(_, d)| d.len() as i32);
        let hedged = i > 0 && t.is(i - 1, &HEDGES);
        let exact = 0.5 * 10f64.powi(-decimals) + 1e-6;
        let scores = |i: usize| times(t, known, i).into_iter().flat_map(|s| s.scores.iter().copied()).collect::<Vec<_>>();
        // "B+3.7"
        if i > 0 && t.gap(i - 1) == "+" && t.is(i - 1, &["b", "w", "black", "white"]) {
            let sign = if t.words[i - 1].text.starts_with('b') { 1.0 } else { -1.0 };
            return scores(i - 1).iter().any(|s| (s - sign * value).abs() <= exact);
        }
        // "79%", "79 percent"
        if t.gap(last).trim_start().starts_with('%') || t.is(last + 1, &["percent"]) || t.is(last + 1, &["per"]) && t.is(last + 2, &["cent"]) {
            return !t.has(&CHANCE_WORDS) || self.chance(i, value / 100.0, if hedged { 0.03 } else { exact / 100.0 }, Some(last));
        }
        let slack = if hedged { exact.max(1.0) } else { exact };
        let unit = t.is(last + 1, &["point", "points", "pts", "moku"]) && matches!(t.gap(last).trim(), "" | "-")
            || t.is(last + 1, &["more", "fewer"]) && t.is(last + 2, &["points"]) && t.near(i, &["than"]);
        // "a two-point jump" is a shape.
        if unit && t.is(last + 2, &["jump", "jumps", "extension", "extensions", "skip", "pincer", "gap", "space"]) {
            return true;
        }
        let prefix = if i == 0 { None } else { t.back(i, &HEDGES).filter(|j| (j + 1..i).len() <= 2) };
        let prefixed = |list: &[&str]| prefix.is_some_and(|j| t.is(j, list));
        let leading = t.near(i, &LEADING) || self.leads.iter().any(|l| t.part(i).contains(&l.word));
        // "Black leads by 3.7", "ahead by about 4", "your lead went from 13 points to about 4"
        let changes = t.part(i).any(|j| t.is(j, &CHANGES) && !self.leads.iter().any(|l| l.word == j));
        let bare = !t.is(last + 1, &["liberty", "liberties", "free", "stone", "stones", "visits", "moves", "games"]);
        let by = bare && prefixed(&["by"]) && leading;
        let moved = bare && prefixed(&["to", "from"]) && leading && changes && !(i > 1 && t.is(i - 2, &["move"]));
        let komi_named = t.is(last + 1, &["komi"]) || i > 1 && t.is(i - 1, &["of"]) && t.is(i - 2, &["komi"]);
        let given = bare && !unit && t.is(last + 1, &["for"]) && t.person(t.skip(last + 2, &["your"])).is_some() && (leading || t.near(i, &["is", "are"]));
        if !unit && !by && !moved && !komi_named && !given && !counts(t, i, last) {
            return true;
        }
        let measure = self.measure(i, last, by || moved);
        let set = |m: Measure| self.figures(m, i, last, by && changes, &scores(i));
        // "3-3 point", "4-4 points": a place, not a number. "2-3 points", "10 to 15 points": a range.
        let ranged = i > 0 && t.gap(i - 1) == "-" || i > 1 && t.is(i - 1, &["to"]) && !moved;
        let low = if ranged { read_number(&t.words[if t.gap(i - 1) == "-" { i - 1 } else { i - 2 }].text) } else { None };
        if unit && let Some(low) = low {
            let place = (3.0..=5.0).contains(&low) && (3.0..=5.0).contains(&value);
            let within = |f: &f64| (low - 0.5..=value + 0.5).contains(&f.abs());
            return place || self.is_general(i, last, measure) || !t.has(&SCORE_WORDS) || set(measure).iter().any(within);
        }
        let is_komi = (known.position.komi() - value).abs() <= slack;
        if komi_named || is_komi && t.has(&["komi"]) {
            return is_komi || t.s.contains(GENERAL);
        }
        if self.is_general(i, last, measure) {
            return true;
        }
        // The lead this number measures: "ahead by 4", "4 points ahead", "a lead of 4 points".
        let part = t.part(i);
        let lead = self.leads.iter().enumerate().filter(|(_, l)| part.contains(&l.word)).min_by_key(|(_, l)| l.word.abs_diff(i));
        if measure == Measure::Lead && !(by && changes) && let Some((n, lead)) = lead {
            measured[n] = true;
            let v = lead.sign * lead.color.sign() * value;
            return scores(i).iter().any(|s| (s - v).abs() <= slack) != lead.denied;
        }
        if unit && !by && !moved {
            let scoring = t.has(&SCORE_WORDS);
            // "two points apart", "3 points where White can cut": points of the board.
            let places = t.is(last + 2, &["apart", "away", "where", "that", "on", "next", "between", "left", "right"]) || t.gap(last + 1).trim_start().starts_with(':');
            let small = !digits && value <= 10.0;
            if !scoring && decimals == 0 && (small || places) || places && !t.has(&["worth", "ahead", "behind", "leads", "lead", "lost", "cost"]) {
                return true;
            }
            // "worth more than one point here or there": a way of speaking, about no move of this game.
            let about_the_game = !t.points.is_empty() || t.has(&["this", "that", "it"]) && !t.has(&["than"]) || (0..t.words.len()).any(|j| t.side(j).is_some());
            if small && value <= 2.0 && !t.has(&["for"]) && measure != Measure::Loss && (!about_the_game || t.is(last + 2, &["better"]) && t.is(last + 3, &["known"])) {
                return true;
            }
        }
        // "3.7 points for White": whose they are counts.
        if measure == Measure::Lead && let Some(c) = t.meant_for(last) {
            return scores(i).iter().any(|s| (s * c.sign() - value).abs() <= slack);
        }
        set(measure).iter().any(|f| (f.abs() - value).abs() <= slack)
    }

    /// General advice speaks of no move of this game: "[[model]] Most endgame moves are worth 2 to 10 points."
    fn is_general(&self, i: usize, last: usize, measure: Measure) -> bool {
        let t = self.t;
        let lead = measure == Measure::Lead && self.leads.iter().any(|l| t.part(i).contains(&l.word));
        let pointed = t.has(&["that", "this"]) && t.has(&["was", "is", "cost", "costs", "lost", "loses", "gave"]) || t.near(last, &["lost", "cost", "was"]) && (0..t.words.len()).any(|j| t.side(j).is_some());
        t.s.contains(GENERAL) && t.points.is_empty() && !lead && !pointed
    }

    /// The word closest to the number says what it measures.
    fn measure(&self, i: usize, last: usize, of_a_lead: bool) -> Measure {
        let t = self.t;
        let part = t.part(i);
        let kind = |j: usize| {
            if self.leads.iter().any(|l| l.word == j) { return Some(Measure::Lead) }
            if t.is(j, &["worth"]) {
                let more = part.clone().any(|j| t.is(j, &["more"]) && !t.is(j + 1, &["than"]));
                return Some(if more || t.near(j, &["mistake", "blunder", "error", "slip"]) { Measure::Loss } else { Measure::Worth });
            }
            if t.is(j, &["win", "better"]) && t.is(j + 1, &["back", "known"]) { return None }
            if t.is(j, &LOST) || t.is(j, &FAULTS) || t.is(j, &COSTS) || t.is(j, &GAINED) { return Some(Measure::Loss) }
            if t.is(j, &LAND) { return Some(Measure::Land) }
            if t.is(j, &LEADING) { return Some(Measure::Lead) }
            None
        };
        if of_a_lead {
            let lost = part.clone().any(|j| t.is(j, &COSTS));
            return if lost { Measure::Loss } else { Measure::Lead };
        }
        // A label stands apart: "Points lost: 40."
        let from = if i > 0 && t.gap(i - 1).contains([':', '=']) { 0 } else { part.start };
        let near = (from..part.end).filter(|j| !(i..=last).contains(j)).filter_map(|j| Some((if j < i { i - j } else { j - last }, kind(j)?)));
        if let Some((_, found)) = near.min_by_key(|(far, _)| *far) {
            return found;
        }
        // "White has about 59 points", "62 points for you"
        let has = t.back(i, &HEDGES).is_some_and(|j| t.is(j, &["has", "have", "gets", "get"]));
        if has || t.meant_for(last).is_some() || t.has(&LAND) { Measure::Land } else { Measure::Other }
    }

    /// The known numbers a claim of this kind may state.
    fn figures(&self, measure: Measure, i: usize, last: usize, changed: bool, scores: &[f64]) -> Vec<f64> {
        let (t, proof) = (self.t, self.known.proof);
        let amounts = |on: bool| if on { proof.amounts.clone() } else { vec![] };
        let supposed = t.supposed(i, self.known.position);
        match measure {
            // "White cut your lead by 9 points" is what the move cost.
            Measure::Lead if changed => self.losses(i, last, i),
            Measure::Lead => scores.to_vec(),
            Measure::Loss => [self.losses(i, last, self.verb(i, last)), amounts(supposed)].concat(),
            Measure::Land => {
                let who = t.meant_for(last).or_else(|| t.before(i).map(|(_, s)| s.color));
                let whole = |c: Color| proof.land[c as usize].iter().copied();
                match who { Some(c) => whole(c).collect(), None => whole(Color::Black).chain(whole(Color::White)).collect() }
            }
            Measure::Worth => amounts(true),
            Measure::Other => [scores.to_vec(), self.losses(i, last, i), amounts(true)].concat(),
        }
    }

    /// The word of losing or gaining closest to the number.
    fn verb(&self, i: usize, last: usize) -> usize {
        let t = self.t;
        let part = if i > 0 && t.gap(i - 1).contains([':', '=']) { 0..t.part(i).end } else { t.part(i) };
        let says = |j: &usize| t.is(*j, &LOST) || t.is(*j, &FAULTS) || t.is(*j, &COSTS) || t.is(*j, &GAINED);
        part.filter(|j| !(i..=last).contains(j)).filter(says).min_by_key(|&j| if j < i { i - j } else { j - last }).unwrap_or(i)
    }

    /// What moves cost that the sentence can mean, by the side that is said to have lost.
    fn losses(&self, i: usize, last: usize, verb: usize) -> Vec<f64> {
        let t = self.t;
        let subject = || t.before(verb).map(|(_, s)| s.color);
        let loser = if t.is(verb, &COSTS) {
            t.person(t.skip(verb + 1, &["your"])).map(|s| s.color)
        } else if t.is(verb, &GAINED) {
            subject().or_else(|| t.meant_for(last)).map(Color::other)
        } else if t.is(verb, &LOST) {
            subject()
        } else if t.is(verb, &["loss", "losses", "mistake", "blunder", "slip", "error"]) {
            t.meant_for(last).or_else(subject)
        } else {
            None
        };
        let number = (0..t.words.len()).find(|&j| t.is(j, &["move"]) && t.gap(j) == " " && j + 1 != i).and_then(|j| t.number(j + 1)).map(|(n, _)| n as u32);
        let wide = t.supposed(i, self.known.position) || t.has(&LONG_AGO);
        // "You lost 9 points with R14"
        let with = t.part(i).find(|&j| t.is(j, &["with", "playing"]) && t.named(j + 1).is_some()).and_then(|j| t.named(j + 1));
        let meant = |l: &&super::Loss| match (number, with) {
            (Some(n), _) => l.number == Some(n),
            (None, Some(p)) => l.at == p.text,
            _ => l.asked || wide || t.points.iter().any(|p| l.at == p.text),
        };
        self.known.proof.losses.iter().filter(meant).filter(|l| loser.is_none_or(|c| l.color.is_none_or(|o| o == c))).map(|l| l.points).collect()
    }

    // --- Chances -------------------------------------------------------------------------------

    /// "one game in four", "50-50", "three to one against you": whether it holds, and its last word.
    fn ratio(&self, value: f64, last: usize) -> Option<(bool, usize)> {
        let t = self.t;
        let about = t.has(&["win", "wins", "winning", "won", "lose", "loses", "chance", "chances", "odds"]);
        if value == 50.0 && t.gap(last) == "-" && t.number(last + 1).is_some_and(|(v, _)| v == 50.0) {
            return Some((self.chance(last, 0.5, 0.05, None), last + 1));
        }
        let j = t.skip(last + 1, &["game", "games", "times"]);
        let j = if t.is(j, &["out"]) { j + 1 } else { j };
        if about && t.is(j, &["in", "of"]) && let Some((all, end)) = t.number(j + 1).filter(|(all, _)| *all >= value && *all <= 100.0) {
            return Some((self.chance(last, value / all, 0.06, Some(end)), end));
        }
        if t.has(&["odds"]) && t.is(last + 1, &["to"]) && let Some((one, end)) = t.number(last + 2) {
            let ours = if t.is(end + 1, &["against"]) { one } else { value } / (value + one);
            let side = t.person(t.skip(end + 2, &["your", "favour", "favor", "of"])).map(|s| s.color);
            return Some((self.chance_is(last, ours, 0.06, side), end));
        }
        None
    }

    /// Whether the chance said at word `i`, up to word `last`, is known: of the side and the end it speaks of.
    fn chance(&self, i: usize, p: f64, slack: f64, last: Option<usize>) -> bool {
        let t = self.t;
        let Some(last) = last else { return self.chance_is(i, p, slack, None) };
        // "a 24% chance that White wins", "a 76% chance White wins", "a 76% chance for White"
        let j = t.skip(last + 1, &["percent", "per", "cent", "chance", "chances", "of", "winning", "win", "to", "losing", "probability", "for", "that", "your"]);
        let named = if t.is(last + 1, &["for", "chance", "chances", "percent", "probability"]) { t.person(j).filter(|_| t.part(i).contains(&j)) } else { None };
        // "White's last move left 76%" does not say whose chance it is.
        let before = || {
            let own = |j: usize| t.is(j + 1, &["chance", "chances", "winning", "win", "winrate", "odds", "probability", "is"]);
            t.before(i).filter(|(j, s)| !s.possessive || own(*j)).map(|(_, s)| s)
        };
        // "Your chances are slim, about 24%"
        let earlier = || (0..t.part(i).start).rev().find_map(|j| t.person(j).filter(|s| s.possessive && t.is(j + 1, &["chance", "chances", "odds", "winning"])));
        let side = named.or_else(before).or_else(earlier).map(|s| s.color);
        let ends = |list: &[&str]| t.part(i).filter(|&j| t.is(j, list)).map(|j| j.abs_diff(i)).min();
        let (win, lose) = (ends(&["win", "wins", "winning", "won"]), ends(&["lose", "loses", "losing", "defeat", "lost"]));
        let losing = lose.is_some_and(|l| win.is_none_or(|w| l < w));
        self.chance_is(i, p, slack, side.map(|c| if losing { c.other() } else { c }))
    }

    fn chance_is(&self, i: usize, p: f64, slack: f64, side: Option<Color>) -> bool {
        let known = times(self.t, self.known, i);
        known.iter().flat_map(|s| &s.winrates).any(|f| {
            let black = (f - p).abs() <= slack;
            let white = (1.0 - f - p).abs() <= slack;
            match side { Some(Color::Black) => black, Some(Color::White) => white, None => black || white }
        })
    }
}

/// A bare number that can only be points: "Points lost: 40", "a loss of 40", "it cost you 40".
fn counts(t: &Sentence, i: usize, last: usize) -> bool {
    if !t.ends(last) || i == 0 {
        return false;
    }
    let mut j = i - 1;
    let label = t.gap(j).trim_start().starts_with([':', '=']) || t.is(j, &["is", "was", "of"]) || t.is(j, &HEDGES);
    while j > 0 && (t.is(j, &["is", "was", "of", "you", "black", "white", "them"]) || t.is(j, &HEDGES)) {
        j -= 1;
    }
    t.is(j, &["cost", "costs", "lost", "loses", "lose"]) || label && t.is(j, &["loss", "points", "lead", "margin", "score"])
}
