//! Checks what a model wrote against what is known. A sentence that names a point nobody gave it,
//! says something false about the stones on the board, or states a number no fact supports is taken
//! out. When a phrase is not clearly such a claim, it stays: this must not mangle ordinary prose.
//!
//! Claims are read in English only. In another language the points are checked and every number has
//! to stand in the facts, and `Checked::unread` tells that this was all.
mod language;
mod score;
mod stones;
mod text;

use crate::board::Position;
use crate::types::{Analysis, Color, MoveFacts, PositionFacts};
use std::collections::HashSet;
use text::{GENERAL, Named, Sentence, THEY, Word, bullet, named_points, sentences, words};

/// Leads, from Black's side, and Black's chances, 0 to 1.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    pub scores: Vec<f64>,
    pub winrates: Vec<f64>,
}

/// What a move cost the side that played it.
#[derive(Debug, Clone, PartialEq)]
pub struct Loss {
    /// None when it is not known whose move it is.
    pub color: Option<Color>,
    pub points: f64,
    /// The move, as GTP text.
    pub at: String,
    pub number: Option<u32>,
    /// The talk is about this move. Any other one has to be named with its loss.
    pub asked: bool,
}

/// What is known, and what about: the lead now is not the lead before the move, and what a move
/// cost is not the size of somebody's territory.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Proof {
    /// The position on the board.
    pub now: Seen,
    /// Before the last move, and at other moves of the game.
    pub before: Seen,
    /// In lines that were not played: the better move, and what was looked at.
    pub lines: Seen,
    pub losses: Vec<Loss>,
    /// Black's and White's points by the ownership map.
    pub land: [Vec<f64>; 2],
    /// Other numbers of points that the facts state.
    pub amounts: Vec<f64>,
    /// Stones that were taken off the board, with their colour.
    pub taken: Vec<(String, Color)>,
    /// Stones the engine has given up.
    pub dead: HashSet<String>,
}

impl Proof {
    /// The position on the board.
    pub fn add_position(&mut self, f: &PositionFacts) {
        self.now.scores.extend(f.score);
        self.now.winrates.extend(f.winrate);
        self.land[0].extend(f.black_points);
        self.land[1].extend(f.white_points);
        self.dead.extend(f.groups.iter().filter(|g| g.status == "dead").flat_map(|g| g.stones.iter().cloned()));
    }

    /// The move that led to the position on the board.
    pub fn add_last_move(&mut self, m: &MoveFacts) {
        self.now.scores.extend(m.score_after);
        self.add_move(m);
    }

    /// Any move that was looked up.
    pub fn add_move(&mut self, m: &MoveFacts) {
        self.before.scores.extend(m.score_before.into_iter().chain(m.score_after));
        if let Some(points) = m.loss {
            self.losses.push(Loss { color: Some(m.color), points, at: m.point.clone(), number: Some(m.move_number), asked: true });
        }
        if let Some(b) = &m.best {
            self.lines.scores.push(b.score);
            self.lines.winrates.push(b.winrate);
        }
        let taken = m.motifs.iter().filter(|f| f.kind == "capture").flat_map(|f| &f.points);
        self.taken.extend(taken.map(|p| (p.clone(), m.color.other())));
    }

    /// An analysis of the position on the board, or of one that only a line leads to.
    pub fn add_analysis(&mut self, a: &Analysis, now: bool) {
        let seen = if now { &mut self.now } else { &mut self.lines };
        seen.scores.push(a.score);
        seen.winrates.push(a.winrate);
        for c in &a.candidates {
            self.lines.scores.push(c.score);
            self.lines.winrates.push(c.winrate);
            self.losses.push(Loss { color: None, points: c.loss, at: c.point.clone(), number: None, asked: false });
        }
    }
}

