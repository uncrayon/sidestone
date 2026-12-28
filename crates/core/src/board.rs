//! The rules of Go for boards from 2x2 to 19x19: set-up stones, captures, ko, superko and suicide.
//! A `Position` is small and cheap to clone, so undo is keeping the earlier one or replaying the line.
use crate::types::{Color, Line, Rules};
use thiserror::Error;

/// Column letters as the board shows them: no I.
const COLUMNS: &[u8; 19] = b"ABCDEFGHJKLMNOPQRST";

/// A point of the board, `x` from the left and `y` from the top, both from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point {
    pub y: u8,
    pub x: u8,
}

impl Point {
    pub fn new(x: u8, y: u8) -> Self {
        Self { y, x }
    }

    /// Reads "S14" or "s14". None when it is not a point of a board of this size.
    pub fn from_gtp(text: &str, size: u8) -> Option<Self> {
        let (&column, row) = text.as_bytes().split_first()?;
        let x = COLUMNS.iter().position(|&c| c == column.to_ascii_uppercase())? as u8;
        if row.is_empty() || row.len() > 2 || row[0] == b'0' || !row.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let row = row.iter().fold(0, |n, d| n * 10 + (d - b'0'));
        (x < size && (1..=size).contains(&row)).then(|| Self { x, y: size - row })
    }

    pub fn gtp(self, size: u8) -> String {
        format!("{}{}", COLUMNS[self.x as usize] as char, size - self.y)
    }

    /// Steps along the longer axis: 1 for every touching point, diagonals included.
    pub fn distance(self, other: Self) -> u8 {
        self.x.abs_diff(other.x).max(self.y.abs_diff(other.y))
    }

    /// 1 on the edge, 2 next to it, and so on.
    pub fn line(self, size: u8) -> u8 {
        1 + self.x.min(self.y).min(size - 1 - self.x).min(size - 1 - self.y)
    }

    /// The two to four points a line of the board joins to this one.
    pub fn neighbours(self, size: u8) -> impl Iterator<Item = Self> {
        self.around([(1, 0), (-1, 0), (0, 1), (0, -1)], size)
    }

    pub fn diagonals(self, size: u8) -> impl Iterator<Item = Self> {
        self.around([(1, 1), (1, -1), (-1, 1), (-1, -1)], size)
    }

    fn around(self, steps: [(i8, i8); 4], size: u8) -> impl Iterator<Item = Self> {
        steps.into_iter().filter_map(move |(dx, dy)| {
            let (x, y) = (self.x.checked_add_signed(dx)?, self.y.checked_add_signed(dy)?);
            (x < size && y < size).then_some(Self { x, y })
        })
    }
}

/// Reads a move as GTP writes it: `Some(None)` is a pass, `None` is not a move on this board.
pub fn parse_move(text: &str, size: u8) -> Option<Option<Point>> {
    if text.eq_ignore_ascii_case("pass") { Some(None) } else { Point::from_gtp(text, size).map(Some) }
}

/// Why a move is not allowed. The text is for the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PlayError {
    #[error("That point is not on this board.")]
    OffBoard,
    #[error("There is already a stone there.")]
    Occupied,
    #[error("That stone would have no free point next to it.")]
    Suicide,
    #[error("Ko: play somewhere else before you take back.")]
    Ko,
    #[error("That would repeat an earlier position.")]
    Superko,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LineError {
    #[error("Boards from 2x2 to 19x19 only, not {0}x{0}.")]
    Size(u8),
    #[error("Set-up stone at {0}: {1}")]
    Setup(String, PlayError),
    #[error("Move {0} at {1}: {2}")]
    Move(usize, String, PlayError),
}

/// Stones of one colour joined along the lines, and the empty points next to them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    pub color: Color,
    pub stones: Vec<Point>,
    pub liberties: Vec<Point>,
}

/// How far a rule set lets a position come back. As KataGo reads the rule sets, so that the board
/// and the engine never disagree about what may be played.
#[derive(Clone, Copy, PartialEq)]
enum Repeat {
    Ko,
    Positional,
    Situational,
}

