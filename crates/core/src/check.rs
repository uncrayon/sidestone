//! Checks what a model wrote against what is known. A sentence that names a point nobody gave it,
//! says something false about the stones on the board, or states a number no fact supports is taken
//! out. When a phrase is not clearly such a claim, it stays: this must not mangle ordinary prose.
use crate::board::{Point, Position};
use crate::types::{Analysis, Color, MoveFacts, PositionFacts};
use crate::words::read_number;
use std::collections::HashSet;

/// The numbers a text may state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Numbers {
    /// Leads, from Black's side.
    pub scores: Vec<f64>,
    /// Points without a side: losses, territory, komi, the worth of an area.
    pub amounts: Vec<f64>,
    /// Black's chances, 0 to 1.
    pub winrates: Vec<f64>,
}

impl Numbers {
    pub fn add_position(&mut self, f: &PositionFacts) {
        self.scores.extend(f.score);
        self.winrates.extend(f.winrate);
        self.amounts.extend(f.black_points.into_iter().chain(f.white_points));
    }

    pub fn add_move(&mut self, m: &MoveFacts) {
        self.scores.extend(m.score_before.into_iter().chain(m.score_after));
        self.amounts.extend(m.loss);
        self.amounts.push(m.captured as f64);
        if let Some(b) = &m.best {
            self.scores.push(b.score);
            self.winrates.push(b.winrate);
        }
    }

    pub fn add_analysis(&mut self, a: &Analysis) {
        self.scores.push(a.score);
        self.winrates.push(a.winrate);
        for c in &a.candidates {
            self.scores.push(c.score);
            self.winrates.push(c.winrate);
            self.amounts.push(c.loss);
        }
    }
}

/// What a text is checked against.
pub struct Known<'a> {
    pub position: &'a Position,
    /// Points from the facts, a tool result, the game or the question, as GTP text in capitals.
    pub allowed: &'a HashSet<String>,
    pub numbers: &'a Numbers,
    /// The side the person plays, for "your stones".
    pub you: Option<Color>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Checked {
    /// The text that stands, with its points as [[S14]].
    pub text: String,
    /// Sentences taken out.
    pub removed: u32,
    /// The points it names, in order, each once.
    pub points: Vec<String>,
}

/// Checks a finished answer.
pub fn check(text: &str, known: &Known) -> Checked {
    run(text, known)
}

/// Checks an answer that is still arriving. The last word is held back until it is whole, because
/// "S1" may become "S14" and "3" may become "3.7".
pub fn check_partial(text: &str, known: &Known) -> Checked {
    let whole = text.trim_end_matches(|c: char| !c.is_whitespace());
    run(whole, known)
}

/// Stands for the model's own mark while the brackets of the points are taken off.
const GENERAL: char = '\u{e000}';

/// "Advice. [[model]]" marks the sentence before it as general advice. The mark goes inside that
/// sentence, so that both stay or both go.
fn tuck_marks(text: &str) -> String {
    let text = text.replace(GENERAL, "").replace("[[model]]", &GENERAL.to_string()).replace("[[", "").replace("]]", "");
    let mut out = String::with_capacity(text.len());
    for (i, part) in text.split(GENERAL).enumerate() {
        if i > 0 {
            let said = out.trim_end_matches([' ', '\t']).len();
            let end = out[..said].trim_end_matches(['.', '!', '?']).len();
            if end < said {
                out.truncate(said);
                out.insert(end, GENERAL);
            } else {
                out.push(GENERAL);
            }
        }
        out.push_str(part);
    }
    out
}

fn untuck_marks(text: &str) -> String {
    let mut parts = text.split(GENERAL);
    let mut out = parts.next().unwrap_or("").to_string();
    for part in parts {
        let end = part.len() - part.trim_start_matches(['.', '!', '?']).len();
        out.push_str(&part[..end]);
        out.push_str(if end > 0 || out.is_empty() || out.ends_with(char::is_whitespace) { "" } else { " " });
        out.push_str(if end > 0 { " [[model]]" } else { "[[model]]" });
        out.push_str(&part[end..]);
    }
    out
}

fn run(text: &str, known: &Known) -> Checked {
    let plain = tuck_marks(text);
    let mut out = Checked::default();
    for line in plain.split_inclusive('\n') {
        let start = bullet(line);
        let mut kept = String::new();
        let mut dropped = false;
        for sentence in sentences(&line[start..]) {
            let words = words(sentence);
            let points = named_points(sentence, &words, known.position.size());
            if sound(sentence, &words, &points, known) {
                kept.push_str(&marked(sentence, &points, &mut out.points));
            } else {
                out.removed += 1;
                dropped = true;
            }
        }
        if dropped && kept.trim().is_empty() {
            continue;
        }
        out.text.push_str(&line[..start]);
        if dropped && line.ends_with('\n') && !kept.ends_with('\n') {
            kept.truncate(kept.trim_end().len());
            kept.push('\n');
        }
        out.text.push_str(&kept);
    }
    if out.removed > 0 {
        out.text.truncate(out.text.trim_end().len());
    }
    out.text = untuck_marks(&out.text);
    out
}

