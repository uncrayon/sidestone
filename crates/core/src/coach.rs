//! What the coach says without a model: notes on played moves, hints in steps, and the review of a
//! game. Every sentence comes from a fact of the board or a number of the engine. A note never names
//! the better move; `better_move` does, when the player asks.
use crate::board::{Point, Position};
use crate::facts::comparable;
use crate::groups::{groups, hold};
use crate::motifs::motifs;
use crate::types::{Analysis, Area, Color, Depth, Motif, MoveFacts, Note, Phase, PositionFacts, Source, SourceKind, Verdict};
use crate::words::{capital, count, in_region, list, mark, name, number, points, region, score};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum CoachMode {
    /// Says nothing during a game.
    Quiet,
    #[default]
    Mistakes,
    /// Also says what good moves do.
    Guided,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HintStep { Area, Idea, Move }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hint {
    pub step: HintStep,
    pub text: String,
    pub area: Option<Area>,
    pub point: Option<String>,
    pub pv: Vec<String>,
    pub sources: Vec<Source>,
}

// --- Words for the player's level ------------------------------------------------------------

/// Go words worth a short meaning, the longest first so that one is not found inside another.
const TERMS: [(&str, &str); 4] = [
    ("cutting point", "A cutting point is an empty point where one move splits your stones in two."),
    ("ladder", "In a ladder every move is atari, all the way to the edge."),
    ("atari", "Atari means one free point is left, so the next move can capture."),
    ("ko", "In a ko both sides could retake the same stone for ever, so you must play elsewhere first."),
];

/// Remembers which words were explained, so that each is explained once, and only to a player who
/// may have forgotten it.
#[derive(Debug, Clone, Default)]
pub struct Terms {
    explain: bool,
    seen: BTreeSet<&'static str>,
}

impl Terms {
    /// `level` is a rank as the settings hold it: "12k", "3 dan". An empty or unknown one gets the words explained.
    pub fn new(level: &str) -> Self {
        let digits: String = level.trim().chars().take_while(char::is_ascii_digit).collect();
        let grade = level.trim()[digits.len()..].trim().chars().next().map(|c| c.to_ascii_lowercase());
        let strong = matches!(grade, Some('d' | 'p')) || grade == Some('k') && digits.parse().is_ok_and(|n: u32| n < 10);
        Self { explain: !strong, seen: BTreeSet::new() }
    }

    /// `yours`: the note speaks to one of the players. Otherwise nobody's stones are "yours".
    fn explain(&mut self, text: &str, yours: bool) -> Option<String> {
        if !self.explain {
            return None;
        }
        let lower = text.to_lowercase();
        let has = |term: &str| lower.match_indices(term).any(|(i, _)| {
            let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
            edge(lower[..i].chars().next_back()) && edge(lower[i + term.len()..].chars().next())
        });
        let (term, meaning) = TERMS.iter().find(|(t, _)| !self.seen.contains(t) && has(t))?;
        self.seen.insert(term);
        Some(if yours { meaning.to_string() } else { meaning.replace("your stones", "the stones").replace("so you must", "so a player must") })
    }
}

// --- Notes on moves --------------------------------------------------------------------------

/// Where a move was played, for its note.
pub struct Scene<'a> {
    pub before: &'a Position,
    pub before_analysis: Option<&'a Analysis>,
    pub after_analysis: Option<&'a Analysis>,
    /// The side the person plays. None when they watch a record, or when both players are here.
    pub you: Option<Color>,
}

/// Whether the coach speaks about this move. In a record, "mistakes" means the key moves of both
/// sides. When both players are here, `you` is the side that made the move.
pub fn wants_note(mode: CoachMode, m: &MoveFacts, you: Option<Color>) -> bool {
    let mistake = m.verdict >= Some(Verdict::Mistake);
    match (mode, you) {
        (CoachMode::Quiet, _) => false,
        (CoachMode::Mistakes, None) => is_key_move(m),
        (CoachMode::Mistakes, Some(you)) => mistake && m.color == you,
        (CoachMode::Guided, None) => true,
        // What the other side threatens is as useful as your own mistakes.
        (CoachMode::Guided, Some(you)) if m.color != you => mistake || m.motifs.iter().any(|f| matches!(f.kind.as_str(), "atari" | "doubleAtari" | "cut")),
        (CoachMode::Guided, _) => {
            m.verdict >= Some(Verdict::Slack) || m.verdict.is_some() && m.motifs.iter().any(|f| !matches!(f.kind.as_str(), "noContact" | "extend" | "contact"))
        }
    }
}

/// Moves where replay stops: mistakes and large captures.
pub fn is_key_move(m: &MoveFacts) -> bool {
    m.verdict >= Some(Verdict::Mistake) || m.captured >= 3
}