fn repeat_rule(rules: Rules) -> Repeat {
    match rules {
        Rules::Japanese | Rules::Korean | Rules::Chinese => Repeat::Ko,
        Rules::TrompTaylor => Repeat::Positional,
        Rules::Aga | Rules::NewZealand => Repeat::Situational,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    size: u8,
    rules: Rules,
    komi: f64,
    cells: Vec<Option<Color>>,
    to_play: Color,
    ko: Option<Point>,
    /// Stones each side has captured: Black's count first.
    captures: [u32; 2],
    move_number: u32,
    passes: u32,
    last: Option<Option<Point>>,
    hash: u64,
    /// Every position so far with the side that was to play, for superko.
    seen: Vec<(u64, Color)>,
}

impl Position {
    /// An empty board. None unless the size is from 2 to 19.
    pub fn new(size: u8, rules: Rules, komi: f64) -> Option<Self> {
        (2..=19).contains(&size).then(|| Self {
            size,
            rules,
            komi,
            cells: vec![None; size as usize * size as usize],
            to_play: Color::Black,
            ko: None,
            captures: [0; 2],
            move_number: 0,
            passes: 0,
            last: None,
            hash: 0,
            seen: vec![(0, Color::Black)],
        })
    }

    /// The position at the end of a line. Every move must be legal.
    pub fn from_line(line: &Line) -> Result<Self, LineError> {
        let mut p = Self::new(line.size, line.rules, line.komi).ok_or(LineError::Size(line.size))?;
        for s in &line.setup {
            let fail = |e| LineError::Setup(s.point.clone(), e);
            let at = Point::from_gtp(&s.point, p.size).ok_or_else(|| fail(PlayError::OffBoard))?;
            p.set_up(at, Some(s.color)).map_err(fail)?;
        }
        p.set_to_play(line.moves.first().map_or(line.to_play, |m| m.color));
        for (i, m) in line.moves.iter().enumerate() {
            let at = parse_move(&m.point, p.size).ok_or(PlayError::OffBoard);
            at.and_then(|at| p.play(m.color, at)).map_err(|e| LineError::Move(i + 1, m.point.clone(), e))?;
        }
        p.set_to_play(line.to_play);
        Ok(p)
    }

    pub fn size(&self) -> u8 { self.size }
    pub fn rules(&self) -> Rules { self.rules }
    pub fn komi(&self) -> f64 { self.komi }
    pub fn to_play(&self) -> Color { self.to_play }
    /// Moves and passes played, set-up stones not counted.
    pub fn move_number(&self) -> u32 { self.move_number }
    /// Passes in a row at the end of the line.
    pub fn passes(&self) -> u32 { self.passes }
    /// The last move: `Some(None)` is a pass, `None` means nothing was played yet.
    pub fn last_move(&self) -> Option<Option<Point>> { self.last }
    /// The point the side to move may not retake at once.
    pub fn ko(&self) -> Option<Point> { self.ko }
    /// How many stones this side has captured.
    pub fn captures(&self, by: Color) -> u32 { self.captures[by as usize] }

    pub fn at(&self, p: Point) -> Option<Color> {
        self.cells[self.index(p)]
    }

    /// Row by row from the top left, as KataGo orders an ownership map.
    pub fn index(&self, p: Point) -> usize {
        p.y as usize * self.size as usize + p.x as usize
    }

    pub fn points(&self) -> impl Iterator<Item = Point> + use<> {
        let size = self.size;
        (0..size).flat_map(move |y| (0..size).map(move |x| Point { x, y }))
    }

    pub fn stone_count(&self) -> usize {
        self.cells.iter().flatten().count()
    }

    /// "." empty, "X" Black, "O" White, row by row from the top left.
    pub fn board_string(&self) -> String {
        self.cells.iter().map(|c| match c { None => '.', Some(Color::Black) => 'X', Some(Color::White) => 'O' }).collect()
    }

    /// Reads such a string, with or without white space between rows. For a position without a history.
    pub fn from_board(board: &str, rules: Rules, komi: f64, to_play: Color) -> Option<Self> {
        let cells: Vec<Option<Color>> = board
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| match c { '.' => Some(None), 'X' => Some(Some(Color::Black)), 'O' => Some(Some(Color::White)), _ => None })
            .collect::<Option<_>>()?;
        let size = (2..=19u8).find(|&n| n as usize * n as usize == cells.len())?;
        let mut p = Self::new(size, rules, komi)?;
        for at in p.points() {
            p.put(at, cells[p.index(at)]);
        }
        p.set_to_play(to_play);
        Some(p)
    }

    /// Places or removes a set-up stone. Nothing is captured and no move is counted.
    pub fn set_up(&mut self, p: Point, stone: Option<Color>) -> Result<(), PlayError> {
        if p.x >= self.size || p.y >= self.size {
            return Err(PlayError::OffBoard);
        }
        self.put(p, stone);
        self.ko = None;
        self.seen = vec![(self.hash, self.to_play)];
        Ok(())
    }

    pub fn set_to_play(&mut self, color: Color) {
        if color != self.to_play {
            self.to_play = color;
            self.ko = None;
            self.seen.push((self.hash, color));
        }
    }

    /// Plays a stone, or passes with None. Returns the captured stones. A refused move changes nothing.
    /// `color` may differ from `to_play`: records hold two moves in a row by one side.
    pub fn play(&mut self, color: Color, at: Option<Point>) -> Result<Vec<Point>, PlayError> {
        self.play_with(color, at, true)
    }

    /// As `play`, but lets a ko, a repeated position or a suicide pass, which records do contain.
    pub fn play_record(&mut self, color: Color, at: Option<Point>) -> Result<Vec<Point>, PlayError> {
        self.play_with(color, at, false)
    }

    pub fn is_legal(&self, color: Color, p: Point) -> bool {
        self.clone().play(color, Some(p)).is_ok()
    }

    fn play_with(&mut self, color: Color, at: Option<Point>, strict: bool) -> Result<Vec<Point>, PlayError> {
        let Some(p) = at else {
            self.finish(color, None, None);
            self.passes += 1;
            return Ok(vec![]);
        };
        if p.x >= self.size || p.y >= self.size {
            return Err(PlayError::OffBoard);
        }
        if self.at(p).is_some() {
            return Err(PlayError::Occupied);
        }
        if strict && self.ko == Some(p) && color == self.to_play {
            return Err(PlayError::Ko);
        }
        self.put(p, Some(color));
        let mut captured = vec![];
        for n in p.neighbours(self.size) {
            if self.at(n) == Some(color.other())
                && let Some(c) = self.chain(n)
                && c.liberties.is_empty()
            {
                c.stones.iter().for_each(|&s| self.put(s, None));
                captured.extend(c.stones);
            }
        }
        let own = self.chain(p).expect("a stone was just placed here");
        let suicide = own.liberties.is_empty();
        if suicide {
            // Taking off a single stone changes nothing, so no rule set allows it.
            let allowed = own.stones.len() > 1 && matches!(self.rules, Rules::NewZealand | Rules::TrompTaylor);
            if strict && !allowed {
                self.put(p, None);
                return Err(PlayError::Suicide);
            }
            own.stones.iter().for_each(|&s| self.put(s, None));
        }
        if strict {
            let next = color.other();
            let repeats = match repeat_rule(self.rules) {
                Repeat::Ko => false,
                Repeat::Positional => self.seen.iter().any(|s| s.0 == self.hash),
                Repeat::Situational => self.seen.contains(&(self.hash, next)),
            };
            if repeats {
                if suicide {
                    own.stones.iter().for_each(|&s| self.put(s, Some(color)));
                }
                self.put(p, None);
                captured.iter().for_each(|&s| self.put(s, Some(color.other())));
                return Err(PlayError::Superko);
            }
        }
        let ko = match captured[..] {
            [taken] if own.stones.len() == 1 && own.liberties == [taken] => Some(taken),
            _ => None,
        };
        self.captures[color as usize] += captured.len() as u32;
        if suicide {
            self.captures[color.other() as usize] += own.stones.len() as u32;
        }
        self.passes = 0;
        self.finish(color, Some(p), ko);
        Ok(captured)
    }

    fn finish(&mut self, color: Color, at: Option<Point>, ko: Option<Point>) {
        self.ko = ko;
        self.last = Some(at);
        self.move_number += 1;
        self.to_play = color.other();
        self.seen.push((self.hash, self.to_play));
    }

    /// A copy for reading ahead: no history, and only the simple ko rule.
    pub(crate) fn for_reading(&self) -> Self {
        Self { rules: Rules::Japanese, seen: vec![], ..self.clone() }
    }

    fn put(&mut self, p: Point, stone: Option<Color>) {
        let i = self.index(p);
        for c in [self.cells[i], stone].into_iter().flatten() {
            self.hash ^= stone_hash(i, c);
        }
        self.cells[i] = stone;
    }

    /// The chain the stone at this point belongs to. None on an empty point.
    pub fn chain(&self, p: Point) -> Option<Chain> {
        let color = self.at(p)?;
        let mut seen = [false; 361];
        seen[self.index(p)] = true;
        let (mut stones, mut liberties, mut next) = (vec![p], vec![], 0);
        while let Some(&s) = stones.get(next) {
            next += 1;
            for n in s.neighbours(self.size) {
                if std::mem::replace(&mut seen[self.index(n)], true) {
                    continue;
                }
                match self.at(n) {
                    None => liberties.push(n),
                    Some(c) if c == color => stones.push(n),
                    Some(_) => {}
                }
            }
        }
        stones.sort();
        liberties.sort();
        Some(Chain { color, stones, liberties })
    }

    /// Every chain on the board, in reading order of its first stone.
    pub fn chains(&self) -> Vec<Chain> {
        let mut seen = [false; 361];
        let mut chains = vec![];
        for p in self.points() {
            if !seen[self.index(p)]
                && let Some(c) = self.chain(p)
            {
                c.stones.iter().for_each(|&s| seen[self.index(s)] = true);
                chains.push(c);
            }
        }
        chains
    }

    /// The different chains of one colour next to a point.
    pub fn chains_beside(&self, p: Point, color: Color) -> Vec<Chain> {
        let mut found: Vec<Chain> = vec![];
        for n in p.neighbours(self.size) {
            if self.at(n) == Some(color) && !found.iter().any(|c| c.stones.contains(&n)) {
                found.extend(self.chain(n));
            }
        }
        found
    }
}