// --- Sentences and words ---------------------------------------------------------------------

/// The length of a list mark or heading at the start of a line: "- ", "1. ", "## ".
fn bullet(line: &str) -> usize {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    let mark = rest.find(' ').unwrap_or(0);
    let sign = &rest[..mark];
    let list = matches!(sign, "-" | "*" | "+" | "•" | ">") || !sign.is_empty() && sign.chars().all(|c| c == '#');
    let numbered = sign.strip_suffix(['.', ')']).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    if list || numbered { indent + mark + 1 } else { indent }
}

const SHORTENED: [&str; 7] = ["e.g.", "i.e.", "vs.", "etc.", "approx.", "cf.", "no."];

/// Splits after ".", "!" or "?" and the space that follows. The pieces join up to the whole again.
fn sentences(line: &str) -> Vec<&str> {
    let mut found = vec![];
    let mut start = 0;
    let mut chars = line.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        if !matches!(c, '.' | '!' | '?' | '…') {
            continue;
        }
        while chars.next_if(|(_, c)| matches!(c, '.' | '!' | '?' | '"' | '\'' | ')' | '”' | '’' | '*' | '_')).is_some() {}
        let end = chars.peek().map_or(line.len(), |(j, _)| *j);
        if !line[end..].starts_with(char::is_whitespace) {
            continue;
        }
        let next = line[end..].trim_start();
        let last = line[start..end].rsplit(char::is_whitespace).next().unwrap_or("").trim_start_matches('(').to_lowercase();
        if c == '.' && (next.starts_with(char::is_lowercase) || SHORTENED.contains(&last.as_str())) {
            continue;
        }
        while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
        let end = chars.peek().map_or(line.len(), |(j, _)| *j);
        found.push(&line[start..end]);
        start = end;
    }
    if start < line.len() {
        found.push(&line[start..]);
    }
    found
}

struct Word {
    start: usize,
    end: usize,
    /// Lower case, without "'s".
    text: String,
}

fn words(s: &str) -> Vec<Word> {
    let mut found: Vec<Word> = vec![];
    let mut chars = s.char_indices().peekable();
    while let Some(&(start, c)) = chars.peek() {
        if !c.is_alphanumeric() {
            chars.next();
            continue;
        }
        let mut end = start;
        let mut last = c;
        while let Some(&(i, c)) = chars.peek() {
            let after = s[i + c.len_utf8()..].chars().next();
            let inside = matches!(c, '\'' | '’') && last.is_alphanumeric() && after.is_some_and(char::is_alphabetic)
                || c == '.' && last.is_ascii_digit() && after.is_some_and(|a| a.is_ascii_digit());
            if !c.is_alphanumeric() && !inside {
                break;
            }
            last = c;
            end = i + c.len_utf8();
            chars.next();
        }
        let text = s[start..end].to_lowercase().replace('’', "'");
        let text = text.strip_suffix("'s").unwrap_or(&text).to_string();
        found.push(Word { start, end, text });
    }
    found
}

// --- Points ----------------------------------------------------------------------------------

struct Named {
    word: usize,
    text: String,
    /// None when it is not a point of this board.
    at: Option<Point>,
}

/// What stands next to a letter and a number that is not a point: "A1 steak", "B12 vitamin", "A4 paper".
const NOT_POINTS_AFTER: [&str; 16] = [
    "steak", "sauce", "paper", "size", "sheet", "vitamin", "vitamins", "visa", "level", "road", "motorway", "highway", "battery", "class", "engine", "flu",
];
const NOT_POINTS_BEFORE: [&str; 8] = ["vitamin", "vitamins", "level", "route", "highway", "class", "size", "room"];

fn named_points(s: &str, words: &[Word], size: u8) -> Vec<Named> {
    let mut found = vec![];
    for (i, w) in words.iter().enumerate() {
        let raw = &s[w.start..w.end];
        let raw = raw.split(['\'', '’']).next().unwrap_or(raw);
        let bytes = raw.as_bytes();
        if !(2..=3).contains(&bytes.len()) || !bytes[0].is_ascii_alphabetic() || !bytes[1..].iter().all(u8::is_ascii_digit) {
            continue;
        }
        let before = s[..w.start].chars().next_back();
        if matches!(before, Some('+' | '#' | '$' | '/')) && !(before == Some('/') && i > 0 && found.last().is_some_and(|n: &Named| n.word == i - 1)) {
            continue;
        }
        let near = |j: Option<usize>, list: &[&str]| j.and_then(|j| words.get(j)).is_some_and(|w| list.contains(&w.text.as_str()));
        if near(Some(i + 1), &NOT_POINTS_AFTER) || near(i.checked_sub(1), &NOT_POINTS_BEFORE) {
            continue;
        }
        let at = Point::from_gtp(raw, size);
        // "x2" or "v2" in small letters is hardly ever meant as a point.
        if at.is_none() && bytes[0].is_ascii_lowercase() {
            continue;
        }
        found.push(Named { word: i, text: raw.to_ascii_uppercase(), at });
    }
    found
}

