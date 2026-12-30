//! Takes a text apart: sentences, words, the points it names, and the parts of a sentence with what
//! each part speaks of: the board now, an earlier one, or one that is only imagined.
use crate::board::{Point, Position};
use crate::types::Color;
use crate::words::read_number;

/// Stands for the model's own mark "[[model]]" while the brackets of the points are taken off.
pub const GENERAL: char = '\u{e000}';

// --- Sentences and words ---------------------------------------------------------------------

/// The length of a list mark or heading at the start of a line: "- ", "1. ", "## ".
pub fn bullet(line: &str) -> usize {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    let mark = rest.find(' ').unwrap_or(0);
    let sign = &rest[..mark];
    let list = matches!(sign, "-" | "*" | "+" | "•" | ">") || !sign.is_empty() && sign.chars().all(|c| c == '#');
    let numbered = sign.strip_suffix(['.', ')']).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    if list || numbered { indent + mark + 1 } else { indent }
}

/// Chinese and Japanese signs, which stand beside "R16" without a space.
pub fn is_cjk(c: char) -> bool {
    ('\u{2e80}'..='\u{9fff}').contains(&c) || ('\u{ac00}'..='\u{d7af}').contains(&c)
}

const SHORTENED: [&str; 7] = ["e.g.", "i.e.", "vs.", "etc.", "approx.", "cf.", "no."];

/// Splits after ".", "!" or "?" and the space that follows. The pieces join up to the whole again.
pub fn sentences(line: &str) -> Vec<&str> {
    let mut found = vec![];
    let mut start = 0;
    let mut chars = line.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        // Chinese and Japanese put no space after a sentence.
        if matches!(c, '。' | '！' | '？') {
            while chars.next_if(|(_, c)| matches!(c, '。' | '！' | '？' | '」' | '”') || *c == GENERAL || c.is_whitespace()).is_some() {}
            let end = chars.peek().map_or(line.len(), |(j, _)| *j);
            found.push(&line[start..end]);
            start = end;
            continue;
        }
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

/// A word as the claims read it. "You're" is two words, "can't" is "can" and "not".
pub struct Word {
    pub start: usize,
    pub end: usize,
    /// Lower case, without "'s".
    pub text: String,
    /// It had "'s", and that did not stand for "is".
    pub possessive: bool,
}

/// After these "'s" is short for "is" or "has": "it's", "White's ahead".
const SELDOM_OWN: [&str; 10] = ["it", "that", "there", "here", "what", "he", "she", "who", "where", "this"];
const AFTER_IS: [&str; 34] = [
    "ahead", "behind", "winning", "losing", "leading", "trailing", "in", "up", "down", "not", "now", "still", "already", "also", "clearly", "slightly", "far", "just",
    "well", "a", "an", "the", "got", "been", "lost", "taken", "captured", "about", "better", "worse", "going", "favoured", "favored", "currently",
];

pub fn words(s: &str) -> Vec<Word> {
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
            if !c.is_alphanumeric() && !inside || is_cjk(c) != is_cjk(last) {
                break;
            }
            last = c;
            end = i + c.len_utf8();
            chars.next();
        }
        // "White's ahead": the word before was no owner.
        let text = s[start..end].to_lowercase();
        if let Some(w) = found.last_mut().filter(|w| w.possessive && matches!(w.text.as_str(), "white" | "black" | "opponent") && AFTER_IS.contains(&text.as_str())) {
            w.possessive = false;
            let (from, to) = (w.start + w.text.len(), w.end);
            w.end = from;
            found.push(Word { start: from, end: to, text: "is".into(), possessive: false });
        }
        found.extend(parts(s, start, end));
    }
    found
}