/// The idea of the move and, when it lost points, what it left undone.
pub fn move_note(m: &MoveFacts, scene: &Scene, terms: &mut Terms) -> Note {
    let voice = Voice { you: scene.you };
    let lost = m.verdict >= Some(Verdict::Slack);
    let mut chips: Vec<&Motif> = vec![];
    let mut said = vec![idea(m, scene, &voice, &mut chips)];
    let mut engine = false;
    if lost {
        let undone = undone(m, scene, &voice, &mut chips);
        engine = undone.iter().any(|u| u.by_engine);
        said.extend(undone.into_iter().map(|u| u.text));
    } else if m.verdict.is_none() {
        // The board alone proves these, so they stand without an engine.
        said.extend(warnings(m).next().map(|w| {
            chips.push(w);
            format!("It {}", voice.phrase(&w.text))
        }));
    }
    // Rule 4: whatever was found, the better move stays unnamed.
    if let Some(best) = m.best.as_ref().filter(|b| lost && b.point != m.point) {
        let named = format!("[[{}]]", best.point);
        said.retain(|s| !s.contains(&named));
    }
    if lost && said.len() < 2 {
        let size = scene.before.size();
        let better = m.best.as_ref().map(|b| Point::from_gtp(&b.point, size)).filter(|b| *b != Point::from_gtp(&m.point, size));
        let place = match better {
            Some(None) => "in a pass".into(),
            Some(Some(b)) if Point::from_gtp(&m.point, size).is_none_or(|at| region(at, size) != region(b, size)) => in_region(region(b, size)),
            Some(Some(_)) => "in another move close by".into(),
            None => "in another move".into(),
        };
        said.push(format!("KataGo sees about {} more {place}.", points(m.loss.unwrap_or(0.0))));
        engine = true;
    }
    said.truncate(3);
    let mut text = said.join(" ");
    if let Some(meaning) = terms.explain(&text, scene.you.is_some()) {
        text = format!("{text} {meaning}");
    }
    let mut sources = vec![];
    if let (Some(from), Some(to)) = (m.score_before, m.score_after) {
        sources.push(Source { kind: SourceKind::Engine, label: format!("KataGo · {} to {}", score(from), score(to)) });
    } else if engine {
        sources.push(Source { kind: SourceKind::Engine, label: "KataGo".into() });
    }
    for label in chips.iter().filter_map(|c| label(&c.kind)) {
        if !sources.iter().any(|s| s.label == label) {
            sources.push(Source { kind: SourceKind::Board, label: label.into() });
        }
    }
    if sources.is_empty() {
        sources.push(Source { kind: SourceKind::Board, label: "The board".into() });
    }
    Note { move_number: m.move_number, verdict: m.verdict, title: title(m, &voice), text, sources }
}

fn title(m: &MoveFacts, voice: &Voice) -> String {
    let cost = points(m.loss.unwrap_or(0.0));
    match m.verdict {
        Some(Verdict::Best) => "Best move".into(),
        Some(Verdict::Good) => "Good move".into(),
        Some(Verdict::Slack) => format!("Small loss · {cost}"),
        Some(Verdict::Mistake) => format!("Mistake · {cost}"),
        Some(Verdict::Blunder) => format!("Blunder · {cost}"),
        None if m.point == "pass" => format!("{} passed", voice.who(m.color)),
        None => format!("{} played {}", voice.who(m.color), m.point),
    }
}

/// Turns "Black" into "you" when the person plays Black.
struct Voice {
    you: Option<Color>,
}

impl Voice {
    fn who(&self, color: Color) -> &'static str {
        if self.you == Some(color) { "You" } else { name(color) }
    }

    fn whose(&self, color: Color) -> String {
        if self.you == Some(color) { "your".into() } else { format!("{}'s", name(color)) }
    }

    /// As `whose`, with "your opponent's" for the other player.
    fn side(&self, color: Color) -> String {
        if self.you == Some(color.other()) { "your opponent's".into() } else { self.whose(color) }
    }

    /// A motif's sentence as the rest of a longer one: "connects your stones at ...".
    fn phrase(&self, text: &str) -> String {
        let mut chars = text.chars();
        // "Black" and "White" keep their capital; every other motif starts with a verb.
        let start = match chars.next() {
            Some(c) if !text.starts_with("Black") && !text.starts_with("White") => c.to_lowercase().chain(chars).collect(),
            _ => text.to_string(),
        };
        let Some(you) = self.you else { return start };
        let mine = name(you);
        start.replace(&format!("{mine}'s"), "your").replace(&format!("{mine} "), "you ")
    }
}

const IDEAS: [&str; 13] = [
    "capture", "saveFromAtari", "doubleAtari", "atari", "connect", "cut", "cornerEnclosure", "cornerApproach", "cornerOpen", "ownEye", "extend",
    "contact", "firstLine",
];

fn idea<'a>(m: &'a MoveFacts, scene: &Scene, voice: &Voice, chips: &mut Vec<&'a Motif>) -> String {
    let size = scene.before.size();
    let Some(at) = Point::from_gtp(&m.point, size) else { return format!("{} passed.", voice.who(m.color)) };
    // Stones the engine still counts as lost were not saved.
    let saved = |f: &&Motif| f.kind != "saveFromAtari" || held_after(m, scene, &f.points).is_none_or(|h| h > -0.5);
    let find = |kind: &str| m.motifs.iter().filter(saved).find(|f| f.kind == kind);
    let mut ideas = IDEAS.iter().filter_map(|k| find(k));
    let here = mark(at, size);
    if let Some(first) = ideas.next() {
        chips.push(first);
        let mut text = format!("{here} {}", voice.phrase(&first.text));
        let more = match first.kind.as_str() {
            "atari" => find("ladderWorks").or(find("ladderBroken")),
            "capture" => find("ko").or(find("atari")).or(find("saveFromAtari")),
            "saveFromAtari" => find("atari").or(find("doubleAtari")),
            _ => None,
        };
        if let Some(more) = more {
            chips.push(more);
            let rest = voice.phrase(&more.text);
            text.push_str(&if more.kind.starts_with("ladder") { format!(" {}", capital(&rest)) } else { format!(" It also {rest}") });
        }
        return text;
    }
    let place = in_region(region(at, size));
    let sound = m.verdict.is_some_and(|v| v <= Verdict::Good);
    let near_own = scene.before.points().any(|q| q.distance(at) <= 3 && scene.before.at(q) == Some(m.color));
    let held = scene.before_analysis.filter(|a| a.depth != Depth::Quick && near_own && !sound).and_then(|a| hold(scene.before, &[at], m.color, &a.ownership));
    if held.is_some_and(|h| h > 0.85) {
        return format!("{here} is {place}, where the points were already {}.", if scene.you == Some(m.color) { "yours".into() } else { format!("{}'s", name(m.color)) });
    }
    if sound && let Some(gain) = gained(m, scene, voice) {
        return format!("{here} is {place}. {gain}");
    }
    let mut text = match find("noContact") {
        Some(open) => {
            chips.push(open);
            format!("{here} is {place} and touches no other stone.")
        }
        None => format!("{here} adds a stone {place}."),
    };
    if m.verdict == Some(Verdict::Best) || sound && m.loss.is_some_and(|l| l < 0.5) {
        text.push_str(" It gives nothing away.");
    }
    text
}

