//! The rules, the phases and the notes on real games. `data/games.txt` holds five lines a game: size,
//! set-up stones, moves, captures as "move:stones" and the final board, the last two from sgfmill.
//! `signals.txt` is the open share and score spread KataGo's small network gave for each position of
//! two of them, and `move99.json` the strong network's analyses around one mistake.
use sidestone_core::board::{Position, parse_move};
use sidestone_core::check::{Known, Numbers, check};
use sidestone_core::coach::{HintStep, ReviewMove, Scene, Terms, better_move, hint, move_note, review};
use sidestone_core::facts::{Thresholds, move_facts, position_facts};
use sidestone_core::phase::{PhaseTracker, Signals, alone, along};
use sidestone_core::types::{Analysis, Color, Depth, Phase, Rules, Verdict};
use std::collections::{HashMap, HashSet};

struct Game {
    start: Position,
    moves: Vec<(Color, String)>,
    captures: HashMap<usize, usize>,
    board: String,
}

fn play(text: &str) -> (Color, String) {
    (if text.starts_with('B') { Color::Black } else { Color::White }, text[1..].to_string())
}

fn games() -> Vec<Game> {
    let lines: Vec<&str> = include_str!("data/games.txt").lines().collect();
    lines
        .chunks(5)
        .map(|g| {
            let size = g[0].parse().unwrap();
            let mut start = Position::new(size, Rules::Japanese, 6.5).unwrap();
            for (c, p) in g[1].split(' ').filter(|s| *s != "-").map(play) {
                start.set_up(parse_move(&p, size).unwrap().unwrap(), Some(c)).unwrap();
            }
            let captures = g[3].split_whitespace().map(|c| c.split_once(':').unwrap()).map(|(m, n)| (m.parse().unwrap(), n.parse().unwrap())).collect();
            Game { start, moves: g[2].split(' ').map(play).collect(), captures, board: g[4].into() }
        })
        .collect()
}

fn positions(g: &Game) -> Vec<Position> {
    let mut all = vec![g.start.clone()];
    for (c, p) in &g.moves {
        let mut next = all.last().unwrap().clone();
        next.play(*c, parse_move(p, next.size()).unwrap()).unwrap();
        all.push(next);
    }
    all
}

/// The OGS game the mockups show, and its move 99.
const PLAYED: usize = 4;

fn around_99() -> (Position, Analysis, Analysis) {
    let mut data: HashMap<String, Analysis> = serde_json::from_str(include_str!("data/move99.json")).unwrap();
    let before = positions(&games()[PLAYED]).swap_remove(98);
    (before, data.remove("98").unwrap(), data.remove("99").unwrap())
}

#[test]
fn every_move_captures_what_sgfmill_says() {
    let games = games();
    assert_eq!(games.len(), 7);
    for g in &games {
        let mut p = g.start.clone();
        for (i, (c, at)) in g.moves.iter().enumerate() {
            let taken = p.play(*c, parse_move(at, p.size()).unwrap()).unwrap_or_else(|e| panic!("move {} {at}: {e}", i + 1));
            assert_eq!(taken.len(), g.captures.get(&(i + 1)).copied().unwrap_or(0), "move {} {at}", i + 1);
        }
        assert_eq!(p.board_string(), g.board);
        let total: usize = g.captures.values().sum();
        assert_eq!((p.captures(Color::Black) + p.captures(Color::White)) as usize, total);
    }
}