/// The words that one written word stands for.
fn parts(s: &str, start: usize, end: usize) -> Vec<Word> {
    let raw = &s[start..end];
    let word = |start, end, text: &str, possessive| Word { start, end, text: text.to_lowercase(), possessive };
    if raw.eq_ignore_ascii_case("cannot") {
        return vec![word(start, start + 3, "can", false), word(start + 3, end, "not", false)];
    }
    let Some(at) = raw.rfind(['\'', '’']) else { return vec![word(start, end, raw, false)] };
    let base = &raw[..at];
    let ending = raw[at..].trim_start_matches(['\'', '’']).to_lowercase();
    let short = match ending.as_str() {
        "re" => "are",
        "ve" => "have",
        "ll" => "will",
        "d" => "would",
        "s" if SELDOM_OWN.iter().any(|w| base.eq_ignore_ascii_case(w)) => "is",
        "s" => return vec![word(start, end, base, true)],
        "t" if base.ends_with(['n', 'N']) => {
            let stem = match base.to_lowercase().as_str() { "can" => "can", "won" => "will", _ => &base[..at - 1] };
            return vec![word(start, start + at - 1, stem, false), word(start + at - 1, end, "not", false)];
        }
        _ => return vec![word(start, end, &raw.replace('’', "'"), false)],
    };
    vec![word(start, start + at, base, false), word(start + at, end, short, false)]
}

// --- Points ----------------------------------------------------------------------------------

pub struct Named {
    pub word: usize,
    pub text: String,
    /// None when it is not a point of this board.
    pub at: Option<Point>,
}

/// What stands next to a letter and a number that is not a point: "A1 steak", "B12 vitamin", "A4 paper".
const NOT_POINTS_AFTER: [&str; 16] = [
    "steak", "sauce", "paper", "size", "sheet", "vitamin", "vitamins", "visa", "level", "road", "motorway", "highway", "battery", "class", "engine", "flu",
];
const NOT_POINTS_BEFORE: [&str; 8] = ["vitamin", "vitamins", "level", "route", "highway", "class", "size", "room"];

pub fn named_points(s: &str, words: &[Word], size: u8) -> Vec<Named> {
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

// --- The parts of a sentence -----------------------------------------------------------------

pub const FILLERS: [&str; 16] =
    ["still", "also", "now", "a", "an", "the", "currently", "already", "only", "just", "so", "even", "clearly", "slightly", "probably", "all"];
pub const HEDGES: [&str; 12] = ["about", "around", "roughly", "approximately", "nearly", "almost", "over", "under", "some", "than", "least", "close"];
pub const BE: [&str; 16] =
    ["is", "are", "was", "were", "be", "been", "remains", "remain", "stays", "stay", "looks", "look", "seems", "seem", "stands", "stand"];
/// These begin another part of a sentence.
const JOINTS: [&str; 11] = ["but", "while", "whereas", "although", "though", "because", "so", "yet", "which", "since", "whose"];
/// From here on the sentence speaks of a board that is only imagined.
const IMAGINE: [&str; 13] =
    ["if", "unless", "suppose", "supposing", "imagine", "assuming", "when", "whenever", "until", "once", "otherwise", "whether", "say"];
/// The verb that follows is no statement of fact.
const PERHAPS: [&str; 14] =
    ["would", "could", "might", "may", "threatens", "threaten", "threatening", "wants", "want", "tries", "try", "needs", "need", "trying"];
const PAST: [&str; 9] = ["was", "were", "had", "before", "earlier", "previously", "led", "used", "originally"];
const NOT: [&str; 6] = ["not", "never", "no", "nobody", "neither", "nor"];

/// Words for a player that was spoken of before.
pub const THEY: [&str; 8] = ["they", "them", "he", "she", "him", "their", "his", "her"];

pub struct Sentence<'a> {
    pub s: &'a str,
    pub words: &'a [Word],
    pub points: &'a [Named],
    /// Who "you" is. While nobody knows, one of the two sides is tried here.
    you: Option<Color>,
    /// `you` is only tried.
    tried: bool,
    /// The sentence itself says who "you" is, from this word on: "if you are Black", "as White, you".
    told: Vec<(usize, Color)>,
    /// "They" speaks of a player, as in talk about the score, and not of stones.
    pub people: bool,
    /// The first word of each part.
    parts: Vec<usize>,
    /// For each part, whether an earlier one says "if White plays R16".
    given: Vec<bool>,
}