/// What the board shows to be wrong with a move, the most serious first.
fn warnings(m: &MoveFacts) -> impl Iterator<Item = &Motif> {
    let gains = m.captured > 0;
    ["leftInAtari", "ladderAgainst", "selfAtari", "cuttingPoint"]
        .into_iter()
        .filter(move |k| !(gains && *k == "selfAtari"))
        .filter_map(|k| m.motifs.iter().find(|f| f.kind == k))
}

/// How safely the mover holds their stones among these points after the move, by the strong network.
fn held_after(m: &MoveFacts, scene: &Scene, points: &[String]) -> Option<f64> {
    let after = scene.after_analysis.filter(|a| a.depth != Depth::Quick)?;
    let size = scene.before.size();
    let at = Point::from_gtp(&m.point, size)?;
    let stones: Vec<Point> = points.iter().filter_map(|p| Point::from_gtp(p, size)).filter(|&q| q == at || scene.before.at(q) == Some(m.color)).collect();
    hold(scene.before, if stones.is_empty() { std::slice::from_ref(&at) } else { &stones }, m.color, &after.ownership)
}

/// A weakness that did not cost the points: the engine's own move leaves it too, or the engine
/// neither uses it nor doubts the stones.
fn harmless(w: &Motif, m: &MoveFacts, scene: &Scene) -> bool {
    let same = |f: &Motif| f.kind == w.kind && f.points.iter().any(|p| w.points.contains(p));
    let used = m.punish.first().is_some_and(|p| w.points.contains(p));
    if w.kind == "cuttingPoint" {
        // The empty point comes first. A cut the opponent does not go for costs nothing now.
        return m.best_motifs.iter().any(same) || !w.points.first().is_some_and(|cut| m.punish.contains(cut));
    }
    m.best_motifs.iter().any(same) || !used && held_after(m, scene, &w.points).is_some_and(|h| h > 0.8)
}

struct Undone {
    text: String,
    by_engine: bool,
}

/// Up to two reasons why the move lost points, the most concrete first.
fn undone<'a>(m: &'a MoveFacts, scene: &Scene, voice: &Voice, chips: &mut Vec<&'a Motif>) -> Vec<Undone> {
    let other = voice.who(m.color.other());
    let best = m.best.as_ref().map(|b| b.point.as_str()).filter(|b| *b != m.point);
    let mut found: Vec<Undone> = vec![];
    let size = scene.before.size();
    let at = Point::from_gtp(&m.point, size);
    if at.is_none() {
        let two = match other { "You" => "gives you", _ if voice.you == Some(m.color) => "gives your opponent", "Black" => "gives Black", _ => "gives White" };
        found.push(Undone { text: format!("A pass {two} two moves in a row."), by_engine: false });
    }
    if let Some(w) = warnings(m).find(|w| !lost_already(w, m.color, scene) && !harmless(w, m, scene)) {
        chips.push(w);
        let gives_away = best.is_some_and(|b| w.text.contains(&format!("[[{b}]]")));
        // A cut at the better move itself is worth telling, but not where it is.
        let text = match (w.kind.as_str(), gives_away) {
            ("cuttingPoint", true) => format!("It leaves a cutting point: {} stones there are not all connected.", voice.whose(m.color)),
            _ => format!("It {}", voice.phrase(&w.text)),
        };
        found.push(Undone { text, by_engine: false });
    }
    if let Some(text) = weakened(m, scene, voice) {
        // "In atari" already says that a chain is less safe.
        found.retain(|f| !f.text.split("[[").skip(1).any(|p| text.contains(&format!("[[{}", p.split("]]").next().unwrap_or("")))));
        found.push(Undone { text, by_engine: true });
    }
    if let Some(text) = missed(m, voice) {
        found.push(Undone { text, by_engine: true });
    }
    if best.is_some() && best == m.punish.first().map(String::as_str) {
        let turn = if other == "You" { "it is your turn".into() } else { format!("{other} can play there first") };
        found.push(Undone { text: format!("There is a point both sides want, and now {turn}."), by_engine: true });
    }
    // Nothing is beside it to live from or to press, and most of the board is empty.
    let open = scene.before.stone_count() * 3 < usize::from(size) * usize::from(size);
    let alone = |at: &Point| scene.before.points().all(|q| scene.before.at(q).is_none() || q.distance(*at) > 2);
    if let Some(at) = at.filter(|at| at.line(size) <= 2 && open && alone(at)) {
        let line = if at.line(size) == 1 { "on the edge has few free points and surrounds nothing" } else { "on the second line surrounds very little" };
        found.push(Undone { text: format!("A lone stone {line}, and large areas are still open."), by_engine: false });
    }
    // The part of the board may be told, the point may not.
    let far = |b: &Point| at.is_none_or(|at| at.distance(*b) > size / 3 && region(at, size) != region(*b, size));
    if let Some(best) = best.and_then(|b| Point::from_gtp(b, size)).filter(far) {
        found.push(Undone { text: format!("More was at stake {}.", in_region(region(best, size))), by_engine: true });
    }
    found.truncate(2);
    found
}

