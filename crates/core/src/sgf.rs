//! Game records in SGF: a tree of moves in an arena, read and written without recursion.
//!
//! Real files nest one parenthesis per move, so nothing here may recurse, dropping included.
//! Every node keeps the property values as the file wrote them. The writer puts them back
//! unchanged, whether or not we know what they mean.
use crate::board::{Point, Position, parse_move};
use crate::types::{Color, GameInfo, Line, Play, Rules};
use encoding_rs::{BIG5, EUC_JP, EUC_KR, Encoding, GB18030, SHIFT_JIS, WINDOWS_1252};
use std::borrow::Cow;

pub const MAX_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_NODES: usize = 250_000;
pub const MAX_SIZE: u8 = 19;
const MAX_PROPS_PER_NODE: usize = 500;
/// Stones that a file sets up or clears. "AB[aa:ss]" is short and means 361 of them.
const MAX_SETUP: usize = 1_000_000;

pub type NodeId = usize;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SgfError {
    #[error("This is not an SGF game record.")]
    NotSgf,
    #[error("The file is larger than 4 MB.")]
    TooLarge,
    #[error("The record has too many moves or notes to open.")]
    TooManyNodes,
    #[error("The file is cut off in the middle.")]
    CutOff,
    #[error("This record is of another game, not Go.")]
    NotGo,
    #[error("The board is {0}. Sidestone plays on square boards from 2×2 to 19×19.")]
    BoardSize(String),
    #[error("The record has a move or stone that is not on the board: \"{0}\".")]
    OffBoard(String),
    #[error("There is no such move in this record.")]
    NoNode,
}

pub type Result<T> = std::result::Result<T, SgfError>;

/// One property. Values are kept escaped, exactly as in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prop {
    pub id: String,
    pub values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    pub parent: Option<NodeId>,
    /// The first child continues the main line; the others are variations.
    pub children: Vec<NodeId>,
    pub props: Vec<Prop>,
}

impl Node {
    fn prop(&self, id: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.id == id)
    }

    fn raw(&self, id: &str) -> Option<&str> {
        self.prop(id).and_then(|p| p.values.first()).map(String::as_str)
    }

    fn set(&mut self, id: &str, values: Vec<String>) {
        let at = self.props.iter().position(|p| p.id == id);
        match (at, values.is_empty()) {
            (Some(i), true) => drop(self.props.remove(i)),
            (Some(i), false) => self.props[i].values = values,
            (None, true) => {}
            (None, false) => self.props.push(Prop { id: id.into(), values }),
        }
    }

    fn has_move(&self) -> bool {
        self.props.iter().any(|p| p.id == "B" || p.id == "W")
    }
}

/// Stones put on the board, or taken off it, without being played.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Setup {
    pub stones: Vec<Play>,
    pub cleared: Vec<String>,
    pub to_play: Option<Color>,
}

impl Setup {
    pub fn is_empty(&self) -> bool {
        self.stones.is_empty() && self.cleared.is_empty() && self.to_play.is_none()
    }
}

/// A game record. Node 0 is the root. Ids stay the same while the tree is in memory; see
/// [`Tree::saved_ids`] for what they become in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    nodes: Vec<Node>,
    size: u8,
}

impl Tree {
    /// An empty record with this information.
    pub fn new(info: &GameInfo) -> Result<Tree> {
        if !(2..=MAX_SIZE).contains(&info.size) {
            return Err(SgfError::BoardSize(format!("{0}×{0}", info.size)));
        }
        let mut tree = Tree { nodes: vec![Node::default()], size: info.size };
        tree.set_info(info);
        Ok(tree)
    }

    /// The first game of a file.
    pub fn parse(bytes: &[u8]) -> Result<Tree> {
        parse_all(bytes).and_then(|games| games.into_iter().next().unwrap_or(Err(SgfError::NotSgf)))
    }

    pub fn size(&self) -> u8 {
        self.size
    }

    pub fn root(&self) -> NodeId {
        0
    }