/// A fixed random-looking number for each stone on each point (splitmix64).
fn stone_hash(index: usize, color: Color) -> u64 {
    let mut z = (index as u64 * 2 + color as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Color::{Black, White};

    fn board(rows: &str, rules: Rules) -> Position {
        Position::from_board(rows, rules, 6.5, Black).unwrap()
    }

    #[test]
    fn points_are_written_without_i_and_from_the_bottom() {
        let s14 = Point::from_gtp("S14", 19).unwrap();
        assert_eq!((s14.x, s14.y), (17, 5));
        assert_eq!(Point::from_gtp("j1", 9).unwrap().gtp(9), "J1");
        for bad in ["I5", "A0", "A20", "T1x", "A01", "", "A", "Z3"] {
            assert_eq!(Point::from_gtp(bad, 19), None, "{bad}");
        }
        assert_eq!(Point::from_gtp("K10", 9), None);
    }

    const KO: &str = ".XO..  X.XO.  .XO..  .....  .....";

    fn at(text: &str) -> Option<Point> {
        Some(Point::from_gtp(text, 5).unwrap())
    }

    #[test]
    fn a_ko_may_be_retaken_only_after_a_move_elsewhere() {
        let mut p = board(KO, Rules::Japanese);
        p.set_to_play(White);
        assert_eq!(p.play(White, at("B4")).unwrap(), vec![at("C4").unwrap()]);
        assert_eq!(p.ko(), at("C4"));
        assert_eq!(p.play(Black, at("C4")), Err(PlayError::Ko));
        p.play(Black, at("E1")).unwrap();
        p.play(White, at("D1")).unwrap();
        assert_eq!(p.play(Black, at("C4")).unwrap(), vec![at("B4").unwrap()]);
        assert_eq!((p.captures(Black), p.captures(White)), (1, 1));
    }

    #[test]
    fn superko_refuses_an_old_position_and_leaves_no_trace() {
        let after_two_passes = |rules| {
            let mut p = board(KO, rules);
            p.set_to_play(White);
            p.play(White, at("B4")).unwrap();
            p.play(Black, None).unwrap();
            p.play(White, None).unwrap();
            p
        };
        // The passes lift the simple ko, so only superko still forbids the old board.
        assert!(after_two_passes(Rules::Japanese).play(Black, at("C4")).is_ok());
        let mut p = after_two_passes(Rules::TrompTaylor);
        let before = p.clone();
        assert_eq!(p.play(Black, at("C4")), Err(PlayError::Superko));
        assert_eq!(p, before);
        assert!(p.play_record(Black, at("C4")).is_ok(), "a record keeps what was played");
    }

    #[test]
    fn suicide_depends_on_the_rules() {
        let a5 = at("A5");
        let two = ".XO..  OO...  .....  .....  .....";
        assert_eq!(board(two, Rules::Japanese).play(Black, a5), Err(PlayError::Suicide));
        let mut p = board(two, Rules::NewZealand);
        assert_eq!(p.play(Black, a5), Ok(vec![]));
        assert_eq!((p.stone_count(), p.captures(White)), (3, 2));
        let one = ".O...  O....  .....  .....  .....";
        assert_eq!(board(one, Rules::TrompTaylor).play(Black, a5), Err(PlayError::Suicide));
    }
}