fn marked(s: &str, points: &[Named], all: &mut Vec<String>) -> String {
    let words = words(s);
    let mut out = String::with_capacity(s.len() + points.len() * 4);
    let mut from = 0;
    for p in points {
        let start = words[p.word].start;
        out.push_str(&s[from..start]);
        out.push_str(&format!("[[{}]]", p.text));
        from = start + p.text.len();
        if !all.contains(&p.text) {
            all.push(p.text.clone());
        }
    }
    out.push_str(&s[from..]);
    out
}

// --- Claims ----------------------------------------------------------------------------------

fn sound(s: &str, words: &[Word], points: &[Named], known: &Known) -> bool {
    let text = Sentence { s, words, points };
    points.iter().all(|p| p.at.is_some() && known.allowed.contains(&p.text))
        && stones_are_right(&text, known)
        && lead_is_right(&text, known)
        && numbers_are_right(&text, known)
}

/// The sentence speaks of another position than the one on the board, or denies something.
const ELSEWHERE: [&str; 34] = [
    "if", "after", "once", "would", "when", "whenever", "then", "could", "will", "suppose", "imagine", "until", "unless", "was", "were", "had", "before",
    "captured", "taken", "no", "not", "never", "without", "isn't", "aren't", "doesn't", "don't", "wasn't", "weren't", "later", "earlier", "next", "threatens",
    "wants",
];
/// The sentence states nothing: it supposes, or it denies.
const SUPPOSED: [&str; 24] = [
    "if", "would", "when", "whenever", "could", "will", "suppose", "imagine", "until", "unless", "might", "may", "whether", "no", "not", "never", "without",
    "isn't", "aren't", "doesn't", "don't", "hasn't", "haven't", "didn't",
];
const EMPTY: [&str; 4] = ["empty", "vacant", "unoccupied", "playable"];
const FILLERS: [&str; 10] = ["still", "also", "now", "a", "an", "the", "currently", "already", "only", "just"];

struct Sentence<'a> {
    s: &'a str,
    words: &'a [Word],
    points: &'a [Named],
}

impl Sentence<'_> {
    fn is(&self, i: usize, list: &[&str]) -> bool {
        self.words.get(i).is_some_and(|w| list.contains(&w.text.as_str()))
    }

    fn has(&self, list: &[&str]) -> bool {
        self.words.iter().any(|w| list.contains(&w.text.as_str()))
    }

    fn skip(&self, mut i: usize, list: &[&str]) -> usize {
        while self.is(i, list) {
            i += 1;
        }
        i
    }

    /// What stands between word `i` and the next.
    fn gap(&self, i: usize) -> &str {
        match (self.words.get(i), self.words.get(i + 1)) {
            (Some(a), Some(b)) => &self.s[a.end..b.start],
            (Some(a), None) => &self.s[a.end..],
            _ => "",
        }
    }

    /// Nothing that belongs to word `i` follows it.
    fn ends(&self, i: usize) -> bool {
        i + 1 >= self.words.len() || self.gap(i).contains([',', ';', ':', '(', ')', '—', '–']) || self.is(i + 1, &["but", "while", "whereas", "although", "though", "because", "so", "and"])
    }

    /// The first word of the part of the sentence that word `i` is in.
    fn clause(&self, i: usize) -> usize {
        (0..i).rev().find(|&j| self.gap(j).contains([',', ';', ':', '(', ')', '—', '–']) || self.is(j, &["but", "while", "whereas", "although", "though", "because", "so"])).map_or(0, |j| j + 1)
    }

    fn named(&self, i: usize) -> Option<&Named> {
        self.points.iter().find(|p| p.word == i)
    }

    /// "R16", "R16 and S15", "R16, S15 and T14": the points from word `i` on, and the word after them.
    fn list(&self, mut i: usize) -> (Vec<&Named>, usize) {
        let mut list = vec![];
        loop {
            match self.named(i) {
                Some(p) => list.push(p),
                None if !list.is_empty() && self.is(i, &["and", "or"]) && self.named(i + 1).is_some() => {}
                None => return (list, i),
            }
            i += 1;
            // A full stop or a dash between two points ends the list.
            if i < self.words.len() && !self.gap(i - 1).chars().all(|c| matches!(c, ' ' | ',' | '/' | '&')) {
                return (list, i);
            }
        }
    }

    /// "Black", "your", "your opponent"; `possessive` when something of theirs is meant.
    fn side(&self, i: usize, you: Option<Color>) -> Option<Side> {
        let color = match self.words.get(i)?.text.as_str() {
            "black" => Color::Black,
            "white" => Color::White,
            "you" | "your" | "yours" => you?,
            "opponent" => you?.other(),
            _ => return None,
        };
        let w = &self.words[i];
        let possessive = w.text == "your" || self.s[w.start..w.end].ends_with(['s', 'S']) && !w.text.ends_with('s');
        Some(Side { color, possessive })
    }

    /// The number that starts at word `i`, and its last word: "9", "thirty", "thirty-five", "two hundred".
    fn number(&self, i: usize) -> Option<(f64, usize)> {
        let value = read_number(&self.words.get(i)?.text)?;
        let spelled = |j: usize| self.words.get(j).filter(|w| !w.text.starts_with(|c: char| c.is_ascii_digit())).and_then(|w| read_number(&w.text));
        let joined = matches!(self.gap(i), "-" | " ");
        match (spelled(i), spelled(i + 1)) {
            (Some(tens), Some(ones)) if joined && (20.0..100.0).contains(&tens) && ones < 10.0 => Some((tens + ones, i + 1)),
            (_, Some(100.0)) if joined && value < 100.0 => Some((value * 100.0, i + 1)),
            _ => Some((value, i)),
        }
    }
}