    /// How many ids have been given out, nodes since removed included.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// True when nothing follows the root.
    pub fn is_empty(&self) -> bool {
        self.nodes[0].children.is_empty()
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id)
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(id)?.parent
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        self.nodes.get(id).map_or(&[], |n| &n.children)
    }

    /// The move of a node, if it has one.
    pub fn play(&self, id: NodeId) -> Option<Play> {
        self.nodes.get(id)?.props.iter().find_map(|p| {
            let color = match p.id.as_str() {
                "B" => Color::Black,
                "W" => Color::White,
                _ => return None,
            };
            let point = match read_move(p.values.first()?, self.size)? {
                Some(at) => at.gtp(self.size),
                None => "pass".into(),
            };
            Some(Play { color, point })
        })
    }

    pub fn setup(&self, id: NodeId) -> Setup {
        let mut setup = Setup::default();
        let Some(node) = self.nodes.get(id) else { return setup };
        let gtp = |p: Point| p.gtp(self.size);
        for prop in &node.props {
            match prop.id.as_str() {
                "AB" => setup.stones.extend(self.points(prop).into_iter().map(|p| Play { color: Color::Black, point: gtp(p) })),
                "AW" => setup.stones.extend(self.points(prop).into_iter().map(|p| Play { color: Color::White, point: gtp(p) })),
                "AE" => setup.cleared.extend(self.points(prop).into_iter().map(gtp)),
                "PL" => {
                    setup.to_play = match prop.values.first().and_then(|v| v.trim().chars().next()) {
                        Some('B' | 'b' | '1') => Some(Color::Black),
                        Some('W' | 'w' | '2') => Some(Color::White),
                        _ => None,
                    }
                }
                _ => {}
            }
        }
        setup
    }

    /// How many points all the set-up of this record names, counted without opening the rectangles.
    fn setup_size(&self) -> usize {
        let area = |v: &String| {
            let (from, to) = v.split_once(':')?;
            let (a, b) = (read_point(from, self.size)?, read_point(to, self.size)?);
            Some((usize::from(a.x.abs_diff(b.x)) + 1) * (usize::from(a.y.abs_diff(b.y)) + 1))
        };
        let props = self.nodes.iter().flat_map(|n| &n.props).filter(|p| matches!(p.id.as_str(), "AB" | "AW" | "AE"));
        props.flat_map(|p| &p.values).map(|v| area(v).unwrap_or(1)).sum()
    }

    /// Each point of a point list once, rectangles such as "aa:cc" opened up.
    fn points(&self, prop: &Prop) -> Vec<Point> {
        let n = usize::from(self.size);
        let mut seen = vec![false; n * n];
        let mut out = vec![];
        for value in &prop.values {
            let (from, to) = value.split_once(':').unwrap_or((value, value));
            let (Some(a), Some(b)) = (read_point(from, self.size), read_point(to, self.size)) else { continue };
            for y in a.y.min(b.y)..=a.y.max(b.y) {
                for x in a.x.min(b.x)..=a.x.max(b.x) {
                    let at = usize::from(y) * n + usize::from(x);
                    if !std::mem::replace(&mut seen[at], true) {
                        out.push(Point { x, y });
                    }
                }
            }
            if out.len() == n * n {
                break;
            }
        }
        out
    }

    /// The node's comment, as plain text. Written by strangers: show it, never act on it.
    pub fn comment(&self, id: NodeId) -> String {
        self.nodes.get(id).and_then(|n| n.raw("C")).map(unescape).unwrap_or_default()
    }

    /// An empty text removes the comment.
    pub fn set_comment(&mut self, id: NodeId, text: &str) -> Result<()> {
        let node = self.nodes.get_mut(id).ok_or(SgfError::NoNode)?;
        node.set("C", if text.is_empty() { vec![] } else { vec![escape(text)] });
        Ok(())
    }

    /// Plays a move after `parent`. When that move is already there its node is returned, so
    /// replaying a line makes no copies of it.
    pub fn add_move(&mut self, parent: NodeId, play: &Play) -> Result<NodeId> {
        let at = parse_move(&play.point, self.size).ok_or_else(|| SgfError::OffBoard(play.point.clone()))?;
        let same = |&id: &NodeId| self.play(id).is_some_and(|p| p.color == play.color && p.point.eq_ignore_ascii_case(&play.point));
        if let Some(id) = self.nodes.get(parent).ok_or(SgfError::NoNode)?.children.iter().copied().find(same) {
            return Ok(id);
        }
        if self.nodes.len() >= MAX_NODES {
            return Err(SgfError::TooManyNodes);
        }
        let id = self.nodes.len();
        let key = if play.color == Color::Black { "B" } else { "W" };
        self.nodes.push(Node { parent: Some(parent), children: vec![], props: vec![Prop { id: key.into(), values: vec![at.map(write_point).unwrap_or_default()] }] });
        self.nodes[parent].children.push(id);
        Ok(id)
    }

    /// Puts stones on the board at the root: handicap stones, or a position to start from.
    pub fn set_start(&mut self, stones: &[Play]) -> Result<()> {
        for (key, color) in [("AB", Color::Black), ("AW", Color::White)] {
            let points: Result<Vec<String>> = stones
                .iter()
                .filter(|s| s.color == color)
                .map(|s| Point::from_gtp(&s.point, self.size).map(write_point).ok_or_else(|| SgfError::OffBoard(s.point.clone())))
                .collect();
            self.nodes[0].set(key, points?);
        }
        Ok(())
    }

    /// Takes a node and everything after it out of the record. The other ids do not change.
    pub fn remove(&mut self, id: NodeId) -> Result<()> {
        let parent = self.parent(id).ok_or(SgfError::NoNode)?;
        self.nodes[parent].children.retain(|&c| c != id);
        self.nodes[id].parent = None;
        Ok(())
    }

    /// The root and the first child of each node after it.
    pub fn main_line(&self) -> Vec<NodeId> {
        self.line_through(0)
    }

    /// From the root to `id`, then on by first children to the end.
    pub fn line_through(&self, id: NodeId) -> Vec<NodeId> {
        let mut line = self.path(id);
        while let Some(&next) = line.last().and_then(|&last| self.nodes[last].children.first()) {
            line.push(next);
        }
        line
    }

    /// From the root to `id`, both included. Empty when there is no such node.
    pub fn path(&self, id: NodeId) -> Vec<NodeId> {
        let mut path = vec![];
        let mut at = (id < self.nodes.len()).then_some(id);
        while let Some(id) = at {
            path.push(id);
            at = self.nodes[id].parent;
        }
        path.reverse();
        path
    }

    /// How many moves, passes included, lead to this node.
    pub fn move_number(&self, id: NodeId) -> u32 {
        self.path(id).iter().filter(|&&n| self.nodes[n].has_move()).count() as u32
    }

    /// Everything the engine needs about the position at `id`. Set-up stones in the middle of a
    /// game cannot be told as moves: there the position itself becomes the start.
    pub fn line(&self, id: NodeId) -> Result<Line> {
        if id >= self.nodes.len() {
            return Err(SgfError::NoNode);
        }
        let info = self.info();
        let komi = engine_komi(&info);
        let mut board = Position::new(self.size, info.rules, komi).expect("the size was checked when the tree was made");
        let mut start: Option<Position> = None;
        let mut moves: Vec<Play> = vec![];
        let mut told = None;
        for node in self.path(id) {
            let change = self.setup(node);
            if !change.stones.is_empty() || !change.cleared.is_empty() {
                place(&mut board, &change);
                start = Some(board.clone());
                moves.clear();
            }
            told = change.to_play.or(told);
            if let Some(play) = self.play(node) {
                let _ = board.play_record(play.color, Point::from_gtp(&play.point, self.size));
                told = Some(play.color.other());
                moves.push(play);
            }
        }
        let to_play = told.unwrap_or_else(|| self.first_to_play(id, &board));
        let setup = start.map_or(vec![], |b| b.points().filter_map(|p| Some(Play { color: b.at(p)?, point: p.gtp(self.size) })).collect());
        Ok(Line { size: self.size, rules: info.rules, komi, setup, moves, to_play })
    }

    /// Whose turn it is where no move and no `PL` has said so yet: the side that moves next in the
    /// record, or White after handicap stones.
    pub fn first_to_play(&self, id: NodeId, board: &Position) -> Color {
        let mut at = id;
        // Far enough for notes before the first move, and no walk through a whole file of them.
        for _ in 0..50 {
            let children = self.children(at);
            if let Some(play) = children.iter().find_map(|&c| self.play(c)) {
                return play.color;
            }
            let Some(&next) = children.first() else { break };
            at = next;
        }
        let mut stones = board.points().filter_map(|p| board.at(p)).peekable();
        if stones.peek().is_some() && stones.all(|c| c == Color::Black) { Color::White } else { Color::Black }
    }

    /// The number of nodes on the longest way through the record.
    pub fn longest_path(&self) -> usize {
        let mut depth = vec![1; self.nodes.len()];
        // A node always comes after its parent.
        for (id, node) in self.nodes.iter().enumerate() {
            if let Some(parent) = node.parent {
                depth[id] = depth[parent] + 1;
            }
        }
        depth.into_iter().max().unwrap_or(0)
    }

    /// The position at `id`, as recorded: ko and suicide are let through, and a stone on top of
    /// another is passed over.
    pub fn position(&self, id: NodeId) -> Position {
        let info = self.info();
        let mut position = Position::new(self.size, info.rules, engine_komi(&info)).expect("the size was checked when the tree was made");
        for node in self.path(id) {
            let setup = self.setup(node);
            place(&mut position, &setup);
            if let Some(play) = self.play(node) {
                let _ = position.play_record(play.color, Point::from_gtp(&play.point, self.size));
            }
        }
        position
    }

    /// A game-wide property. Some programs write these on the node after the root.
    fn game_text(&self, id: &str) -> Option<String> {
        let mut at = Some(0);
        for _ in 0..3 {
            let node = &self.nodes[at?];
            if let Some(raw) = node.raw(id) {
                return Some(simple_text(raw)).filter(|t| !t.is_empty());
            }
            at = node.children.first().copied();
        }
        None
    }

    /// Who, when, where and under which rules, cleaned. What the file left out is assumed and named.
    pub fn info(&self) -> GameInfo {
        let text = |id: &str| self.game_text(id).unwrap_or_default();
        let mut info = GameInfo {
            black: text("PB"),
            white: text("PW"),
            black_rank: text("BR"),
            white_rank: text("WR"),
            date: text("DT"),
            event: text("EV"),
            place: text("PC"),
            result: text("RE"),
            size: self.size,
            ..GameInfo::default()
        };
        for id in EXTRA {
            if let Some(value) = self.game_text(id) {
                info.extra.insert(id.into(), value);
            }
        }
        if self.game_text("SZ").is_none() {
            info.assumed.push("size".into());
        }
        let rules = text("RU");
        info.rules = match read_rules(&rules) {
            Some(known) => known,
            None => {
                info.assumed.push("rules".into());
                if !rules.is_empty() {
                    info.extra.insert("RU".into(), rules);
                }
                Rules::Japanese
            }
        };
        let placed = |id| self.nodes[0].prop(id).map_or(0, |p| self.points(p).len() as u32);
        info.handicap = match self.game_text("HA").and_then(|h| h.parse().ok()).filter(|&h| h <= 361) {
            Some(stated) => stated,
            None if placed("AW") == 0 && placed("AB") >= 2 => placed("AB"),
            None => 0,
        };
        let stated = self.game_text("KM");
        info.komi = match stated.as_deref().and_then(read_komi) {
            Some(komi) => komi,
            None => {
                info.assumed.push("komi".into());
                assumed_komi(&info)
            }
        };
        info
    }

    /// Writes the game information into the root. Assumed fields are left out of the file, and
    /// the board size of a record with moves cannot change.
    pub fn set_info(&mut self, info: &GameInfo) {
        let size = self.size;
        let root = &mut self.nodes[0];
        let assumed = |what: &str| info.assumed.iter().any(|a| a == what);
        let mut put = |id: &str, value: String| root.set(id, if value.is_empty() { vec![] } else { vec![escape(&value)] });
        put("FF", "4".into());
        put("GM", "1".into());
        put("CA", "UTF-8".into());
        if !assumed("size") {
            put("SZ", size.to_string());
        }
        for (id, value) in [
            ("PB", &info.black),
            ("BR", &info.black_rank),
            ("PW", &info.white),
            ("WR", &info.white_rank),
            ("DT", &info.date),
            ("EV", &info.event),
            ("PC", &info.place),
            ("RE", &info.result),
        ] {
            put(id, value.clone());
        }
        if !assumed("rules") {
            put("RU", rules_name(info.rules).into());
        }
        if !assumed("komi") {
            put("KM", info.komi.to_string());
        }
        put("HA", if info.handicap > 0 { info.handicap.to_string() } else { String::new() });
        for id in EXTRA {
            if let Some(value) = info.extra.get(id) {
                put(id, value.clone());
            }
        }
    }

    /// Node ids in the order the file has them.
    fn file_order(&self) -> Vec<NodeId> {
        let mut order = vec![];
        let mut stack = vec![0];
        while let Some(id) = stack.pop() {
            order.push(id);
            stack.extend(self.nodes[id].children.iter().rev());
        }
        order
    }

    /// The id each node will have when the saved file is opened again; none for removed nodes.
    /// Anything stored beside a game that names nodes must be translated with this.
    pub fn saved_ids(&self) -> Vec<Option<NodeId>> {
        let mut ids = vec![None; self.nodes.len()];
        for (new, old) in self.file_order().into_iter().enumerate() {
            ids[old] = Some(new);
        }
        ids
    }

    pub fn to_sgf(&self) -> String {
        enum Step { Open, Node(NodeId), Close }
        let mut out = String::new();
        let mut in_row = 0;
        let mut steps = vec![Step::Close, Step::Node(0), Step::Open];
        while let Some(step) = steps.pop() {
            match step {
                Step::Open => {
                    out.push('(');
                    in_row = 0;
                }
                Step::Close => out.push_str(")\n"),
                Step::Node(id) => {
                    let node = &self.nodes[id];
                    out.push(';');
                    for prop in &node.props {
                        out.push_str(&prop.id);
                        for value in &prop.values {
                            out.push('[');
                            out.push_str(value);
                            out.push(']');
                        }
                    }
                    in_row += 1;
                    if in_row % 10 == 0 || id == 0 {
                        out.push('\n');
                    }
                    match node.children.as_slice() {
                        [only] => steps.push(Step::Node(*only)),
                        many => {
                            for &child in many.iter().rev() {
                                steps.extend([Step::Close, Step::Node(child), Step::Open]);
                            }
                        }
                    }
                }
            }
        }
        out
    }
}