#[test]
fn a_game_goes_through_its_phases_once_and_about_where_a_reader_would_say() {
    for (game, name) in [(PLAYED, "play"), (2, "shusaku")] {
        let positions = positions(&games()[game]);
        let numbers = include_str!("data/signals.txt").lines().filter(|l| l.starts_with(name)).map(|l| l.split(' ').skip(1).map(|v| v.parse::<f64>().unwrap()).collect::<Vec<_>>());
        let mut tracker = PhaseTracker::default();
        let mut changes = vec![];
        let mut last = Phase::Opening;
        for (p, n) in positions.iter().zip(numbers) {
            let signals = Signals { undecided: Some(n[0]), spread: Some(n[1]), ..Signals::read(p, None) };
            let phase = tracker.advance(&signals, p.move_number());
            if phase != last {
                changes.push((phase, p.move_number()));
                last = phase;
            }
        }
        // Both a noisy fight at move 192 and a ko late in the older game must not turn it back.
        assert_eq!(changes.iter().map(|c| c.0).collect::<Vec<_>>(), [Phase::Middle, Phase::Endgame], "{name}: {changes:?}");
        assert!((40..=70).contains(&changes[0].1) && (195..=225).contains(&changes[1].1), "{name}: {changes:?}");

        let alone: Vec<Phase> = along(positions.iter().map(|p| (p, None))).into_iter().map(|r| r.phase).collect();
        assert_eq!((alone[20], alone[120], alone[250]), (Phase::Opening, Phase::Middle, Phase::Endgame), "{name} without an engine");
    }
    let played = positions(&games()[PLAYED]);
    assert_eq!(along(played.iter().map(|p| (p, None))).last().unwrap().phase, Phase::Finished, "it ends with two passes");
}

#[test]
fn a_mistake_is_explained_without_giving_the_better_move_away() {
    let (p, before, after) = around_99();
    let m = move_facts(&p, Color::Black, "S14", Some(&before), Some(&after), &Thresholds::default());
    assert_eq!(m.verdict, Some(Verdict::Mistake));
    assert!((m.loss.unwrap() - 9.13).abs() < 0.05);
    assert_eq!((m.best.as_ref().unwrap().point.as_str(), m.punish[0].as_str()), ("R16", "R16"));

    let scene = Scene { before: &p, before_analysis: Some(&before), after_analysis: Some(&after), you: Some(Color::Black) };
    let note = move_note(&m, &scene, &mut Terms::new("12k"));
    assert_eq!(note.title, "Mistake · 9 points");
    assert!(note.text.contains("Your four stones at [[S14]] are much less safe now."), "{}", note.text);
    assert!(!note.text.contains("R16"), "{}", note.text);
    assert_eq!(note.sources[0].label, "KataGo · B+12.9 to B+3.7");
    assert!(better_move(&m, Some(Color::Black)).unwrap().text.starts_with("[[R16]] was better, by about 9 points."));
}

#[test]
fn there_is_no_verdict_without_two_checked_analyses_by_one_network() {
    let (p, before, after) = around_99();
    let judge = |b: &Analysis, a: Option<&Analysis>, at: &str| move_facts(&p, Color::Black, at, Some(b), a, &Thresholds::default());
    let quick = Analysis { depth: Depth::Quick, ..before.clone() };
    let other = Analysis { network: "b28".into(), ..before.clone() };
    for m in [judge(&quick, Some(&after), "S14"), judge(&other, Some(&after), "S14"), judge(&before, None, "S14")] {
        assert_eq!((m.verdict, m.loss, m.score_before), (None, None, None));
    }
    // The engine's own first choice is not a mistake, even when the next look is less rosy.
    assert_eq!(judge(&before, Some(&after), "R16").verdict, Some(Verdict::Best));
    // At four visits the estimate moves by more than this loss.
    let shallow = Analysis { visits: 4, score_stdev: 40.0, ..after.clone() };
    assert_eq!(judge(&before, Some(&shallow), "S14").verdict, Some(Verdict::Good));
    let better = Analysis { score: before.score + 5.0, ..after.clone() };
    assert_eq!(judge(&before, Some(&better), "S14").loss, Some(0.0));
}