/// What the better move does that the played one does not, without saying where.
fn missed(m: &MoveFacts, voice: &Voice) -> Option<String> {
    let did = |kind: &str| m.motifs.iter().any(|f| f.kind == kind);
    let kinds = ["saveFromAtari", "capture", "doubleAtari", "cut", "connect", "atari", "cornerOpen"];
    let kind = kinds.into_iter().find(|k| !did(k) && !(*k == "saveFromAtari" && did("leftInAtari")) && m.best_motifs.iter().any(|f| f.kind == *k))?;
    let (mine, theirs) = (voice.whose(m.color), voice.side(m.color.other()));
    Some(match kind {
        "saveFromAtari" => format!("{} stones in atari needed help first.", capital(&mine)),
        "capture" => "There were stones to capture.".into(),
        "doubleAtari" => format!("One move could put {theirs} stones in atari in two places."),
        "cut" => format!("There was a move that cuts {theirs} stones apart."),
        "connect" => format!("{} stones can still be cut apart, and there was a move that joins them.", capital(&mine)),
        "atari" => format!("There was a move that puts {theirs} stones in atari."),
        _ => "A corner was still empty.".into(),
    })
}

/// Whether the engine had given up these stones before the move, so that leaving them is no mistake.
fn lost_already(w: &Motif, color: Color, scene: &Scene) -> bool {
    let stones: Vec<Point> = w.points.iter().filter_map(|p| Point::from_gtp(p, scene.before.size())).collect();
    w.kind == "leftInAtari" && scene.before_analysis.and_then(|a| hold(scene.before, &stones, color, &a.ownership)).is_some_and(|h| h < -0.5)
}

/// The mover's groups whose stones the engine held for safe before the move and doubts after it.
fn weakened(m: &MoveFacts, scene: &Scene, voice: &Voice) -> Option<String> {
    let fell = shifts(m, scene, m.color, |was, is| was - is >= 0.4 && is < 0.4)?;
    let one = fell.len() == 1 && fell[0].0 == 1;
    Some(format!("{} {} {} much less safe now.", capital(&voice.whose(m.color)), stones_at(&fell, scene), if one { "is" } else { "are" }))
}

/// What a sound move did for the groups on the board, by the engine's map.
fn gained(m: &MoveFacts, scene: &Scene, voice: &Voice) -> Option<String> {
    let other = m.color.other();
    if let Some(hurt) = shifts(m, scene, other, |was, is| was - is >= 0.25 && is < 0.6) {
        let one = hurt.len() == 1 && hurt[0].0 == 1;
        return Some(format!("{} {} {} less safe now.", capital(&voice.whose(other)), stones_at(&hurt, scene), if one { "is" } else { "are" }));
    }
    let helped = shifts(m, scene, m.color, |was, is| is - was >= 0.25 && is > 0.4)?;
    Some(format!("It makes {} {} safer.", voice.whose(m.color), stones_at(&helped, scene)))
}

/// Up to two groups of a colour near the move, or near the better one, whose hold changed as asked, with their size and the stone nearest to the move.
fn shifts(m: &MoveFacts, scene: &Scene, color: Color, changed: impl Fn(f64, f64) -> bool) -> Option<Vec<(usize, Point)>> {
    let (before, after) = comparable(scene.before_analysis, scene.after_analysis)?;
    let size = scene.before.size();
    let at = Point::from_gtp(&m.point, size)?;
    // Far away the map swings with whose turn it is, wherever the move was played.
    let best = m.best.as_ref().filter(|_| m.verdict >= Some(Verdict::Slack)).and_then(|b| Point::from_gtp(&b.point, size));
    let close = |s: &Point| s.distance(at) <= size / 3 || best.is_some_and(|b| s.distance(b) <= size / 3);
    let mut played = scene.before.clone();
    played.play_record(m.color, Some(at)).ok()?;
    let mut found: Vec<(f64, usize, Point)> = vec![];
    for g in groups(&played).into_iter().filter(|g| g.color == color && g.stones.iter().any(close)) {
        // The new stone has no "before", so the change is measured on the stones that were there.
        let old: Vec<Point> = g.stones.iter().copied().filter(|&s| s != at).collect();
        let (Some(was), Some(is)) = (hold(scene.before, &old, color, &before.ownership), hold(scene.before, &old, color, &after.ownership)) else { continue };
        if changed(was, is) {
            let near = *g.stones.iter().min_by_key(|s| s.distance(at)).expect("a group has a stone");
            found.push(((was - is).abs() * g.stones.len() as f64, g.stones.len(), near));
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.truncate(2);
    (!found.is_empty()).then(|| found.into_iter().map(|(_, n, s)| (n, s)).collect())
}

/// "stone at [[S14]] and three stones at [[C3]]"
fn stones_at(groups: &[(usize, Point)], scene: &Scene) -> String {
    let one = |(n, s): &(usize, Point)| format!("{} at {}", if *n == 1 { "stone".into() } else { count(*n, "stone") }, mark(*s, scene.before.size()));
    list(&groups.iter().map(one).collect::<Vec<_>>())
}

/// What a source chip calls a fact of the board.
fn label(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "capture" => "Capture",
        "ko" => "Ko",
        "atari" | "leftInAtari" | "saveFromAtari" => "Atari",
        "doubleAtari" => "Double atari",
        "selfAtari" => "Self-atari",
        "ladderWorks" | "ladderAgainst" => "Ladder works",
        "ladderBroken" => "Ladder does not work",
        "connect" => "Connection",
        "cut" => "Cut",
        "cuttingPoint" => "Cutting point",
        "extend" => "Free points",
        "ownEye" => "Own ground",
        "firstLine" => "First line",
        "cornerOpen" | "cornerEnclosure" | "cornerApproach" => "Corner",
        "contact" => "Contact",
        "noContact" => "No contact with any stone",
        _ => return None,
    })
}

// --- Hints -----------------------------------------------------------------------------------