/// Properties kept in `GameInfo::extra`: name, rounds, clocks, who wrote the record.
const EXTRA: [&str; 13] = ["GN", "GC", "RO", "ON", "TM", "OT", "BT", "WT", "SO", "US", "AN", "CP", "AP"];

// ---------------------------------------------------------------------------------------------
// Reading

/// Every game of a file, each with its own success or refusal. The outer error is for a file
/// that holds no game at all.
pub fn parse_all(bytes: &[u8]) -> Result<Vec<Result<Tree>>> {
    if bytes.len() > MAX_BYTES {
        return Err(SgfError::TooLarge);
    }
    let text = decode(bytes);
    let mut games: Vec<_> = read_trees(&text)?.into_iter().map(finish).collect();
    let mut setup = 0;
    for game in &mut games {
        setup += game.as_ref().map_or(0, Tree::setup_size);
        if setup > MAX_SETUP {
            *game = Err(SgfError::TooManyNodes);
        }
    }
    if games.is_empty() { Err(SgfError::NotSgf) } else { Ok(games) }
}

fn read_trees(text: &str) -> Result<Vec<Vec<Node>>> {
    let b = text.as_bytes();
    let mut at = start_of_game(b).ok_or(SgfError::NotSgf)?;
    let mut games: Vec<Vec<Node>> = vec![];
    let mut total = 0;
    let mut nodes: Vec<Node> = vec![];
    // The node to go back to at each closing parenthesis.
    let mut open: Vec<Option<NodeId>> = vec![];
    let mut current: Option<NodeId> = None;
    while at < b.len() {
        match b[at] {
            b'(' => {
                open.push(current);
                at += 1;
            }
            b')' => {
                current = open.pop().flatten();
                at += 1;
                if open.is_empty() {
                    if !nodes.is_empty() {
                        games.push(std::mem::take(&mut nodes));
                    }
                    current = None;
                    // Between games there may be mail headers or other text.
                    let Some(next) = start_of_game(&b[at..]) else { break };
                    at += next;
                }
            }
            b';' => {
                at += 1;
                total += 1;
                current = Some(new_node(&mut nodes, current, total)?);
            }
            c if c.is_ascii_alphabetic() => {
                let from = at;
                while at < b.len() && b[at].is_ascii_alphabetic() {
                    at += 1;
                }
                // Old files write "GaMe" for GM: only the capitals count.
                let id: String = text[from..at].chars().filter(char::is_ascii_uppercase).collect();
                let mut values = vec![];
                loop {
                    let mut next = at;
                    while next < b.len() && b[next].is_ascii_whitespace() {
                        next += 1;
                    }
                    if b.get(next) != Some(&b'[') {
                        break;
                    }
                    let end = end_of_value(b, next + 1).ok_or(SgfError::CutOff)?;
                    values.push(text[next + 1..end].to_string());
                    at = end + 1;
                }
                if id.is_empty() || values.is_empty() {
                    continue;
                }
                let is_move = id == "B" || id == "W";
                // Some files leave out ";" at the start of a tree or between two moves.
                let node = match current {
                    Some(node) if !(is_move && nodes[node].has_move()) => node,
                    _ => {
                        total += 1;
                        new_node(&mut nodes, current, total)?
                    }
                };
                current = Some(node);
                let props = &mut nodes[node].props;
                match props.iter().position(|p| p.id == id) {
                    Some(at) => props[at].values.extend(values),
                    None if props.len() >= MAX_PROPS_PER_NODE => return Err(SgfError::TooManyNodes),
                    None => props.push(Prop { id, values }),
                }
            }
            // A value with no name in front of it is skipped whole, not read as more SGF.
            b'[' => at = end_of_value(b, at + 1).ok_or(SgfError::CutOff)? + 1,
            _ => at += 1,
        }
    }
    // Missing closing parentheses lose nothing.
    if !nodes.is_empty() {
        games.push(nodes);
    }
    Ok(games)
}