#[derive(Clone, Copy)]
struct Side {
    color: Color,
    possessive: bool,
}

fn stones_are_right(t: &Sentence, known: &Known) -> bool {
    let stone = |p: &Named| p.at.and_then(|at| known.position.at(at));
    let liberties = |p: &Named| p.at.and_then(|at| known.position.chain(at)).map(|c| c.liberties.len());
    let elsewhere = t.has(&ELSEWHERE);
    let supposed = t.has(&SUPPOSED);
    for i in 0..t.words.len() {
        if t.is(i, &["empty", "vacant", "unoccupied"]) && !elsewhere {
            let j = t.skip(i + 1, &["point", "points", "intersection", "spot", "spots", "space", "at", "on"]);
            if t.list(j).0.iter().any(|p| stone(p).is_some()) {
                return false;
            }
        }
        // "R14 is ...", "Q15 and R14 are ...": what the points themselves are said to be.
        let starts = t.named(i).is_some() && !(i > 0 && (t.named(i - 1).is_some() || t.is(i - 1, &["and", "or"]) && i > 1 && t.named(i - 2).is_some()));
        if starts && !elsewhere {
            let (list, after) = t.list(i);
            let whole = |p: &&&Named| stone(p).is_some();
            let verb = t.is(after, &["is", "are", "remains", "remain", "stays", "stay", "looks"]);
            let j = if verb { t.skip(after + 1, &FILLERS) } else { after };
            if verb {
                let open = t.is(j, &EMPTY) || t.is(j, &["free", "open", "available"]) && (t.ends(j) || t.is(j + 1, &["for", "point", "now"]));
                if open && list.iter().any(|p| stone(p).is_some()) {
                    return false;
                }
                if let Some(side) = t.side(j, None)
                    && !side.possessive
                    && (t.is(j + 1, &["stone", "stones"]) || t.ends(j))
                    && list.iter().any(|p| stone(p) != Some(side.color))
                {
                    return false;
                }
            }
            if t.is(j, &["in"]) && t.is(j + 1, &["atari"]) && !t.has(&["put", "puts", "putting"]) && list.iter().any(|p| liberties(p) != Some(1)) {
                return false;
            }
            if t.is(after, &["has", "have", "with"])
                && let k = t.skip(after + 1, &["only", "just", "exactly", "now", "still"])
                && let Some((count, last)) = t.number(k)
                && t.is(last + 1, &["liberty", "liberties"])
                && list.iter().any(|p| liberties(p) != Some(count as usize))
            {
                return false;
            }
            // Stones of two colours are never one group, and an empty point is part of none.
            let to = if verb && t.is(j, &["connected", "joined", "linked"]) && t.is(j + 1, &["to", "with"]) { t.list(t.skip(j + 2, &["the", "stone", "stones", "at"])).0 } else { vec![] };
            if verb && t.is(j, &["connected", "joined", "linked"]) {
                let all: Vec<_> = list.iter().chain(&to).collect();
                if all.len() > 1 && !(all.iter().all(whole) && all.iter().all(|p| stone(p) == stone(all[0]))) {
                    return false;
                }
            }
        }
        // "you can play S14": a stone may only go on an empty point.
        let asked = t.is(i, &["play"]) && (i == 0 || t.is(i - 1, &["can", "should", "must", "may", "might"]));
        if asked && !elsewhere {
            let j = t.skip(i + 1, &["at", "on"]);
            if t.named(j).is_some_and(|p| stone(p).is_some()) {
                return false;
            }
        }
        // "Playing S14 made it solid" speaks of the move that was played, "playing S14 now" can't.
        if t.is(i, &["playing"]) && !t.has(&["not", "don't", "again"]) {
            let (list, after) = t.list(t.skip(i + 1, &["at", "on"]));
            let ahead = ["now", "next", "will", "would", "can", "could", "saves", "connects", "joins", "captures", "cuts", "kills", "wins", "takes", "lets", "keeps"];
            if t.is(after, &ahead) && list.iter().any(|p| stone(p).is_some()) {
                return false;
            }
        }
        let Some(side) = t.side(i, known.you) else { continue };
        // "White captured S14", "you played Q15"
        let j = t.skip(i + 1, &["has", "have", "just", "already", "then", "now", "also"]);
        if !side.possessive && !supposed && t.is(j, &["captured", "captures", "took", "takes"]) {
            let own = |i: usize| t.side(i, known.you).is_some();
            let mut k = j + 1;
            while t.is(k, &["the", "stone", "stones", "group", "at", "on"]) || own(k) || t.number(k).is_some() {
                k += 1;
            }
            if t.list(k).0.iter().any(|p| stone(p) == Some(side.color.other())) {
                return false;
            }
        }
        if !side.possessive && !elsewhere && t.is(j, &["played"]) && t.list(t.skip(j + 1, &["at", "on"])).0.iter().any(|p| stone(p) != Some(side.color)) {
            return false;
        }
        // "White's two stones at Q15 and R15", "White has stones at Q15", "the white stones R14 and R13".
        if !elsewhere {
            let mut j = i + 1;
            while t.is(j, &["has", "have", "single", "lone", "weak", "strong", "last", "corner", "cutting", "key", "big", "small", "solid", "a", "the"]) || t.number(j).is_some() {
                j += 1;
            }
            if t.is(j, &["stone", "stones", "group", "chain"]) {
                let k = t.skip(j + 1, &["at", "on"]);
                let around = t.is(k, &["around"]);
                let wrong = |p: &&Named| if around { stone(p) == Some(side.color.other()) } else { stone(p) != Some(side.color) };
                if t.list(k + around as usize).0.iter().any(wrong) {
                    return false;
                }
            }
        }
    }
    true
}