/// A hint for the side to move: where to look, then the idea, then the move. `you` is None in
/// somebody else's game, and then both sides go by their colours.
pub fn hint(step: HintStep, p: &Position, analysis: Option<&Analysis>, facts: &PositionFacts, you: Option<Color>) -> Hint {
    let Some((a, best)) = analysis.and_then(|a| Some((a, a.candidates.first()?))) else { return board_hint(step, p, you) };
    let voice = Voice { you };
    let mut sources = vec![Source { kind: SourceKind::Engine, label: format!("KataGo · {}", count_visits(a.visits)) }];
    let Some(at) = Point::from_gtp(&best.point, p.size()) else {
        let text = "KataGo would pass here: no move gains anything.".into();
        return Hint { step, text, area: None, point: None, pv: vec![], sources };
    };
    let found = motifs(p, p.to_play(), at).unwrap_or_default();
    let area = facts.opportunities.first().cloned();
    let place = in_region(region(at, p.size()));
    let mut text = match step {
        HintStep::Area => {
            let why = area.as_ref().map(|a| format!(" {}", speak(&voice, &a.text))).unwrap_or_default();
            format!("Look {place} first.{why}")
        }
        HintStep::Idea => {
            let (text, kind) = idea_hint(&found, p.to_play(), &voice).unwrap_or_else(|| (quiet_idea(at, p, a, facts, &voice), None));
            if let Some(label) = kind.and_then(label) {
                sources.push(Source { kind: SourceKind::Board, label: label.into() });
            }
            text
        }
        HintStep::Move => {
            let main = IDEAS.iter().find_map(|k| found.iter().find(|f| f.kind == *k));
            if let Some(label) = main.and_then(|f| label(&f.kind)) {
                sources.push(Source { kind: SourceKind::Board, label: label.into() });
            }
            let why = main.map(|f| format!(" It {}", voice.phrase(&f.text))).unwrap_or_default();
            format!("KataGo plays {}.{why}", mark(at, p.size()))
        }
    };
    if a.depth != Depth::Checked {
        text.push_str(" This is from a quick look, so it may change.");
    }
    let shown = step == HintStep::Move;
    Hint { step, text, area, point: shown.then(|| best.point.clone()), pv: if shown { best.pv.clone() } else { vec![] }, sources }
}

/// A whole sentence or two in the player's voice, capitals kept right.
fn speak(voice: &Voice, text: &str) -> String {
    text.split_inclusive(". ").map(|s| capital(&voice.phrase(s))).collect()
}

fn count_visits(n: u32) -> String {
    format!("{n} visit{}", if n == 1 { "" } else { "s" })
}

/// When the move itself has no plain name, the groups beside it and the map say what it is about.
fn quiet_idea(at: Point, p: &Position, a: &Analysis, facts: &PositionFacts, voice: &Voice) -> String {
    let near = |color: Color| {
        facts.groups.iter().any(|g| {
            let close = |s: &String| Point::from_gtp(s, p.size()).is_some_and(|s| s.distance(at) <= 2);
            g.color == color && matches!(g.status.as_str(), "atari" | "weak") && g.stones.iter().any(close)
        })
    };
    if near(p.to_play()) {
        format!("{} stones there are not safe yet. Find the point that helps them most.", capital(&voice.side(p.to_play())))
    } else if near(p.to_play().other()) {
        format!("{} stones there are not safe yet. Find the point they need most.", capital(&voice.side(p.to_play().other())))
    } else {
        let me = p.to_play();
        let around: Vec<Point> = p.points().filter(|q| q.distance(at) <= 1).collect();
        match hold(p, &around, me, &a.ownership) {
            Some(h) if h > 0.5 => format!("The points there are nearly {}. Find the move that closes the border.", if voice.you == Some(me) { "yours".into() } else { voice.side(me) }),
            Some(h) if h < -0.5 => format!("Find the move that makes {} area there smaller.", voice.side(me.other())),
            _ if at.line(p.size()) <= 2 => "The border at the edge is still open. Find the move that settles it.".into(),
            _ => "Nobody owns the points there yet. Find the one both sides would like to have.".into(),
        }
    }
}

/// The idea of a move without the point. "{mine}" and "{theirs}" stand for "your" and "your opponent's".
fn idea_hint(found: &[Motif], mover: Color, voice: &Voice) -> Option<(String, Option<&'static str>)> {
    const HINTS: [(&str, &str); 12] = [
        ("capture", "There are stones to take there. Count free points and look for the last one."),
        ("saveFromAtari", "{mine} stones there are in atari. Find the move that gives them more free points."),
        ("doubleAtari", "One move there leaves two enemy chains with a single free point each."),
        ("connect", "{mine} stones there are in two parts. Find the point that joins them."),
        ("cut", "{theirs} stones there are in two parts. Find the point that keeps them apart."),
        ("atari", "Look for a move that leaves {theirs} stones with one free point."),
        ("cornerOpen", "That corner is empty. Points are easiest to make there, so take it."),
        ("cornerEnclosure", "{mine} stone in that corner is alone. A second one makes the corner safe."),
        ("cornerApproach", "{theirs} stone in that corner is alone. Come closer before it gets help."),
        ("extend", "{mine} stones there want more room. Make them longer."),
        ("contact", "The move there touches an enemy stone. Ask which one is easiest to put under pressure."),
        ("noContact", "Keep your distance: the move there touches no other stone."),
    ];
    let (kind, text) = HINTS.iter().find(|(kind, _)| found.iter().any(|f| f.kind == *kind))?;
    Some((capital(&text.replace("{mine}", &voice.side(mover)).replace("{theirs}", &voice.side(mover.other()))), Some(kind)))
}

