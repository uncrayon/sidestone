//! Small pieces of plain English that the other modules share.
use crate::board::Point;
use crate::types::Color;

const NUMBERS: [&str; 11] = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];

/// "four" up to ten, then digits.
pub fn number(n: usize) -> String {
    NUMBERS.get(n).map_or_else(|| n.to_string(), |s| s.to_string())
}

const LARGER: [(&str, f64); 18] = [
    ("eleven", 11.0), ("twelve", 12.0), ("thirteen", 13.0), ("fourteen", 14.0), ("fifteen", 15.0), ("sixteen", 16.0), ("seventeen", 17.0), ("eighteen", 18.0),
    ("nineteen", 19.0), ("twenty", 20.0), ("thirty", 30.0), ("forty", 40.0), ("fifty", 50.0), ("sixty", 60.0), ("seventy", 70.0), ("eighty", 80.0),
    ("ninety", 90.0), ("hundred", 100.0),
];

/// The number one word or digits stand for: "nine", "thirty" and "9".
pub fn read_number(word: &str) -> Option<f64> {
    if let Some(n) = NUMBERS.iter().skip(1).position(|w| w.eq_ignore_ascii_case(word)) {
        return Some(n as f64 + 1.0);
    }
    if let Some((_, n)) = LARGER.iter().find(|(w, _)| w.eq_ignore_ascii_case(word)) {
        return Some(*n);
    }
    word.starts_with(|c: char| c.is_ascii_digit()).then(|| word.parse().ok()).flatten()
}

pub fn count(n: usize, one: &str) -> String {
    format!("{} {one}{}", number(n), if n == 1 { "" } else { "s" })
}

/// "1 point", "9 points", rounded to whole points.
pub fn points(value: f64) -> String {
    let n = value.abs().round();
    format!("{n} point{}", if n == 1.0 { "" } else { "s" })
}

pub fn name(color: Color) -> &'static str {
    match color { Color::Black => "Black", Color::White => "White" }
}

/// "B+3.7", or "even" when the lead rounds to nothing.
pub fn score(value: f64) -> String {
    if value.abs() < 0.05 {
        return "even".into();
    }
    format!("{}+{:.1}", if value > 0.0 { "B" } else { "W" }, value.abs())
}

pub fn mark(p: Point, size: u8) -> String {
    format!("[[{}]]", p.gtp(size))
}

/// "[[A1]]", "[[A1]] and [[B1]]", "[[A1]], [[B1]] and [[C1]]".
pub fn marks(points: &[Point], size: u8) -> String {
    list(&points.iter().map(|&p| mark(p, size)).collect::<Vec<_>>())
}

pub fn list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

pub fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// The ninth of the board a point is in: "upper right", "left side", "centre".
pub fn region(p: Point, size: u8) -> &'static str {
    let edge = (size as f64 * 0.3).round() as u8;
    let third = |v: u8| if v < edge { 0 } else if v >= size - edge { 2 } else { 1 };
    [["upper left", "upper side", "upper right"], ["left side", "centre", "right side"], ["lower left", "lower side", "lower right"]]
        [third(p.y)][third(p.x)]
}

/// The same with the words around it: "in the upper right", "on the left side", "in the centre".
pub fn in_region(region: &str) -> String {
    format!("{} the {region}", if region.ends_with("side") { "on" } else { "in" })
}