fn new_node(nodes: &mut Vec<Node>, parent: Option<NodeId>, total: usize) -> Result<NodeId> {
    if total > MAX_NODES {
        return Err(SgfError::TooManyNodes);
    }
    // A second tree inside the first parenthesis has no root of its own: hang it on the first.
    let parent = parent.or((!nodes.is_empty()).then_some(0));
    let id = nodes.len();
    nodes.push(Node { parent, ..Node::default() });
    if let Some(parent) = parent {
        nodes[parent].children.push(id);
    }
    Ok(id)
}

/// The first "(" that a node or a property follows.
fn start_of_game(b: &[u8]) -> Option<usize> {
    let mut at = 0;
    while let Some(found) = b[at..].iter().position(|&c| c == b'(') {
        at += found;
        let mut next = at + 1;
        while next < b.len() && (b[next].is_ascii_whitespace() || b[next] == b'(') {
            next += 1;
        }
        let property = || {
            let name = b[next..].iter().take_while(|c| c.is_ascii_uppercase()).count();
            (1..=2).contains(&name) && b.get(next + name) == Some(&b'[')
        };
        if b.get(next) == Some(&b';') || property() {
            return Some(at);
        }
        at = next.max(at + 1);
    }
    None
}

fn end_of_value(b: &[u8], mut at: usize) -> Option<usize> {
    while at < b.len() {
        match b[at] {
            b'\\' => at += 2,
            b']' => return Some(at),
            _ => at += 1,
        }
    }
    None
}