/// Without an engine only what the board shows: a chain to save, or one to take.
fn board_hint(step: HintStep, p: &Position, you: Option<Color>) -> Hint {
    let me = p.to_play();
    let mut tries: Vec<(u8, usize, Point, Motif)> = vec![];
    for c in p.chains().into_iter().filter(|c| c.liberties.len() == 1) {
        let at = c.liberties[0];
        for m in motifs(p, me, at).unwrap_or_default() {
            let rank = match m.kind.as_str() { "saveFromAtari" => 0, "capture" => 1, _ => continue };
            tries.push((rank, usize::MAX - c.stones.len(), at, m));
        }
    }
    tries.sort_by_key(|t| (t.0, t.1));
    let Some((_, _, at, motif)) = tries.into_iter().next() else {
        let text = "The engine has not looked at this position yet. Until then, look for stones with few free points, on both sides.";
        return Hint { step, text: text.into(), area: None, point: None, pv: vec![], sources: vec![Source { kind: SourceKind::Board, label: "No engine yet".into() }] };
    };
    let voice = Voice { you };
    let text = match step {
        HintStep::Area => format!("Look {}. There are stones in atari.", in_region(region(at, p.size()))),
        HintStep::Idea => idea_hint(std::slice::from_ref(&motif), me, &voice).map_or_else(String::new, |h| h.0),
        HintStep::Move => format!("{} {}", mark(at, p.size()), voice.phrase(&motif.text)),
    };
    let point = (step == HintStep::Move).then(|| at.gtp(p.size()));
    let sources = vec![Source { kind: SourceKind::Board, label: label(&motif.kind).unwrap_or("The board").into() }];
    Hint { step, text, area: None, point, pv: vec![], sources }
}

/// The better move for a move that was played, when the player asks. None before a Checked analysis.
pub fn better_move(m: &MoveFacts, you: Option<Color>) -> Option<Hint> {
    let best = m.best.as_ref()?;
    let voice = Voice { you };
    let here = if best.point == "pass" { "A pass".into() } else { format!("[[{}]]", best.point) };
    let start = match m.verdict {
        Some(Verdict::Best) => format!("{here} was KataGo's first choice too."),
        Some(v) if v >= Verdict::Slack => format!("{here} was better, by about {}.", points(m.loss.unwrap_or(0.0))),
        _ => format!("{here} was KataGo's first choice."),
    };
    let main = IDEAS.iter().find_map(|k| m.best_motifs.iter().find(|f| f.kind == *k));
    let why = main.map(|f| format!(" It {}", voice.phrase(&f.text))).unwrap_or_default();
    let mut sources = vec![Source { kind: SourceKind::Engine, label: format!("KataGo · {}", count_visits(best.visits)) }];
    sources.extend(main.and_then(|f| label(&f.kind)).map(|l| Source { kind: SourceKind::Board, label: l.into() }));
    Some(Hint { step: HintStep::Move, text: format!("{start}{why}"), area: None, point: Some(best.point.clone()), pv: best.pv.clone(), sources })
}

// --- Review ----------------------------------------------------------------------------------