#[derive(Clone, Copy)]
pub struct Side {
    pub color: Color,
    /// Something of theirs is meant.
    pub possessive: bool,
}

impl<'a> Sentence<'a> {
    pub fn new(s: &'a str, words: &'a [Word], points: &'a [Named], position: &Position, you: Option<Color>, tried: bool) -> Self {
        let mut t = Self { s, words, points, you, tried, told: vec![], people: false, parts: vec![0], given: vec![false] };
        if tried { t.told = (0..words.len()).filter_map(|i| Some((i, t.tells(i)?))).collect() }
        let starts: Vec<usize> = (1..words.len()).filter(|&i| t.starts_part(i)).collect();
        t.parts.extend(starts);
        let mut given = vec![];
        for (n, &from) in t.parts.iter().enumerate() {
            // "If White plays R16, ... but now ...": what comes after "but" is about this board again.
            let back = t.is(from, &["but", "though", "although", "however", "yet"]) || from > 0 && t.gap(from - 1).contains(';');
            let before = n.checked_sub(1).is_some_and(|b| given[b] || t.imagines(t.parts[b], from, position));
            given.push(before && !back);
        }
        t.given = given;
        t
    }

    fn starts_part(&self, i: usize) -> bool {
        let gap = self.gap(i - 1);
        let listed = self.named(i - 1).is_some() && (self.named(i).is_some() || self.is(i, &["and", "or"]) && self.named(i + 1).is_some());
        if gap.contains([';', '(', ')', '—', '–']) || gap.contains(" - ") || gap.contains(':') && self.number(i).is_none() || gap.contains(',') && !listed {
            return true;
        }
        if self.is(i, &["and", "or"]) {
            let subject = self.side(i + 1).is_some_and(|s| !s.possessive) || self.named(i + 1).is_some() && self.named(i - 1).is_none();
            return subject || self.is(i + 1, &["it", "this", "that", "they", "now", "then", "there", "next", "so"]);
        }
        self.is(i, &JOINTS) && !(self.is(i, &["so"]) && self.is(i + 1, &["far", "much", "many"]))
    }

    /// Whether the words from `from` to `to` set up a board that is not there: "if ...", "White plays
    /// R16" with R16 still empty, "KataGo's line is C2".
    fn imagines(&self, from: usize, to: usize, position: &Position) -> bool {
        let empty = |i: usize| self.named(i).and_then(|p| p.at).is_some_and(|at| position.at(at).is_none());
        let open = (from..to).any(empty);
        (from..to).any(|i| {
            self.is(i, &IMAGINE) && !self.asks_who(i) && !(i > 0 && self.is(i - 1, &["at", "all"]))
                || self.is(i, &["after"]) && ((i..to).any(empty) || (i..to).any(|j| self.is(j, &["play", "plays", "captures", "takes"])))
                || open && (self.is(i, &["plays", "line", "sequence", "variation"]) || self.is(i, &["play", "playing"]) && (i == from || self.side(i - 1).is_some()))
        })
    }

    pub fn is(&self, i: usize, list: &[&str]) -> bool {
        self.words.get(i).is_some_and(|w| list.contains(&w.text.as_str()))
    }

    pub fn has(&self, list: &[&str]) -> bool {
        self.words.iter().any(|w| list.contains(&w.text.as_str()))
    }

    pub fn skip(&self, mut i: usize, list: &[&str]) -> usize {
        while self.is(i, list) {
            i += 1;
        }
        i
    }

    /// The word before `i` that is none of these, when it is in the same part.
    pub fn back(&self, i: usize, list: &[&str]) -> Option<usize> {
        (self.part(i).start..i).rev().find(|&j| !self.is(j, list))
    }

    /// What stands between word `i` and the next.
    pub fn gap(&self, i: usize) -> &str {
        match (self.words.get(i), self.words.get(i + 1)) {
            (Some(a), Some(b)) => &self.s[a.end..b.start],
            (Some(a), None) => &self.s[a.end..],
            _ => "",
        }
    }