// --- Who leads -------------------------------------------------------------------------------

struct Lead {
    word: usize,
    color: Color,
    /// 1 when they are said to be ahead, -1 behind.
    sign: f64,
}

/// "White is winning", "you are 3.7 points behind", "a 13-point lead for White".
fn leads(t: &Sentence, you: Option<Color>) -> Vec<Lead> {
    const OWNS: [&str; 24] = [
        "has", "have", "holds", "hold", "keeps", "keep", "is", "with", "of", "in", "small", "big", "clear", "large", "slight", "huge", "comfortable", "solid",
        "narrow", "safe", "good", "point", "points", "opponent",
    ];
    let mut found = vec![];
    for k in 0..t.words.len() {
        let more = t.is(k + 1, &["by", "now", "here", "overall", "clearly", "easily", "slightly", "at", "on", "in"]);
        let game = t.is(k + 1, &["this", "the"]) && t.is(k + 2, &["game"]);
        let after_points = k > 0 && t.is(k - 1, &["point", "points", "well", "slightly", "clearly", "far"]);
        let sign = match t.words[k].text.as_str() {
            "ahead" if t.ends(k) || more || after_points || t.is(k + 1, &["of"]) && t.side(k + 2, you).is_some() => 1.0,
            "behind" if t.ends(k) || more || after_points => -1.0,
            "winning" if t.ends(k) || more || game => 1.0,
            "losing" if t.ends(k) || more || game => -1.0,
            "lead" | "leads" | "leading" if !t.is(k + 1, &["to", "into"]) => 1.0,
            "trail" | "trails" | "trailing" => -1.0,
            _ => continue,
        };
        // "look ahead", and ahead in a race to capture.
        if k > 0 && t.is(k - 1, &["look", "plan", "think", "read", "go", "moves", "move", "straight"]) || t.has(&["race", "liberties", "fight"]) {
            continue;
        }
        let owner = if t.is(k + 1, &["for"]) { t.side(k + 2, you).map(|s| (k, s)) } else { None };
        let owner = owner.or_else(|| (t.clause(k)..k).rev().find_map(|j| t.side(j, you).map(|s| (j, s))));
        let Some((j, side)) = owner else { continue };
        let owns = |i: usize| t.is(i, &OWNS) || t.is(i, &FILLERS) || t.is(i, &HEDGES) || t.number(i).is_some();
        // "White cuts the lead": the lead is somebody else's.
        if (t.is(k, &["lead"]) || side.possessive) && !(j + 1..k).all(owns) {
            continue;
        }
        found.push(Lead { word: k, color: side.color, sign });
    }
    found
}

fn lead_is_right(t: &Sentence, known: &Known) -> bool {
    if t.has(&SUPPOSED) || t.s.contains(['?', GENERAL]) {
        return true;
    }
    leads(t, known.you).iter().all(|lead| {
        let sign = lead.sign * lead.color.sign();
        known.numbers.scores.iter().any(|s| s * sign > 0.0) || known.numbers.winrates.iter().any(|w| (w - 0.5) * sign > 0.0)
    })
}

// --- Numbers ---------------------------------------------------------------------------------