/// One move of the finished game.
pub struct ReviewMove {
    pub facts: MoveFacts,
    pub phase: Phase,
    pub note: Note,
    /// The engine can judge it: not the pass that ends the game, for one.
    pub open: bool,
    /// The board after the move, as `Position::board_string` writes it.
    pub board: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub headline: String,
    pub moves: Vec<ReviewedMove>,
    pub phases: Vec<PhaseLoss>,
    pub practise: Option<Practise>,
    pub analysed: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewedMove { pub move_number: u32, pub note: Note, pub board: String }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhaseLoss {
    pub phase: Phase,
    pub from: u32,
    pub to: u32,
    /// Points lost by moves that count as slack or worse. Smaller losses may be the engine's own noise.
    pub lost: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Practise { pub title: String, pub text: String }

const WORST: usize = 5;

/// Looks back at a game: `side` is the one to review, None for both. `yours` when the person who
/// reads it played that side.
pub fn review(line: &[ReviewMove], side: Option<Color>, yours: bool) -> Review {
    let mine = |m: &&ReviewMove| side.is_none_or(|c| c == m.facts.color);
    let cost = |m: &ReviewMove| if m.facts.verdict >= Some(Verdict::Slack) { m.facts.loss.unwrap_or(0.0) } else { 0.0 };
    let mut phases: Vec<PhaseLoss> = vec![];
    for m in line {
        let (n, lost) = (m.facts.move_number, if mine(&m) { cost(m) } else { 0.0 });
        match phases.last_mut() {
            Some(p) if p.phase == m.phase => (p.to, p.lost) = (n, p.lost + lost),
            _ => phases.push(PhaseLoss { phase: m.phase, from: n, to: n, lost }),
        }
    }
    let total = line.iter().filter(mine).filter(|m| m.open || m.facts.verdict.is_some()).count();
    let analysed = line.iter().filter(mine).filter(|m| m.facts.verdict.is_some()).count();
    let mut mistakes: Vec<&ReviewMove> = line.iter().filter(mine).filter(|m| m.facts.verdict >= Some(Verdict::Mistake)).collect();
    let practise = theme(&mistakes, yours);
    mistakes.sort_by(|a, b| cost(b).total_cmp(&cost(a)));
    let large: f64 = mistakes.iter().map(|m| cost(m)).sum();
    let all: f64 = phases.iter().map(|p| p.lost).sum();
    Review {
        headline: headline(&mistakes, large, all - large, analysed, total, side.map(|c| if yours { "your".into() } else { format!("{}'s", name(c)) })),
        moves: mistakes.iter().take(WORST).map(|m| ReviewedMove { move_number: m.facts.move_number, note: m.note.clone(), board: m.board.clone() }).collect(),
        phases,
        practise,
        analysed: analysed as u32,
        total: total as u32,
    }
}

fn headline(mistakes: &[&ReviewMove], lost: f64, rest: f64, analysed: usize, total: usize, whose: Option<String>) -> String {
    if analysed == 0 {
        return "The engine has not checked this game yet.".into();
    }
    let so_far = if analysed < total { format!(" So far {analysed} of {total} moves are checked.") } else { String::new() };
    // The table of phases counts these too, so they are named beside the large ones.
    let smaller = if rest >= 1.0 { format!(" Smaller losses add up to {}{}.", if mistakes.is_empty() { "" } else { "another " }, points(rest)) } else { String::new() };
    if mistakes.is_empty() {
        // Moves that are not checked may well be mistakes, so nothing sounds like a result yet.
        let what = match whose.as_deref() {
            Some("your") => "No mistakes found".to_string(),
            Some(side) => format!("No mistakes found in {side} moves"),
            None => "No large mistakes found".into(),
        };
        return format!("{what}{}.{smaller}{so_far}", if analysed < total { " yet" } else { "" });
    }
    let n = mistakes.len();
    let moves = match whose {
        Some(whose) => format!("{} of {whose} moves", capital(&number(n))),
        None => format!("{} move{}", capital(&number(n)), if n > 1 { "s" } else { "" }),
    };
    let phase = mistakes[0].phase;
    let place = if n > 1 && mistakes.iter().all(|m| m.phase == phase) { format!(", all in the {}", phase_name(phase)) } else { String::new() };
    let sum = if n > 1 && place.is_empty() { " in all" } else { "" };
    format!("{moves} cost {}{sum}{place}.{smaller}{so_far}", points(lost))
}

fn phase_name(phase: Phase) -> &'static str {
    match phase { Phase::Opening => "opening", Phase::Middle => "middle game", Phase::Endgame | Phase::Finished => "endgame" }
}

/// The one thing at least two mistakes, and at least half of them, have in common.
fn theme(mistakes: &[&ReviewMove], yours: bool) -> Option<Practise> {
    let did = |m: &MoveFacts, kinds: &[&str]| m.motifs.iter().any(|f| kinds.contains(&f.kind.as_str()));
    let missed = |m: &MoveFacts, kinds: &[&str]| m.best_motifs.iter().any(|f| kinds.contains(&f.kind.as_str()));
    type Test<'a> = Box<dyn Fn(&MoveFacts) -> bool + 'a>;
    let themes: [(&str, &str, Test); 3] = [
        (
            "Count free points",
            if yours { "Before each move, look for stones with one or two free points, yours first." } else { "Before each move, look for stones with one or two free points, on both sides." },
            Box::new(|m| did(m, &["leftInAtari", "selfAtari", "ladderAgainst"]) || missed(m, &["saveFromAtari", "capture"])),
        ),
        (
            "Look for the cut",
            if yours { "Before you play elsewhere, ask whether one move can split your stones, or your opponent's." } else { "Before a move elsewhere, ask whether one move can split the stones of either side." },
            Box::new(|m| did(m, &["cuttingPoint"]) || missed(m, &["connect", "cut"])),
        ),
        (
            "Urgent before big",
            if yours { "The point you needed was also your opponent's best next move. Ask first where both sides want to play." } else { "The point that was needed was also the other side's best next move. Ask first where both sides want to play." },
            Box::new(|m| m.best.as_ref().is_some_and(|b| m.punish.first() == Some(&b.point) && b.point != m.point)),
        ),
    ];
    let (title, text, at) = themes
        .into_iter()
        .map(|(title, text, test)| (title, text, mistakes.iter().filter(|m| test(&m.facts)).map(|m| m.facts.move_number).collect::<Vec<_>>()))
        .filter(|(_, _, at)| at.len() >= 2 && at.len() * 2 >= mistakes.len())
        // `max_by_key` keeps the last of equals, and the first theme is the most basic.
        .rev()
        .max_by_key(|(_, _, at)| at.len())?;
    let moves: Vec<String> = at.iter().take(4).map(u32::to_string).collect();
    Some(Practise { title: title.into(), text: format!("{text} See moves {}.", list(&moves)) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phase::alone;
    use crate::types::Rules;

    #[test]
    fn a_word_is_explained_once_and_not_to_a_stronger_player() {
        let mut weak = Terms::new("12 kyu");
        assert!(weak.explain("It leaves a cutting point.", true).unwrap().starts_with("A cutting point"));
        assert_eq!(weak.explain("Another cutting point.", true), None);
        assert_eq!(weak.explain("KataGo took a look at Tokyo.", true), None, "a word inside a word is not the term");
        assert!(weak.explain("It takes a ko: wait.", true).is_some());
        let mut watching = Terms::new("");
        assert_eq!(watching.explain("It leaves a cutting point.", false).unwrap(), "A cutting point is an empty point where one move splits the stones in two.");
        for strong in ["9k", "3 dan", "1d", "7p"] {
            assert_eq!(Terms::new(strong).explain("In atari.", true), None, "{strong}");
        }
    }

    #[test]
    fn without_an_engine_a_hint_still_finds_stones_in_atari() {
        let board = "
            .........
            .........
            ....O....
            ...OX....
            ....O....
            .........
            .........
            .........
            .........";
        let p = Position::from_board(board, Rules::Japanese, 6.5, Color::Black).unwrap();
        let facts = crate::facts::position_facts(&p, None, &alone(&p, None));
        let at = |step| hint(step, &p, None, &facts, Some(Color::Black));
        assert_eq!(at(HintStep::Move).text, "[[F6]] saves your stone at [[E6]] from atari.");
        assert_eq!((at(HintStep::Idea).point, at(HintStep::Idea).text.contains("[[")), (None, false));
        // In somebody else's game nobody is "you".
        assert_eq!(hint(HintStep::Move, &p, None, &facts, None).text, "[[F6]] saves Black's stone at [[E6]] from atari.");
        assert_eq!(hint(HintStep::Idea, &p, None, &facts, None).text, "Black's stones there are in atari. Find the move that gives them more free points.");
        let empty = Position::new(9, Rules::Japanese, 6.5).unwrap();
        assert!(hint(HintStep::Move, &empty, None, &facts, None).text.starts_with("The engine has not looked"));
    }

    fn checked(ownership: Vec<f32>, score: f64, best: &str, visits: u32) -> Analysis {
        let first = crate::types::Candidate { point: best.into(), visits: 20, winrate: 0.5, score, loss: 0.0, pv: vec![best.into()] };
        Analysis { depth: Depth::Checked, network: "b18".into(), visits, winrate: 0.5, score, score_stdev: 1.0, candidates: vec![first], ownership, ownership_stdev: vec![] }
    }

    #[test]
    fn a_weakness_the_engine_does_not_mind_is_no_reason() {
        // Black's stone at C7 is in atari, and Black plays H2 instead of saving it.
        let board = "
            .........
            ..O......
            .OX......
            ..O......
            .........
            .........
            .........
            .........
            .........";
        let p = Position::from_board(board, Rules::Japanese, 6.5, Color::Black).unwrap();
        let note = |held: f32, best: &str, reply: &str| {
            let mut map = vec![0.0; 81];
            map[2 * 9 + 2] = held;
            let (b, a) = (checked(vec![0.0; 81], 0.0, best, 40), checked(map, -7.0, reply, 40));
            let m = crate::facts::move_facts(&p, Color::Black, "H2", Some(&b), Some(&a), &Default::default());
            assert_eq!(m.verdict, Some(Verdict::Mistake));
            move_note(&m, &Scene { before: &p, before_analysis: Some(&b), after_analysis: Some(&a), you: Some(Color::Black) }, &mut Terms::new("1d")).text
        };
        let blames = "It leaves your stone at [[C7]] in atari.";
        assert!(note(0.0, "D7", "D7").contains(blames));
        assert!(!note(0.99, "D7", "G7").contains(blames), "the engine holds the stone for safe and plays elsewhere");
        assert!(!note(0.0, "G7", "G7").contains(blames), "the engine's own move leaves it too");
    }

    /// What the coach says to Black, who loses 7 points at `at`, where `best` was better and `reply` follows.
    fn told(board: &str, at: &str, best: &str, reply: &str, maps: [Vec<f32>; 2]) -> String {
        let p = Position::from_board(board, Rules::Japanese, 6.5, Color::Black).unwrap();
        let [was, is] = maps;
        let (b, a) = (checked(was, 0.0, best, 40), checked(is, -7.0, reply, 40));
        let m = crate::facts::move_facts(&p, Color::Black, at, Some(&b), Some(&a), &Default::default());
        move_note(&m, &Scene { before: &p, before_analysis: Some(&b), after_analysis: Some(&a), you: Some(Color::Black) }, &mut Terms::new("1d")).text
    }

    #[test]
    fn a_plain_blunder_gets_a_plain_reason() {
        let maps = || [vec![0.0; 81], vec![0.0; 81]];
        let few = "
            .........
            .........
            ......O..
            .........
            .........
            .........
            ..X......
            .........
            .........";
        let pass = told(few, "pass", "E5", "E5", maps());
        assert!(pass.contains("A pass gives your opponent two moves in a row.") && pass.contains("both sides want"), "{pass}");
        let corner = told(few, "J1", "C7", "E5", maps());
        assert!(corner.contains("A lone stone on the edge has few free points and surrounds nothing, and large areas are still open. More was at stake in the upper left."), "{corner}");
        assert!(!corner.contains("C7") && !pass.contains("E5"));
        // Close by, the part of the board says nothing new.
        let near = told(few, "E4", "E5", "C6", maps());
        assert!(near.ends_with("KataGo sees about 7 points more in another move close by."), "{near}");
    }

    #[test]
    fn a_missed_cut_is_the_reason_and_stays_without_its_point() {
        let board = "
            .........
            .........
            ..OX.....
            ...O.....
            .........
            .........
            .........
            .........
            .........";
        let text = told(board, "H2", "C6", "H8", [vec![0.0; 81], vec![0.0; 81]]);
        assert!(text.contains("There was a move that cuts your opponent's stones apart.") && !text.contains("C6"), "{text}");
    }

    #[test]
    fn a_cut_the_opponent_does_not_go_for_is_no_reason() {
        let board = "
            .........
            ...X.....
            ...XO....
            ....X....
            ..O.X....
            .........
            .........
            .........
            .........";
        let blames = "It leaves a cutting point";
        let at = |reply: &str| told(board, "E4", "H2", reply, [vec![0.0; 81], vec![0.0; 81]]);
        assert!(at("D6").contains(blames), "{}", at("D6"));
        assert!(!at("G2").contains(blames), "{}", at("G2"));
    }

    #[test]
    fn stones_far_from_the_move_are_left_out() {
        let board = "
            .........
            .X.......
            .........
            .........
            .........
            .........
            .........
            .......X.
            .........";
        let mut safe = vec![0.0; 81];
        (safe[9 + 1], safe[7 * 9 + 7]) = (0.9, 0.9);
        let text = told(board, "G3", "G2", "E5", [safe, vec![0.0; 81]]);
        assert!(text.contains("much less safe") && !text.contains("B8"), "{text}");
    }

    #[test]
    fn a_sound_move_is_never_said_to_fill_ground_that_was_already_won() {
        let (own, bare) = (vec![1.0; 81], Position::new(9, Rules::Japanese, 6.5).unwrap());
        let b = checked(own.clone(), 5.0, "E5", 40);
        let m = crate::facts::move_facts(&bare, Color::Black, "E5", Some(&b), Some(&checked(own, 5.0, "C3", 40)), &Default::default());
        let text = move_note(&m, &Scene { before: &bare, before_analysis: Some(&b), after_analysis: None, you: None }, &mut Terms::new("1d")).text;
        assert_eq!(text, "[[E5]] adds a stone in the centre. It gives nothing away.");
    }
}
