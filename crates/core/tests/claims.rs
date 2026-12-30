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

/// In a record, or when two people share the conversation, nobody knows who "you" is.
#[test]
fn a_sentence_about_you_has_to_be_true_for_either_side_when_nobody_is_you() {
    let position = position();
    let allowed = position.points().map(|p| p.gtp(19)).collect();
    let proof = proof((12.9, 0.95), (3.7, 0.764));
    let known = Known { position: &position, allowed: &allowed, proof: &proof, you: None };
    for gone in [
        "You are ahead by about 4 points.",
        "You are behind by about 4 points.",
        "You're winning.",
        "Your opponent is ahead.",
        "The opponent leads by 3.7 points.",
        "They're ahead by 3.7 points.",
        "The game is lost.",
        "Your stone at C3 is in atari.",
        "Your stones at Q15 and R15 are weak.",
        "You lost about 9 points with S14.",
        "Your chance is still 76%.",
        "Your move at S14 cost you 9 points.",
        "White is ahead by about 4 points.",
        "White is solid on the right, and they lead by about 4 points.",
        "White is fine: they are ahead by about 4 points.",
        "White is doing well, and they are winning.",
        "White has the stronger stones, so they are ahead.",
        "Black played S14, but the opponent is ahead by 3.7 points.",
        "Black's opponent leads by 3.7 points.",
        "White played Q15, and they lost about 9 points.",
        "Black has a hard time: they are behind by about 4 points.",
        "White answers Black at R15, and they lead by about 4 points.",
        "White can press the opponent's stones at Q15.",
        "As White, you are ahead by about 4 points.",
        "If you are White, you are ahead.",
        "If you are Black, you are behind by about 4 points.",
        "If you are playing White, your opponent is behind by about 4 points.",
        "The game is lost, but not over.",
        "You are Black, and you are ahead by about 4 points.",
        "White's stone at C3 is in atari.",
    ] {
        assert_eq!(check(gone, &known).removed, 1, "{gone}");
    }
    for stays in [
        "Black is ahead by about 4 points.",
        "White is behind, but not by much.",
        "Black's stone at C3 is in atari.",
        "Black lost about 9 points with S14.",
        "Black's chance is still 76%.",
        "White can press the opponent's stones at S14 and R14.",
        "The game is not lost.",
        "The game is not won yet.",
        "The game is far from lost.",
        "You can fight on: the game is not lost.",
        "As Black, you are ahead by about 4 points.",
        "You are ahead by about 4 points as Black.",
        "If you are Black, you are ahead by about 4 points.",
        "If you are playing White, you are behind by about 4 points.",
        "If you are Black, you are ahead by about 4 points; if you are White, you are behind by about 4 points.",
        "Black is solid on the right, and they lead by about 4 points.",
        "Black played S14, and it cost them about 9 points.",
        "White is behind by about 4 points, so they need to fight.",
        "White's opponent leads by 3.7 points.",
        "White is thin, and the opponent is ahead by 3.7 points.",
        "White looked at the stones at S14 and R14: they are connected.",
        "White cut at Q15, but S14 and S15 are black and they are connected.",
        "You can look at R16 first: both sides want it.",
        "If you pass, White takes C3.",
        "You asked about R16: it is the point both sides want.",
        "S14 lost about 9 points.",
        "When you are ahead, play simple moves. [[model]]",
    ] {
        assert_eq!(check(stays, &known).removed, 0, "{stays}");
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