/// Words that make a bare number of points a claim about the score.
const SCORE_WORDS: [&str; 43] = [
    "worth", "lose", "loses", "lost", "losing", "cost", "costs", "gain", "gains", "gained", "ahead", "behind", "lead", "leads", "leading", "win", "wins", "won",
    "winning", "score", "swing", "better", "worse", "territory", "profit", "loss", "drop", "drops", "dropped", "gap", "difference", "komi", "about", "around",
    "roughly", "estimate", "mistake", "blunder", "error", "slip", "advantage", "edge", "margin",
];
const LOSS_WORDS: [&str; 8] = ["lose", "loses", "lost", "cost", "costs", "loss", "mistake", "blunder"];
const LEAD_WORDS: [&str; 10] = ["ahead", "lead", "leads", "leading", "winning", "wins", "won", "behind", "trails", "losing"];
const HEDGES: [&str; 11] = ["about", "around", "roughly", "approximately", "nearly", "almost", "over", "under", "some", "than", "least"];
const CHANCE_WORDS: [&str; 16] = [
    "win", "wins", "winning", "losing", "winrate", "chance", "chances", "probability", "odds", "likely", "katago", "engine", "black", "white", "you", "your",
];

/// Whose chance the percentage at word `i` is, when the sentence says so.
fn chance_of(t: &Sentence, i: usize, you: Option<Color>) -> Option<Color> {
    let j = t.skip(i + 1, &["percent", "per", "cent", "chance", "chances", "of", "winning", "win", "to", "losing"]);
    let named = if t.is(j, &["for", "that"]) { t.side(j + 1, you) } else { None };
    // "White's last move left 76%" does not say whose chance it is.
    let before = || (t.clause(i)..i).rev().find_map(|j| t.side(j, you).map(|s| (j, s))).filter(|(j, s)| !s.possessive || t.is(j + 1, &["chance", "chances", "winning", "win", "winrate", "odds", "probability"]));
    let color = named.or_else(|| before().map(|b| b.1))?.color;
    Some(if t.is(i + 1, &["chance"]) && t.is(i + 3, &["losing", "defeat"]) { color.other() } else { color })
}