fn finish(nodes: Vec<Node>) -> Result<Tree> {
    let mut tree = Tree { nodes, size: MAX_SIZE };
    if tree.game_text("GM").is_some_and(|g| g.parse::<u32>().is_ok_and(|g| g != 1)) {
        return Err(SgfError::NotGo);
    }
    if let Some(text) = tree.game_text("SZ") {
        let mut sides = text.split([':', 'x', '×']).map(|s| s.trim().parse::<u32>().ok());
        let (first, second) = (sides.next().flatten(), sides.next());
        if let Some(size) = first {
            let other = second.unwrap_or(Some(size)).unwrap_or(0);
            if size != other || !(2..=u32::from(MAX_SIZE)).contains(&size) {
                return Err(SgfError::BoardSize(format!("{size}×{other}")));
            }
            tree.size = size as u8;
        } else {
            // Not a number: as good as missing.
            tree.nodes[0].set("SZ", vec![]);
        }
    }
    for node in &tree.nodes {
        for prop in &node.props {
            match prop.id.as_str() {
                "B" | "W" => {
                    if let Some(bad) = prop.values.first().filter(|v| read_move(v, tree.size).is_none()) {
                        return Err(SgfError::OffBoard(bad.chars().take(12).collect()));
                    }
                }
                "AB" | "AW" | "AE" => {
                    let off = |v: &&String| {
                        let (a, b) = v.split_once(':').unwrap_or((v, v));
                        !v.trim().is_empty() && (read_point(a, tree.size).is_none() || read_point(b, tree.size).is_none())
                    };
                    if let Some(bad) = prop.values.iter().find(off) {
                        return Err(SgfError::OffBoard(bad.chars().take(12).collect()));
                    }
                }
                _ => {}
            }
        }
    }
    // The text is Unicode from here on, whatever the file used.
    let ascii = |n: &Node| n.props.iter().all(|p| p.values.iter().all(|v| v.is_ascii()));
    if tree.nodes[0].raw("CA").is_some() || !tree.nodes.iter().all(ascii) {
        tree.nodes[0].set("CA", vec!["UTF-8".into()]);
    }
    Ok(tree)
}

/// The text of a file. UTF-8 when it is valid UTF-8, whatever the file claims; then what the
/// file claims; then a guess from the shape of the bytes.
fn decode(bytes: &[u8]) -> Cow<'_, str> {
    if let Some((encoding, skip)) = Encoding::for_bom(bytes) {
        return encoding.decode_without_bom_handling(&bytes[skip..]).0;
    }
    let claimed = claimed_charset(bytes);
    // ISO-2022-JP is written in ASCII bytes, so it looks like valid UTF-8.
    let escapes = claimed == Some(encoding_rs::ISO_2022_JP) && bytes.contains(&0x1b);
    if !escapes && let Ok(text) = std::str::from_utf8(bytes) {
        return Cow::Borrowed(text);
    }
    let strict = |e: &'static Encoding| e.decode_without_bom_handling_and_without_replacement(bytes);
    if let Some(text) = claimed.filter(|&e| e != encoding_rs::UTF_8).and_then(strict) {
        return text;
    }
    guess_charset(bytes).decode_without_bom_handling(bytes).0
}

fn claimed_charset(bytes: &[u8]) -> Option<&'static Encoding> {
    let head = &bytes[..bytes.len().min(8192)];
    let at = head.windows(3).position(|w| w == b"CA[")? + 3;
    let end = at + head[at..].iter().position(|&c| c == b']')?;
    Encoding::for_label(head[at..end].trim_ascii())
}