#[test]
fn position_facts_agree_with_the_score_and_keep_the_move_hidden() {
    let (p, before, _) = around_99();
    let phase = alone(&p, Some(&before));
    let f = position_facts(&p, Some(&before), &phase);
    let (black, white) = (f.black_points.unwrap(), f.white_points.unwrap());
    assert!((black - white - before.score).abs() < 1e-9 && black > 30.0 && white > 30.0);
    let names: Vec<&str> = f.opportunities.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Upper right", "Lower side", "Upper left"]);
    assert_ne!(f.opportunities[0].center, "R16");
    for step in [HintStep::Area, HintStep::Idea] {
        let h = hint(step, &p, Some(&before), &f, Some(Color::Black));
        assert!(h.point.is_none() && h.pv.is_empty() && !h.text.contains("R16"), "{}", h.text);
    }
    assert_eq!(hint(HintStep::Move, &p, Some(&before), &f, Some(Color::Black)).point.as_deref(), Some("R16"));

    // One side with nothing left still adds up, and never has fewer than no points.
    let lost = Analysis { score: 200.0, ..before.clone() };
    let f = position_facts(&p, Some(&lost), &phase);
    assert_eq!(f.white_points, Some(0.0));
    assert!((f.black_points.unwrap() - 200.0).abs() < 1e-9);
}

/// Runs the coach over whole games with no engine, and reads its notes back through the claim check:
/// two separate pieces of code must agree about every stone they name.
#[test]
fn notes_from_the_board_alone_are_true_for_every_move() {
    for g in games() {
        let positions = positions(&g);
        let size = g.start.size();
        let allowed: HashSet<String> = positions[0].points().map(|p| p.gtp(size)).collect();
        let mut terms = Terms::new("2 dan");
        for (p, (c, at)) in positions.iter().zip(&g.moves) {
            let m = move_facts(p, *c, at, None, None, &Thresholds::default());
            let note = move_note(&m, &Scene { before: p, before_analysis: None, after_analysis: None, you: None }, &mut terms);
            assert!(m.verdict.is_none() && !note.text.is_empty());
            // Before the move, so that captured stones are still there. The move itself is not.
            let text = note.text.replacen(&format!("[[{at}]]"), "The move", 1);
            let known = Known { position: p, allowed: &allowed, numbers: &Numbers::default(), you: None };
            let checked = check(&text, &known);
            assert_eq!(checked.removed, 0, "move {}: {text}", m.move_number);
        }
    }
}

#[test]
fn a_review_counts_only_what_the_engine_checked() {
    let (p, before, after) = around_99();
    let scene = Scene { before: &p, before_analysis: Some(&before), after_analysis: Some(&after), you: Some(Color::Black) };
    let entry = |number: u32, judged: bool, phase| {
        let pair = judged.then_some((&before, &after));
        let mut facts = move_facts(&p, Color::Black, "S14", pair.map(|x| x.0), pair.map(|x| x.1), &Thresholds::default());
        facts.move_number = number;
        let note = move_note(&facts, &scene, &mut Terms::new("1d"));
        ReviewMove { facts, phase, note, board: p.board_string() }
    };
    let one = review(&[entry(1, false, Phase::Opening), entry(99, true, Phase::Middle)], Some(Color::Black));
    assert_eq!((one.analysed, one.total, one.moves.len()), (1, 2, 1));
    assert_eq!(one.headline, "One of your moves cost 9 points. So far 1 of 2 moves are checked.");
    assert_eq!(one.practise, None, "one mistake is no habit");
    assert_eq!(one.phases.iter().map(|p| p.lost.round()).collect::<Vec<_>>(), [0.0, 9.0]);

    let two = review(&[entry(99, true, Phase::Middle), entry(123, true, Phase::Middle)], Some(Color::Black));
    assert_eq!(two.headline, "Two of your moves cost 18 points, all in the middle game.");
    assert_eq!(two.practise.unwrap().title, "Urgent before big");
    assert_eq!(review(&[entry(99, true, Phase::Middle)], Some(Color::White)).total, 0);
}