fn numbers_are_right(t: &Sentence, known: &Known) -> bool {
    let komi = known.position.komi();
    let score = |v: f64, slack: f64| known.numbers.scores.iter().any(|f| (f - v).abs() <= slack);
    let amount = |v: f64, slack: f64| known.numbers.amounts.iter().chain([&komi]).any(|f| (f.abs() - v).abs() <= slack);
    let scoring = t.has(&SCORE_WORDS);
    let leads = leads(t, known.you);
    let mut next = 0;
    while next < t.words.len() {
        let i = next;
        next += 1;
        let Some((value, last)) = t.number(i) else { continue };
        next = last + 1;
        let w = &t.words[i];
        let digits = w.text.starts_with(|c: char| c.is_ascii_digit());
        let decimals = w.text.split_once('.').map_or(0, |(_, d)| d.len() as i32);
        let hedged = i > 0 && t.is(i - 1, &HEDGES);
        let exact = 0.5 * 10f64.powi(-decimals) + 1e-6;
        // "B+3.7"
        if i > 0 && t.gap(i - 1) == "+" && t.is(i - 1, &["b", "w", "black", "white"]) {
            let sign = if t.words[i - 1].text.starts_with('b') { 1.0 } else { -1.0 };
            if !score(sign * value, exact) {
                return false;
            }
            continue;
        }
        // "79%", "79 percent"
        if t.gap(last).trim_start().starts_with('%') || t.is(last + 1, &["percent"]) || t.is(last + 1, &["per"]) && t.is(last + 2, &["cent"]) {
            let slack = if hedged { 0.03 } else { exact / 100.0 };
            let side = chance_of(t, last, known.you);
            let fits = |f: &f64| {
                let black = (f - value / 100.0).abs() <= slack;
                let white = (1.0 - f - value / 100.0).abs() <= slack;
                match side { Some(Color::Black) => black, Some(Color::White) => white, None => black || white }
            };
            if t.has(&CHANCE_WORDS) && !known.numbers.winrates.iter().any(fits) {
                return false;
            }
            continue;
        }
        let slack = if hedged { exact.max(1.0) } else { exact };
        let unit = t.is(last + 1, &["point", "points", "pts", "moku"]) && matches!(t.gap(last).trim(), "" | "-");
        // "a two-point jump" is a shape.
        if unit && t.is(last + 2, &["jump", "jumps", "extension", "extensions", "skip", "pincer", "gap", "space"]) {
            continue;
        }
        // "Black leads by 3.7", "ahead by about 4"
        let by = i > 0 && (t.is(i - 1, &["by"]) || hedged && i > 1 && t.is(i - 2, &["by"])) && t.has(&LEAD_WORDS);
        let komi_named = t.is(last + 1, &["komi"]) || i > 1 && t.is(i - 1, &["of"]) && t.is(i - 2, &["komi"]);
        if !unit && !by && !komi_named && !counts(t, i, last) {
            continue;
        }
        // "3-3 point", "4-4 points": a place, not a number. "2-3 points" is a range.
        if unit && !by && i > 0 && t.gap(i - 1) == "-" && let Some(low) = read_number(&t.words[i - 1].text) {
            let place = (3.0..=5.0).contains(&low) && (3.0..=5.0).contains(&value);
            let within = |f: &f64| (low - 0.5..=value + 0.5).contains(&f.abs());
            if !place && scoring && !known.numbers.amounts.iter().chain(&known.numbers.scores).any(within) {
                return false;
            }
            continue;
        }
        // The lead this number measures: "ahead by 4", "4 points ahead", "a lead of 4 points".
        let between = |from: usize, to: usize, list: &[&str]| (from..to).all(|j| t.is(j, list) || t.is(j, &HEDGES) || t.is(j, &FILLERS));
        let measured = leads.iter().find(|l| {
            if l.word < i { between(l.word + 1, i, &["by", "of", "is", "with"]) } else { between(last + 1, l.word, &["point", "points", "pts", "clear", "small", "big", "comfortable"]) }
        });
        if let Some(lead) = measured {
            if !score(lead.sign * lead.color.sign() * value, slack) {
                return false;
            }
            continue;
        }
        if unit && !by {
            // "two points apart", "3 points where White can cut": points of the board.
            let places = t.is(last + 2, &["apart", "away", "where", "that", "on", "next", "between", "left", "right"]) || t.gap(last + 1).trim_start().starts_with(':');
            let small = !digits && value <= 10.0;
            if !scoring && decimals == 0 && (small || places) || places && !t.has(&["worth", "ahead", "behind", "leads", "lead"]) {
                continue;
            }
            // "worth more than one point here or there": a way of speaking, about no move of this game.
            let about_the_game = !t.points.is_empty() || t.has(&["this", "that", "it"]) && !t.has(&["than"]) || (0..t.words.len()).any(|j| t.side(j, known.you).is_some());
            let general = t.s.contains(GENERAL) && value <= 10.0 || value <= 2.0 && !t.has(&["for"]);
            if small && general && !t.has(&LOSS_WORDS) && (!about_the_game || t.is(last + 2, &["better"]) && t.is(last + 3, &["known"])) {
                continue;
            }
        }
        if !(score(value, slack) || score(-value, slack) || amount(value, slack)) {
            return false;
        }
    }
    true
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Rules;

    /// Main mockup, move 99: Black S15, S14, R14, R13, R17, Q16; White Q15, R15, Q14, Q13, R12.
    fn position() -> Position {
        let mut p = Position::new(19, Rules::Japanese, 6.5).unwrap();
        for (stones, color) in [("S15 S14 R14 R13 R17 Q16", Color::Black), ("Q15 R15 Q14 Q13 R12", Color::White)] {
            for s in stones.split(' ') {
                p.set_up(Point::from_gtp(s, 19).unwrap(), Some(color)).unwrap();
            }
        }
        p
    }

    fn with<T>(run: impl Fn(&Known) -> T) -> T {
        let position = position();
        let allowed = ["S15", "S14", "R14", "R13", "R17", "Q16", "Q15", "R15", "R16", "R12", "C3"].map(String::from).into();
        let numbers = Numbers { scores: vec![12.9, 3.7], amounts: vec![9.2], winrates: vec![0.764] };
        run(&Known { position: &position, allowed: &allowed, numbers: &numbers, you: Some(Color::Black) })
    }

    fn kept(text: &str) -> bool {
        with(|k| check(text, k)).removed == 0
    }

    #[test]
    fn a_true_answer_passes_whole_with_its_points_marked() {
        let text = "It is solid inside, but its only way out to R17 runs through the empty point R16. White has stones at Q15 and R15, so one move closes the door.\n\n- You lost about 9 points: from B+12.9 to **B+3.7**.\n- Black's chance is 76%.";
        let c = with(|k| check(text, k));
        assert_eq!(c.removed, 0);
        assert!(c.text.contains("out to [[R17]] runs through the empty point [[R16]]. White has stones at [[Q15]] and [[R15]], so"));
        assert_eq!(c.text.replace("[[", "").replace("]]", ""), text);
        assert_eq!(c.points, ["R17", "R16", "Q15", "R15"]);
        assert_eq!(with(|k| check(&c.text, k)), c, "marks that are already there change nothing");
    }

    #[test]
    fn the_mark_for_general_advice_stays_with_its_sentence() {
        let text = "Look at R16. Cuts come before big points. [[model]] That is all.\n\nCount first! [[model]]";
        let c = with(|k| check(text, k));
        assert_eq!((c.removed, c.text.as_str()), (0, "Look at [[R16]]. Cuts come before big points. [[model]] That is all.\n\nCount first! [[model]]"));
        assert_eq!(with(|k| check(&c.text, k)), c);
        let c = with(|k| check("Look at R16. K10 is always big. [[model]] That is all.", k));
        assert_eq!((c.removed, c.text.as_str()), (1, "Look at [[R16]]. That is all."));
    }

    #[test]
    fn only_the_false_sentence_goes() {
        let c = with(|k| check("Look at R16 first. Then K10 is big. It joins your stones.\n1. Play D4.\n2. Keep R16 in mind.", k));
        assert_eq!(c.text, "Look at [[R16]] first. It joins your stones.\n2. Keep [[R16]] in mind.");
        assert_eq!(c.removed, 2);
    }

    #[test]
    fn false_claims_are_found() {
        for text in [
            "The point T25 is open.",
            "Try I5 next.",
            "The empty point R15 is the key.",
            "S14 is still empty.",
            "You can play at Q15 now.",
            "White has stones at Q15 and R14.",
            "Your stones at R15 are weak.",
            "R17 is a white stone.",
            "White's stone at R16 is weak.",
            "That costs 12 points.",
            "It is worth nine points for White but five points for Black.",
            "White is ahead by 3.7 points.",
            "The score is W+3.7.",
            "Black wins 55% of the time.",
            "KataGo gives 76% for White.",
            "Black leads by 5.",
            "You are behind by 3.7 points.",
            "You are 3.7 points behind.",
            "Your opponent leads by 3.7 points.",
            "Your opponent is 13 points ahead.",
            "White is winning.",
            "You are losing this game.",
            "White has a 13-point lead.",
            "You have a 24% chance of winning.",
            "White wins 76% of the time.",
            "That was a 30-point loss.",
            "That was a 30-point mistake.",
            "Points lost: 40.",
            "A loss of 40, no less.",
            "The move cost thirty points.",
            "It cost you twenty points.",
            "It cost you thirty-five.",
            "S14 is in atari.",
            "S14 has two liberties.",
            "R14 is white.",
            "The stones at Q15 and R14 are white.",
            "The two white stones R14 and R13 are cut off.",
            "White's group around R14 is weak.",
            "R14 is free.",
            "The point R14 is open.",
            "White captured S14.",
            "R12 is connected to R14.",
            "You played Q15.",
            "Playing R14 now saves your group.",
        ] {
            assert!(!kept(text), "{text}");
        }
    }

    #[test]
    fn ordinary_prose_is_left_alone() {
        for text in [
            "Put A1 steak on it, or A4 paper.",
            "The 3-3 point and the 4-4 point are both fine on 19x19 and 9x9.",
            "A 12 kyu player at move 99 thinks of two points: life and links.",
            "There are 3 points where White can cut.",
            "In 90% of games this is enough, e.g. in yours.",
            "If White plays R16, the White stone at R16 cuts you off.",
            "You played S14, and playing S14 made the group solid.",
            "Don't play S14 again.",
            "With 6.5 komi that is close.",
            "KataGo b18c384nbt looked at 40 visits.",
            "White is behind by 3.7 points.",
            "The score moved from about 13 points to about 4.",
            "There is no White stone at R16 yet.",
            "You are 3.7 points ahead, and your chance of winning is 76%.",
            "Your opponent has a 24% chance and is behind.",
            "White cuts the lead to 3.7 points.",
            "That was a 9-point loss. Points lost: 9.",
            "A two-point jump leads to a thin shape.",
            "Look ahead before you play, and stay ahead in the race.",
            "When you are behind, fight.",
            "S14 and S15 are black, and R14 is open to attack.",
            "Your stones at S14 and R14 are connected.",
            "White wants to play R16. If White captured S14, you would be behind.",
            "White's stones near S14 are strong.",
            "In the endgame each dame is worth nothing, or one point under Chinese rules.",
            "Make two eyes: that is worth more than one point here or there.",
            "This is one point better known as the vital point.",
            "A stone captured is worth two points. [[model]]",
        ] {
            let c = with(|k| check(text, k));
            let text = text.replace("[[", "").replace("]]", "");
            assert_eq!((c.removed, c.text.replace("[[", "").replace("]]", "")), (0, text));
        }
        let c = with(|k| check("Put A1 steak on it.", k));
        assert!(c.points.is_empty());
    }

    #[test]
    fn a_text_that_is_still_arriving_never_shows_half_a_point_or_number() {
        let text = "The way out is R16. You are ahead by 3.7 points. K10 is big. Think of R17.";
        let mut longest = 0;
        for (i, _) in text.char_indices() {
            let c = with(|k| check_partial(&text[..i], k));
            assert!(!c.text.contains("K10") && !c.text.contains("R1 ") && !c.text.ends_with("R1"), "{}", c.text);
            assert!(c.text.len() + 40 > longest, "the shown text jumped back: {}", c.text);
            longest = longest.max(c.text.len());
        }
        let c = with(|k| check(text, k));
        assert_eq!(c.text, "The way out is [[R16]]. You are ahead by 3.7 points. Think of [[R17]].");
    }
}
