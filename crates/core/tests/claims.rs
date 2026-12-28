//! The claim check on some six hundred sentences a model might write about one board. `data/claims.txt`
//! lists them under "== board true" or "== board false": what is true must stay and what is false must go.
use sidestone_core::board::{Point, Position};
use sidestone_core::check::{Known, Loss, Proof, Seen, check};
use sidestone_core::types::{Color, Rules};

/// The mockup's position with a black stone in atari at C3. The person plays Black.
fn position() -> Position {
    let mut p = Position::new(19, Rules::Japanese, 6.5).unwrap();
    for (stones, color) in [("S15 S14 R14 R13 R17 Q16 C3", Color::Black), ("Q15 R15 Q14 Q13 R12 C4 B3 D3", Color::White)] {
        for s in stones.split(' ') {
            p.set_up(Point::from_gtp(s, 19).unwrap(), Some(color)).unwrap();
        }
    }
    p
}

/// Black has just lost points with S14.
fn proof(before: (f64, f64), now: (f64, f64)) -> Proof {
    Proof {
        now: Seen { scores: vec![now.0], winrates: vec![now.1] },
        before: Seen { scores: vec![before.0], winrates: vec![before.1] },
        losses: vec![Loss { color: Some(Color::Black), points: before.0 - now.0, at: "S14".into(), number: Some(99), asked: true }],
        land: [vec![62.3], vec![62.3 - now.0]],
        ..Proof::default()
    }
}

#[test]
fn true_sentences_stay_and_false_ones_go() {
    let position = position();
    let allowed = position.points().map(|p| p.gtp(19)).collect();
    let blunder = proof((12.9, 0.95), (3.7, 0.764));
    // White took a stone at R16 with the last move.
    let taken = Proof { taken: vec![("R16".into(), Color::Black)], ..blunder.clone() };
    // The lead went over to White.
    let turned = proof((5.0, 0.70), (-8.0, 0.22));
    let (mut proof, mut stays, mut seen, mut wrong) = (&blunder, true, 0, vec![]);
    for line in include_str!("data/claims.txt").lines() {
        if let Some((board, truth)) = line.strip_prefix("== ").and_then(|h| h.split_once(' ')) {
            proof = match board { "blunder" => &blunder, "taken" => &taken, "turned" => &turned, _ => panic!("{line}") };
            stays = truth == "true";
            continue;
        }
        let known = Known { position: &position, allowed: &allowed, proof, you: Some(Color::Black) };
        seen += 1;
        let checked = check(line, &known);
        if (checked.removed == 0) != stays || checked.unread {
            wrong.push(line);
        }
    }
    assert!(seen > 600, "{seen}");
    assert!(wrong.is_empty(), "{wrong:#?}");
}