fn guess_charset(bytes: &[u8]) -> &'static Encoding {
    // Go through the bytes as a multi-byte reader would: a lead byte takes the next one with it.
    let (mut pairs, mut wide, mut kana, mut hangul, mut lone) = (0, 0, 0, 0, 0);
    let mut at = 0;
    while at < bytes.len() {
        let (lead, trail) = (bytes[at], bytes.get(at + 1).copied().unwrap_or(0));
        if lead < 0x80 {
            at += 1;
            continue;
        }
        pairs += 1;
        wide += usize::from(lead >= 0xa1 && trail >= 0xa1);
        kana += usize::from(matches!(lead, 0xa4 | 0xa5) && trail >= 0xa1);
        hangul += usize::from((0xb0..=0xc8).contains(&lead) && trail >= 0xa1);
        lone += usize::from(lead >= 0xc0 && trail < 0x80);
        at += 2;
    }
    let valid = |e: &'static Encoding| e.decode_without_bom_handling_and_without_replacement(bytes).is_some();
    // "Müller": single accented letters between plain ones.
    if lone == pairs {
        return WINDOWS_1252;
    }
    if wide == pairs {
        if kana > 0 && valid(EUC_JP) {
            return EUC_JP;
        }
        if hangul == pairs && pairs >= 4 && valid(EUC_KR) {
            return EUC_KR;
        }
        if valid(GB18030) {
            return GB18030;
        }
    }
    [SHIFT_JIS, GB18030, BIG5].into_iter().find(|&e| valid(e)).unwrap_or(WINDOWS_1252)
}

// ---------------------------------------------------------------------------------------------
// Text and points

fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                // An escaped line break is only there to keep the file's lines short.
                Some('\r') => drop(chars.next_if_eq(&'\n')),
                Some('\n') => drop(chars.next_if_eq(&'\r')),
                Some(other) => out.push(other),
                None => {}
            },
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push('\n');
            }
            '\n' => out.push('\n'),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

pub fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace(']', "\\]")
}

/// One line of clean text: no control or direction-changing characters, at most 300 letters.
fn simple_text(raw: &str) -> String {
    let text = unescape(raw);
    let hidden = |c: char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}');
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").chars().filter(|&c| !hidden(c)).take(300).collect()
}

fn write_point(p: Point) -> String {
    [char::from(b'a' + p.x), char::from(b'a' + p.y)].iter().collect()
}

fn read_point(text: &str, size: u8) -> Option<Point> {
    let [x, y] = text.trim().as_bytes() else { return None };
    let (x, y) = (x.checked_sub(b'a')?, y.checked_sub(b'a')?);
    (x < size && y < size).then_some(Point { x, y })
}

/// Puts set-up stones on a board, and says whose turn it is if they do.
pub fn place(board: &mut Position, setup: &Setup) {
    let cleared = setup.cleared.iter().map(|p| (p, None));
    for (point, stone) in cleared.chain(setup.stones.iter().map(|s| (&s.point, Some(s.color)))) {
        if let Some(p) = Point::from_gtp(point, board.size()) {
            let _ = board.set_up(p, stone);
        }
    }
    if let Some(color) = setup.to_play {
        board.set_to_play(color);
    }
}

/// `Some(None)` is a pass; `None` is no point of this board.
fn read_move(text: &str, size: u8) -> Option<Option<Point>> {
    let text = text.trim();
    if text.is_empty() || text == "tt" || text.eq_ignore_ascii_case("pass") { Some(None) } else { read_point(text, size).map(Some) }
}

// ---------------------------------------------------------------------------------------------
// Rules, komi, result

/// None for a rule set we do not know, or whose scoring differs from every one we have.
fn read_rules(text: &str) -> Option<Rules> {
    let text = text.to_lowercase();
    let word = text.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty())?;
    match word {
        "japanese" | "japan" | "jp" | "jpn" | "nihon" | "日本" => Some(Rules::Japanese),
        "korean" | "korea" | "kr" => Some(Rules::Korean),
        "chinese" | "china" | "cn" | "中国" => Some(Rules::Chinese),
        // The British and French rules are the American ones in all that matters here.
        "aga" | "bga" | "french" | "ffg" => Some(Rules::Aga),
        "nz" | "newzealand" => Some(Rules::NewZealand),
        "new" if text.contains("zealand") => Some(Rules::NewZealand),
        "tromp" | "tromptaylor" | "tt" => Some(Rules::TrompTaylor),
        _ => None,
    }
}

fn rules_name(rules: Rules) -> &'static str {
    match rules {
        Rules::Japanese => "Japanese",
        Rules::Korean => "Korean",
        Rules::Chinese => "Chinese",
        Rules::Aga => "AGA",
        Rules::NewZealand => "NZ",
        Rules::TrompTaylor => "Tromp-Taylor",
    }
}

/// Some servers write hundredths: 650 is 6.5 and 375 is 3.75.
fn read_komi(text: &str) -> Option<f64> {
    let text = text.replace(',', ".");
    let end = text.char_indices().find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || (i == 0 && (c == '-' || c == '+')))).map_or(text.len(), |(i, _)| i);
    let komi: f64 = text[..end].parse().ok()?;
    let komi = if komi.abs() >= 100.0 { komi / 100.0 } else { komi };
    (komi.is_finite() && komi.abs() <= 100.0).then_some(komi)
}

fn assumed_komi(info: &GameInfo) -> f64 {
    let year = info.date.split(|c: char| !c.is_ascii_digit()).find(|d| d.len() == 4).and_then(|y| y.parse::<u32>().ok());
    // Before the 1940s Black gave no komi, and with a handicap White gets none.
    if info.handicap >= 2 || year.is_some_and(|y| y < 1940) {
        return 0.0;
    }
    match info.rules {
        Rules::Japanese | Rules::Korean => 6.5,
        _ => 7.5,
    }
}