    /// The words of the part that word `i` is in.
    pub fn part(&self, i: usize) -> std::ops::Range<usize> {
        let n = self.parts.partition_point(|&from| from <= i);
        self.parts[n - 1]..self.parts.get(n).copied().unwrap_or(self.words.len())
    }

    /// Whether one of these words is in the same part as word `i`.
    pub fn near(&self, i: usize, list: &[&str]) -> bool {
        self.part(i).any(|j| self.is(j, list))
    }

    /// Nothing that belongs to word `i` follows it.
    pub fn ends(&self, i: usize) -> bool {
        i + 1 >= self.part(i).end || self.is(i + 1, &["and", "or"])
    }

    /// What is said at word `i` is said of a board that is not there.
    pub fn supposed(&self, i: usize, position: &Position) -> bool {
        let part = self.part(i);
        let given = self.given[self.parts.partition_point(|&from| from <= i) - 1];
        let first = self.skip(part.start, &["and", "so", "then", "playing", "at", "a", "move", "now"]);
        let tried = self.named(first).filter(|p| p.word < i).and_then(|p| p.at).is_some_and(|at| position.at(at).is_none());
        let at_once = |j: usize| self.is(j, &["once"]) && j > 0 && self.is(j - 1, &["at"]);
        // "The empty point R16" is no move; "R16 puts S14 in atari" is.
        given
            || tried && !self.is(first + 1, &BE)
            || self.is(first + 1, &["was"]) && tried
            || part.clone().any(|j| (j < i && self.is(j, &PERHAPS)) || self.is(j, &IMAGINE) && !at_once(j) && !self.asks_who(j) && (j < i || !self.is(j, &["when", "say"])))
            || part.clone().any(|j| self.is(j, &["after"])) && self.imagines(part.start, part.end, position)
    }

    /// "Then", "after it": the sentence goes on from a move that an earlier one named.
    pub fn follows(&self, i: usize) -> bool {
        self.part(i).any(|j| self.is(j, &["then"]) || self.is(j, &["after"]) && self.is(j + 1, &["it", "these"]))
            || self.is(0, &["after"]) && self.is(1, &["it"])
    }

    pub fn past(&self, i: usize) -> bool {
        let numbered = (0..self.words.len()).any(|j| self.is(j, &["move"]) && self.number(j + 1).is_some());
        self.near(i, &PAST) || numbered
    }

    /// The part denies what is said at word `i`.
    pub fn denied(&self, i: usize) -> bool {
        // "Far from lost"
        i > 1 && self.is(i - 1, &["from"]) && self.is(i - 2, &["far"])
            || (self.part(i).start..i).any(|j| self.is(j, &NOT) && !self.is(j + 1, &["doubt", "question", "only", "wonder"]))
    }

    pub fn named(&self, i: usize) -> Option<&Named> {
        self.points.iter().find(|p| p.word == i)
    }

