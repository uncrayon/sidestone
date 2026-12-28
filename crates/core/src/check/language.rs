//! Whether a text is in English, the only language whose claims can be read here, and what can
//! still be checked in another one: its points, and that its numbers stand in the facts.
use super::text::{GENERAL, Named, Word, is_cjk};
use super::{Known, Seen};

/// Words that hardly any English sentence about Go is without. Left out are those that other
/// languages have too: "a", "no", "me", "in", "was", "on", "die".
const ENGLISH: [&str; 148] = [
    "the", "and", "of", "to", "is", "are", "be", "been", "it", "its", "that", "this", "these", "those", "there", "here", "with", "for", "from", "by", "at", "but", "not", "you",
    "your", "yours", "they", "their", "them", "has", "have", "had", "do", "does", "did", "can", "could", "will", "would", "should", "may", "might", "must", "if", "when",
    "while", "then", "than", "so", "because", "what", "which", "where", "who", "how", "why", "one", "two", "three", "both", "each", "more", "most", "less", "much", "still", "now", "only",
    "just", "also", "after", "before", "first", "next", "last", "out", "up", "down", "off", "into", "about", "too", "very", "black", "white", "stone", "stones", "group", "groups",
    "move", "moves", "play", "plays", "played", "score", "lead", "leads", "ahead", "behind", "winning", "losing", "game", "board", "corner", "side", "cut", "cuts",
    "connected", "connects", "captured", "captures", "liberties", "liberty", "free", "ladder", "loss", "lost", "cost", "costs", "chance", "better", "best", "worth", "safe", "weak",
    "strong", "alive", "dead", "look", "keep", "think", "big", "small", "good", "bad", "shape", "opponent", "area", "territory", "right", "left", "way", "make", "makes", "mistake", "blunder", "often", "visits",
];

/// How many of these words are English, of how many. Points and numbers belong to every language.
pub fn count(words: &[Word], points: &[Named]) -> (usize, usize) {
    let (mut english, mut all) = (0, 0);
    for (i, w) in words.iter().enumerate() {
        if !w.text.contains(char::is_alphabetic) || w.text.contains(|c: char| c.is_ascii_digit()) || w.text == "katago" || points.iter().any(|p| p.word == i) {
            continue;
        }
        // Chinese and Japanese are written without spaces: each sign counts.
        all += if w.text.contains(is_cjk) { w.text.chars().count() } else { 1 };
        english += usize::from(ENGLISH.contains(&w.text.as_str()));
    }
    (english, all)
}

/// Too few words tell nothing about the language.
const ENOUGH: usize = 4;

/// Whether these words are of another language. None when there are too few to tell.
pub fn foreign((english, all): (usize, usize)) -> Option<bool> {
    (all >= ENOUGH).then_some(english * 5 < all)
}

/// Whether every number of a sentence stands in the facts, whatever is said about it.
pub fn numbers_are_known(s: &str, known: &Known) -> bool {
    s.contains(GENERAL) || numbers(s).into_iter().all(|(value, whole, percent)| {
        let near = |v: f64| (v.abs() - value).abs() <= if whole { 0.5 } else { 0.06 };
        let p = known.proof;
        let seen = [&p.now, &p.before, &p.lines];
        if percent {
            return seen.iter().flat_map(|s: &&Seen| &s.winrates).any(|w| near(w * 100.0) || near(100.0 - w * 100.0));
        }
        let plain = [f64::from(known.position.size()), known.position.komi(), f64::from(known.position.move_number())];
        let losses = p.losses.iter().flat_map(|l| [Some(l.points), l.number.map(f64::from)]).flatten();
        seen.iter().flat_map(|s| &s.scores).chain(&p.amounts).chain(p.land.iter().flatten()).copied().chain(losses).chain(plain).any(near)
    })
}

/// The numbers written in digits, "3.7" and "3,7": the value, whether it is a whole number, and
/// whether a percent sign follows. The numbers inside "R16", "12k" and "19x19" are left out.
fn numbers(s: &str) -> Vec<(f64, bool, bool)> {
    let b = s.as_bytes();
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut found = vec![];
    let mut at = 0;
    while at < b.len() {
        let n = digits(at);
        if n == 0 {
            at += 1;
            continue;
        }
        let joined = at > 0 && b[at - 1].is_ascii_alphabetic();
        let mut end = at + n;
        let part = if b.get(end).is_some_and(|c| matches!(c, b'.' | b',')) { digits(end + 1) } else { 0 };
        if part > 0 { end += 1 + part }
        let rest = s[end..].trim_start();
        if !joined && !b.get(end).is_some_and(u8::is_ascii_alphabetic) {
            found.push((s[at..end].replace(',', ".").parse().unwrap_or(f64::MAX), part == 0, rest.starts_with(['%', '％'])));
        }
        at = end;
    }
    found
}