/// The komi in points, as the engine takes it: whole or half. Chinese records may count in
/// stones, where 3.75 is 7.5 points.
pub fn engine_komi(info: &GameInfo) -> f64 {
    if (info.komi * 2.0).fract() == 0.0 {
        info.komi
    } else if (info.komi * 4.0).fract() == 0.0 {
        info.komi * 2.0
    } else {
        (info.komi * 2.0).round() / 2.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Winner {
    Black,
    White,
    Draw,
    /// Played, but does not count.
    Void,
    /// Not stated, not finished, or written in a way we do not read. The text is still there.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum How {
    Points(f64),
    Resignation,
    Time,
    Forfeit,
    Unstated,
}

/// What `GameInfo::result` says, as far as it can be read.
pub fn read_result(text: &str) -> (Winner, How) {
    let text = text.trim().to_lowercase();
    match text.as_str() {
        "0" | "draw" | "jigo" => return (Winner::Draw, How::Unstated),
        "void" => return (Winner::Void, How::Unstated),
        _ => {}
    }
    let Some((who, how)) = text.split_once('+') else { return (Winner::Unknown, How::Unstated) };
    let winner = match who.trim() {
        "b" | "black" => Winner::Black,
        "w" | "white" => Winner::White,
        _ => return (Winner::Unknown, How::Unstated),
    };
    let word = how.split([' ', '(', ';']).find(|w| !w.is_empty()).unwrap_or("");
    let how = match word {
        "r" | "res" | "resign" | "resignation" => How::Resignation,
        "t" | "time" => How::Time,
        "f" | "forfeit" => How::Forfeit,
        points => points.replace(',', ".").parse().ok().filter(|p: &f64| p.is_finite() && *p >= 0.0).map_or(How::Unstated, How::Points),
    };
    (winner, how)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Color::{Black, White};

    fn tree(text: &str) -> Tree {
        Tree::parse(text.as_bytes()).unwrap()
    }

    fn play(color: Color, point: &str) -> Play {
        Play { color, point: point.into() }
    }

    /// The names and the shape, read from bytes in some charset.
    fn black(bytes: &[u8]) -> String {
        Tree::parse(bytes).unwrap().info().black
    }

    #[test]
    fn a_hundred_thousand_nested_moves_fit_on_a_small_stack() {
        let deep = || {
            let mut text = String::from("(;SZ[19]");
            for i in 0..100_000 {
                text.push_str(if i % 2 == 0 { "(;B[aa]" } else { "(;W[]" });
            }
            text.push_str(&")".repeat(100_001));
            let first = tree(&text);
            assert_eq!(first.main_line().len(), 100_001);
            let again = tree(&first.to_sgf());
            assert_eq!(again, first);
            assert_eq!(again.move_number(100_000), 100_000);
            assert_eq!(again.line(100_000).unwrap().to_play, Black);
            drop((first, again));
        };
        std::thread::Builder::new().stack_size(128 * 1024).spawn(deep).unwrap().join().unwrap();
    }

    #[test]
    fn a_file_is_written_back_with_everything_it_had() {
        let text = r"(;GM[1]FF[4]SZ[9]PB[A \] B]XQ[odd: \\ value][two]LB[aa:1][bb:2];B[ee]C[one\
two \: three](;W[cc]VW[];B[gg])(;W[gc]BL[29.5])(;W[]))";
        let first = tree(text);
        let written = first.to_sgf();
        assert_eq!(tree(&written), first);
        for kept in [r"XQ[odd: \\ value][two]", "LB[aa:1][bb:2]", "VW[]", "BL[29.5]"] {
            assert!(written.contains(kept), "{kept} is gone from {written}");
        }
        assert_eq!(first.info().black, "A ] B");
        assert_eq!(first.comment(1), "onetwo : three");
        assert_eq!(first.children(1).len(), 3);
        assert_eq!(first.play(5), Some(play(White, "pass")));
    }

    #[test]
    fn untidy_files_are_read() {
        // Mail before the game, long FF3 names, no ";" between moves, a second game, no last ")".
        let text = "From: someone (nobody)\n\n(;GaMe[1]SiZe[9]\nPlayerBlack[x]B[ee]W[tt];Black[gg]) -- (;SZ[9];B[aa]";
        let games = parse_all(text.as_bytes()).unwrap();
        assert_eq!(games.len(), 2);
        let first = games[0].as_ref().unwrap();
        let moves: Vec<_> = first.main_line().into_iter().filter_map(|n| first.play(n)).collect();
        assert_eq!(moves, [play(Black, "E5"), play(White, "pass"), play(Black, "G3")]);
        assert_eq!(first.info().black, "x");
        assert_eq!(games[1].as_ref().unwrap().move_number(1), 1);
    }

    #[test]
    fn set_up_stones_make_the_position_the_engine_gets() {
        let game = tree("(;SZ[9]HA[4]AB[cc:dd];W[gg];B[ff]AE[cc]AW[aa][bb];W[ba])");
        let start = game.line(0).unwrap();
        assert_eq!((start.setup.len(), start.to_play), (4, White));
        let second = game.line(1).unwrap();
        assert_eq!((second.setup.len(), &second.moves[..]), (4, &[play(White, "G3")][..]));
        // The set-up in move 2 changes the board, so everything before it is folded in.
        let last = game.line(3).unwrap();
        assert_eq!(last.moves, [play(Black, "F4"), play(White, "B9")]);
        assert_eq!(last.setup.len(), 4 + 1 - 1 + 2);
        let rows = "OO....... .O....... ...X..... ..XX..... ......... .....X... ......O.. ......... .........";
        assert_eq!(game.position(3).board_string(), rows.replace(' ', ""));
    }

    #[test]
    fn moves_are_added_once_and_ids_survive_saving() {
        let mut game = tree("(;SZ[9];B[ee];W[cc];B[gg])");
        assert_eq!(game.add_move(1, &play(White, "C7")).unwrap(), 2);
        let branch = game.add_move(1, &play(White, "G7")).unwrap();
        let after = game.add_move(branch, &play(Black, "pass")).unwrap();
        let gone = game.add_move(1, &play(White, "A1")).unwrap();
        let longer = game.add_move(3, &play(White, "H1")).unwrap();
        game.remove(gone).unwrap();
        assert!(game.add_move(1, &play(White, "K10")).is_err());
        let ids = game.saved_ids();
        let saved = tree(&game.to_sgf());
        assert_eq!(ids[gone], None);
        for id in [branch, after, longer] {
            assert_eq!(saved.play(ids[id].unwrap()), game.play(id));
        }
        assert_eq!(saved.main_line().len(), 5);
        assert_eq!(game.line_through(branch), [0, 1, branch, after]);
    }

    #[test]
    fn old_charsets_are_understood_with_and_without_a_label() {
        let file = |label: &str, name: &[u8]| [b"(;GM[1]", label.as_bytes(), b"PB[", name, b"]PW[x];B[aa])"].concat();
        let (sjis, _, _) = SHIFT_JIS.encode("表 本因坊秀策");
        assert!(sjis.contains(&b'\\'), "the name must hold a byte that looks like an escape");
        assert_eq!(black(&file("CA[Shift_JIS]", &sjis)), "表 本因坊秀策");
        assert_eq!(black(&file("", &sjis)), "表 本因坊秀策");
        let (gbk, _, _) = GB18030.encode("聂卫平");
        assert_eq!(black(&file("CA[GB2312]", &gbk)), "聂卫平");
        assert_eq!(black(&file("", &gbk)), "聂卫平");
        assert_eq!(black(&file("CA[no-such]", &EUC_KR.encode("이세돌 구단").0)), "이세돌 구단");
        assert_eq!(black(&file("", b"M\xfcller")), "Müller");
        // Files that were converted to UTF-8 often keep their old label.
        assert_eq!(black(&file("CA[GB2312]", "聂卫平".as_bytes())), "聂卫平");
        let saved = Tree::parse(&file("CA[GB2312]", &gbk)).unwrap().to_sgf();
        assert!(saved.contains("CA[UTF-8]") && saved.contains("聂卫平"));
    }

    #[test]
    fn game_information_is_cleaned_and_guesses_are_named() {
        let info = |props: &str| tree(&format!("(;{props};B[aa])")).info();
        let old = info("PB[Yasuda\n Shusaku]DT[1846-09-11,14,15]RE[B+2]");
        assert_eq!((old.black.as_str(), old.size, old.komi, old.rules), ("Yasuda Shusaku", 19, 0.0, Rules::Japanese));
        assert_eq!(old.assumed, ["size", "rules", "komi"]);
        let komi = |text: &str| info(&format!("SZ[19]RU[nz]KM[{text}]")).komi;
        assert_eq!([komi("650"), komi("375"), komi("-5.5"), komi("6,5"), komi("0")], [6.5, 3.75, -5.5, 6.5, 0.0]);
        let odd = info("SZ[13]RU[Ing goe]KM[lots]HA[0]");
        assert_eq!((odd.assumed, odd.extra["RU"].as_str()), (vec!["rules".to_string(), "komi".into()], "Ing goe"));
        assert_eq!(info("RU[NZ]").rules, Rules::NewZealand);
        // 3.75 stones are 7.5 points; the engine accepts no quarters.
        assert_eq!(engine_komi(&info("RU[Chinese]KM[375]")), 7.5);
        // What was only assumed is not written down as if the file had said it.
        let mut game = tree("(;PB[a];B[aa])");
        game.set_info(&GameInfo { black: "b]".into(), ..game.info() });
        let text = game.to_sgf();
        assert!(text.contains(r"PB[b\]]") && !text.contains("KM") && !text.contains("RU"), "{text}");
    }

    #[test]
    fn results_are_read_as_far_as_they_go() {
        assert_eq!(read_result("B+R"), (Winner::Black, How::Resignation));
        assert_eq!(read_result("W+0.5 (moves after 200 not known)"), (Winner::White, How::Points(0.5)));
        assert_eq!(read_result("w+Time"), (Winner::White, How::Time));
        assert_eq!(read_result("B+"), (Winner::Black, How::Unstated));
        assert_eq!(read_result("Jigo").0, Winner::Draw);
        assert_eq!(read_result("Void").0, Winner::Void);
        for unknown in ["", "?", "Unfinished", "Both lost", "X+", "Game suspended"] {
            assert_eq!(read_result(unknown).0, Winner::Unknown, "{unknown}");
        }
    }

    #[test]
    fn what_cannot_be_opened_is_refused_with_the_reason() {
        let refuse = |text: &str| Tree::parse(text.as_bytes()).unwrap_err();
        assert_eq!(refuse("Dear (all), no game here"), SgfError::NotSgf);
        assert_eq!(refuse("(;GM[3]SZ[8])"), SgfError::NotGo);
        assert_eq!(refuse("(;SZ[21];B[aa])"), SgfError::BoardSize("21×21".into()));
        assert_eq!(refuse("(;SZ[19:13];B[aa])"), SgfError::BoardSize("19×13".into()));
        assert_eq!(refuse("(;SZ[9];B[kk])"), SgfError::OffBoard("kk".into()));
        assert_eq!(refuse("(;SZ[9];B[aa]C[never closed"), SgfError::CutOff);
        assert_eq!(refuse(&format!("({})", ";".repeat(MAX_NODES + 1))), SgfError::TooManyNodes);
        assert_eq!(refuse(&" ".repeat(MAX_BYTES + 1)), SgfError::TooLarge);
        assert_eq!(refuse(&format!("(;SZ[19]{})", ";AB[aa:ss]".repeat(100_000))), SgfError::TooManyNodes);
    }
}