/// What a text is checked against.
pub struct Known<'a> {
    pub position: &'a Position,
    /// Points from the facts, a tool result, the game or the question, as GTP text in capitals.
    pub allowed: &'a HashSet<String>,
    pub proof: &'a Proof,
    /// The side the person plays, for "your stones". None in a record, or when both players are
    /// here: then a sentence about "you" has to be true whichever side reads it.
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
    /// Some of what stands is not in English, so what it claims could not be read.
    pub unread: bool,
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
    let chains = stones::Chains::new();
    let count = |s: &str| {
        let words = words(s);
        language::count(&words, &named_points(s, &words, known.position.size()))
    };
    // What the text as a whole is written in, for sentences too short to tell.
    let whole = language::foreign(count(&plain)).unwrap_or(false);
    for line in plain.split_inclusive('\n') {
        let start = bullet(line);
        let mut kept = String::new();
        let mut dropped = false;
        for sentence in sentences(&line[start..]) {
            let words = words(sentence);
            let points = named_points(sentence, &words, known.position.size());
            let named = points.iter().all(|p| p.at.is_some() && known.allowed.contains(&p.text));
            let foreign = language::foreign(language::count(&words, &points)).unwrap_or(whole);
            let right = if foreign { language::numbers_are_known(sentence, known) } else {
                let tried = readings(known.you, &words);
                let true_for = |you| {
                    let mut text = Sentence::new(sentence, &words, &points, known.position, you, known.you.is_none() && you.is_some());
                    stones::stones_are_right(&text, known, &chains) && { text.people = true; score::scores_are_right(&text, known) }
                };
                tried.iter().all(|&you| true_for(you))
            };
            if named && right {
                out.unread |= foreign;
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

/// Who "you" may be in this sentence. When nobody knows, both sides are tried, and `Sentence` finds
/// out whom "you", "they" and "the opponent" mean where the sentence itself says so.
fn readings(you: Option<Color>, words: &[Word]) -> &'static [Option<Color>] {
    const BOTH: &[Option<Color>] = &[Some(Color::Black), Some(Color::White)];
    let says = |list: &[&str]| words.iter().any(|w| list.contains(&w.text.as_str()));
    match you {
        Some(Color::Black) => &BOTH[..1],
        Some(Color::White) => &BOTH[1..],
        // "The game is lost" speaks to somebody as well.
        None if says(&["you", "your", "yours", "opponent"]) || says(&THEY) || says(&["won", "lost"]) => BOTH,
        None => &[None],
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Point;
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
        let proof = Proof {
            now: Seen { scores: vec![3.7], winrates: vec![0.764] },
            before: Seen { scores: vec![12.9], winrates: vec![] },
            losses: vec![Loss { color: Some(Color::Black), points: 9.2, at: "S14".into(), number: Some(99), asked: true }],
            ..Proof::default()
        };
        run(&Known { position: &position, allowed: &allowed, proof: &proof, you: Some(Color::Black) })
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
    fn another_language_is_told_apart_and_only_its_points_and_numbers_are_checked() {
        for text in [
            "Las piedras blancas de Q15 y R15 cortan a las negras. Negro va ganando por 3,7 puntos.",
            "Die Lücke bei R16 ist der Schlüssel. Schwarz führt mit 3,7 Punkten, die Chance ist 76 %.",
            "Le coup S14 a coûté environ 9 points, et Noir mène de 3.7 points.",
            "Het punt R16 is de sleutel, en wit is sterk op de hele rechterkant.",
            "R16是关键。黑棋领先3.7目。",
            "黒はR16に打つべきです。",
            "Ход R16 важнее всего, это видно сразу.",
        ] {
            let c = with(|k| check(text, k));
            assert_eq!((c.removed, c.unread), (0, true), "{text}");
            assert!(c.text.contains("[["), "{}", c.text);
        }
        for (text, left) in [
            ("Las negras ganan por 40 puntos ahora mismo. El punto R16 es la clave de todo.", "El punto [[R16]] es la clave de todo."),
            ("Mira primero el punto K10 en el centro. El punto R16 es la clave de todo.", "El punto [[R16]] es la clave de todo."),
            ("Negro tiene un 55 % de ganar la partida. El punto R16 es la clave de todo.", "El punto [[R16]] es la clave de todo."),
            ("黑棋领先40目。R16是关键。", "[[R16]]是关键。"),
        ] {
            let c = with(|k| check(text, k));
            assert_eq!((c.removed, c.text.as_str()), (1, left));
        }
        // A sentence in another language does not hide in an English answer.
        assert!(with(|k| check("Look at R16 first. Las blancas ya han ganado la partida.", k)).unread);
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