    /// "R16", "R16 and S15", "R16, S15 and T14": the points from word `i` on, and the word after them.
    pub fn list(&self, mut i: usize) -> (Vec<&Named>, usize) {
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

    /// "Black", "your", "your opponent".
    pub fn side(&self, i: usize) -> Option<Side> {
        let w = self.words.get(i)?;
        let color = match w.text.as_str() {
            "black" => Color::Black,
            "white" => Color::White,
            "your" if self.is(i + 1, &["opponent"]) => return None,
            "you" | "your" | "yours" => self.you_at(i)?,
            "opponent" => self.opponent(i)?,
            _ => return None,
        };
        Some(Side { color, possessive: w.possessive || matches!(w.text.as_str(), "your" | "yours") })
    }

    /// As `side`, and "they" for the opponent.
    pub fn person(&self, i: usize) -> Option<Side> {
        self.side(i).or_else(|| Some(Side { color: self.they(i).filter(|_| self.is(i, &THEY))?, possessive: self.is(i, &["their", "his", "her"]) }))
    }

    // --- Who is meant when nobody knows who "you" is ---

    /// Who "you" is at word `i`.
    pub fn you_at(&self, i: usize) -> Option<Color> {
        self.told.iter().rev().find(|(j, _)| *j <= i).or(self.told.first()).map(|(_, c)| *c).or(self.you)
    }

    /// Whether it is certain to whom a sentence such as "the game is lost" speaks.
    pub fn knows_you(&self) -> bool {
        !self.tried || !self.told.is_empty()
    }

    /// "If you are Black", "when you play White", "as Black, you": word `i` is the colour's.
    fn tells(&self, i: usize) -> Option<Color> {
        let color = match self.words[i].text.as_str() { "black" => Color::Black, "white" => Color::White, _ => return None };
        if self.words[i].possessive { return None }
        // "If you play White R16" and "as Black plays there" tell something else.
        let ends = i + 1 == self.words.len() || self.gap(i).trim_start().starts_with([',', '.', ')', ':', ';', '?', '!', '—', '–']) || self.is(i + 1, &["you", "your", "and", "then"]);
        if !ends { return None }
        let before = |i: usize, list: &[&str]| i > 0 && self.is(i - 1, list);
        if before(i, &["as"]) && self.has(&["you", "your"]) && !before(i - 1, &["same", "well", "far", "soon", "long"]) { return Some(color) }
        let from = (0..i).rev().find(|&j| !self.is(j, &["are", "play", "playing", "hold", "holding", "have", "take", "taking", "with", "as", "the"]))?;
        (from + 1 < i && self.is(from, &["you"]) && before(from, &["if", "when", "assuming"])).then_some(color)
    }

    /// This "if" only asks who the reader is. The board stays as it is.
    fn asks_who(&self, i: usize) -> bool {
        self.is(i + 1, &["you"]) && self.told.iter().any(|(j, _)| *j > i && self.part(i).contains(j))
    }

    /// The colour named before word `i`, if it is only one.
    fn named_before(&self, i: usize) -> Option<Color> {
        let named = |c: &str| self.words[..i].iter().any(|w| w.text == c);
        match (named("black"), named("white")) {
            (true, false) => Some(Color::Black),
            (false, true) => Some(Color::White),
            _ => None,
        }
    }

    /// "White's opponent", "Black is strong, but the opponent ...". With two colours it can be either.
    fn opponent(&self, i: usize) -> Option<Color> {
        if !self.tried || i > 0 && self.is(i - 1, &["your"]) { return Some(self.you_at(i)?.other()) }
        let owner = i.checked_sub(1).map(|j| &self.words[j]).filter(|w| w.possessive && matches!(w.text.as_str(), "black" | "white"));
        if let Some(w) = owner { return Some(if w.text == "black" { Color::White } else { Color::Black }) }
        Some(if self.told.is_empty() { self.named_before(i) } else { None }.or(self.you_at(i))?.other())
    }

    /// "White is solid, and they lead": the side that was named, or the opponent of "you".
    fn they(&self, i: usize) -> Option<Color> {
        let other = self.you_at(i).map(Color::other);
        if !self.tried || !self.told.is_empty() { return other }
        let colours = self.has(&["black", "white"]);
        // Beside a colour "they" may be stones, and what is said of those is checked without it.
        if !self.people { return other.filter(|_| !colours && self.is(i, &["they"])) }
        self.named_before(i).or(other)
    }

    /// The side named last before word `i` in its part, and where.
    pub fn before(&self, i: usize) -> Option<(usize, Side)> {
        (self.part(i).start..i).rev().find_map(|j| Some((j, self.person(j)?)))
    }

    /// The side after "for" behind word `i`: "a loss of 9 points for you".
    pub fn meant_for(&self, i: usize) -> Option<Color> {
        let j = (i..self.part(i).end).find(|&j| self.is(j, &["for"]))?;
        self.person(j + 1).filter(|s| !s.possessive).map(|s| s.color)
    }

    /// The number that starts at word `i`, and its last word: "9", "thirty-five", "two hundred", "a dozen".
    pub fn number(&self, i: usize) -> Option<(f64, usize)> {
        if self.is(i, &["dozen"]) {
            return Some((12.0, i));
        }
        if self.is(i, &["half"]) && self.is(i + 1, &["a"]) && self.is(i + 2, &["point"]) {
            return Some((0.5, i + 1));
        }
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
