//! The open game: its record, where the person is in it, what the engine said about each position,
//! and the coach's thread. Nothing here waits or asks anybody; `session` does, and hands the
//! answers back by node. A node id is never used twice in one game, so an answer that comes late
//! finds its own node or none.
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sidestone_ai::Cancel;
use sidestone_core::board::{Point, Position};
use sidestone_core::coach::{Review, ReviewMove, Scene, Terms, is_key_move, move_note, review, wants_note};
use sidestone_core::facts::{Thresholds, move_facts, position_facts};
use sidestone_core::phase::{PhaseReading, PhaseTracker, Signals};
use sidestone_core::sgf::{NodeId, Tree, place};
use sidestone_core::types::{Analysis, Color, Depth, GameInfo, Line, MoveFacts, Note, Phase, Play, PositionFacts, Source, SourceKind, Verdict};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::task::AbortHandle;

/// Longer than any real game. A file made to be harmful can hold a hundred thousand moves.
const MAX_MOVES: usize = 1000;
/// Nodes one after another, those without a move included.
const MAX_LINE: usize = 5000;
/// A second, longer look before a move is called a mistake: at this many times the visits. Over 44
/// moves of two games, 40 visits and 400 differed by more than a point in one of three, and four of
/// seven mistakes just over the limit were under it with more visits.
const SECOND_LOOK: u32 = 4;
/// Losses up to this many times the limit are close enough to need one, and so are those up to the
/// blunder limit: the largest losses are the ones 40 visits see too small.
const CLOSE: f64 = 1.5;
/// A stone taken this many times over makes a move worth a stop in the replay.
const KEY_CAPTURE: u32 = 3;
/// In a record, how far back a note may still appear when the engine is slower than the reader.
const NOTE_BACK: usize = 4;
/// The notices about the part of the game.
const MIDDLE: &str = "The middle game has started";
const ENDGAME: &str = "The endgame has started";
const FIGHT: &str = "A fight has started again";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GameKind { Play, Record }

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveItem {
    pub node: NodeId,
    pub number: u32,
    pub color: Color,
    pub point: String,
    pub verdict: Option<Verdict>,
    pub loss: Option<f64>,
    pub score_after: Option<f64>,
    pub key: bool,
    /// It may be a mistake. A longer look will tell, and until then nothing is said about it.
    pub checking: bool,
    /// Its verdict rests on two short looks of the light way.
    pub short: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnswerStatus { Streaming, Done, Stopped, Failed }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ThreadEntry {
    Note { id: String, move_number: u32, note: Note, can_take_back: bool },
    Question { id: String, move_number: u32, text: String },
    Answer {
        id: String, move_number: u32, text: String, sources: Vec<Source>, model: String, status: AnswerStatus, error: Option<String>, dropped: u32,
        /// Not in English, so only its points and numbers were checked.
        #[serde(default)]
        unread: bool,
    },
}

impl ThreadEntry {
    pub fn id(&self) -> &str {
        match self { Self::Note { id, .. } | Self::Question { id, .. } | Self::Answer { id, .. } => id }
    }
}

/// A thread entry and the position it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub node: NodeId,
    /// Judges the move of its node, unlike a notice about the phase or a pass.
    #[serde(default)]
    pub about_move: bool,
    pub body: ThreadEntry,
}

/// `GameView` in src/lib/types.ts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameView {
    pub id: String,
    pub kind: GameKind,
    pub saved: bool,
    /// Deleted from the library while it is open, so it does not save itself any more.
    pub removed: bool,
    pub info: GameInfo,
    pub you: Option<Color>,
    /// Two people play each other at this computer. `you` is empty then, as in a record.
    pub two_people: bool,
    pub opponent: Option<String>,
    pub node: NodeId,
    pub move_number: u32,
    pub line_length: u32,
    pub board: String,
    pub to_play: Color,
    pub last_move: Option<String>,
    pub ko_point: Option<String>,
    pub captures: Captures,
    pub line: Vec<MoveItem>,
    pub variation: bool,
    pub analysis: Option<Analysis>,
    pub facts: Option<PositionFacts>,
    pub thinking: bool,
    pub ended: bool,
    pub result: Option<String>,
    pub thread: Vec<ThreadEntry>,
    pub revision: u64,
    /// Why the opponent does not move, when it can't.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Captures { pub black: u32, pub white: u32 }

/// What is kept beside the game file. Node ids are those of the file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Notebook {
    /// Set for a game played here, against the engine or by two people.
    pub player: Option<Player>,
    pub ended: bool,
    /// Where the game itself ends; what follows was tried out later.
    pub main_end: Option<NodeId>,
    pub entries: Vec<Entry>,
    /// The longer looks at positions beside a possible mistake.
    pub second_looks: Vec<(NodeId, Value)>,
    /// The short looks of the light way.
    pub first_looks: Vec<(NodeId, Value)>,
    /// Moves of the light way that a longer look has still to settle.
    pub doubts: u32,
    /// The game is checked the light way. Only then do the short looks count for anything.
    pub light: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    /// Nobody in particular when two people play each other here.
    pub you: Option<Color>,
    /// "10k", "1d" or "max". Empty for two people.
    pub rank: String,
}

impl Player {
    pub fn two_people() -> Player { Player { you: None, rank: String::new() } }
}

struct Node {
    position: Arc<Position>,
    /// Every move up to here follows the rules, so that the engine takes the line as it is.
    legal: bool,
    /// A move or the record itself has said whose turn it is.
    told: bool,
    quick: Option<Arc<Analysis>>,
    /// By the strong network with very few visits, when moves are checked the light way.
    first: Option<Arc<Analysis>>,
    checked: Option<Arc<Analysis>>,
    /// The visits `checked` was asked with.
    visits: u32,
    /// The second look, with more visits.
    deep: Option<Arc<Analysis>>,
    /// The visits `deep` was asked with.
    deep_visits: u32,
    /// The move of this node may be a mistake, and the second look will tell.
    doubt: bool,
    /// The engine refused this position.
    unreadable: bool,
    signals: Option<Signals>,
    /// Only once both sides of the move are checked.
    facts: Option<Arc<MoveFacts>>,
    /// The facts rest on two first looks.
    short: bool,
    /// What the move cost by the last two real checks that could be compared. A first look sees too
    /// little to take back a large loss.
    cost: Option<f64>,
    visited: bool,
}

/// A position to ask the engine about.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub node: NodeId,
    pub depth: Depth,
    pub line: Line,
    /// Set for a second look.
    pub visits: Option<u32>,
    /// The visits of a check, of either kind. The setting may change while it runs.
    pub asked: u32,
}

/// What the engine can do at the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Able { pub quick: bool, pub checked: bool }

/// Everything needed to write the game down, taken in one moment.
pub struct SavePlan {
    pub library_id: Option<String>,
    pub tree: Option<Tree>,
    pub notebook: Notebook,
    pub analyses: Vec<(NodeId, Arc<Analysis>)>,
    ids: Vec<Option<NodeId>>,
    tree_version: u64,
    notes_version: u64,
}

pub struct Game {
    /// Different for every game that is opened. Answers for another one are thrown away.
    pub generation: u64,
    id: String,
    pub player: Option<Player>,
    pub tree: Tree,
    nodes: HashMap<NodeId, Node>,
    pub current: NodeId,
    main_end: NodeId,
    main: HashSet<NodeId>,
    pub ended: bool,
    /// The number of the reply that is being thought about.
    pub thinking: Option<u64>,
    pub problem: Option<String>,
    pub entries: Vec<Entry>,
    /// Moves whose better move the person has seen.
    pub shown: HashSet<NodeId>,
    pub chat: Option<(String, Cancel)>,
    pub tasks: Tasks,
    /// What the analysis of the board is working on, so that the background leaves it alone.
    pub busy: Option<NodeId>,
    /// First looks that are on their way: several go side by side.
    pub looking: HashSet<NodeId>,
    /// Moves away from the board are checked the light way.
    light: bool,
    terms: Terms,
    thresholds: Thresholds,
    /// The strong network that answered last. Only its answers are compared.
    network: Option<String>,
    /// How many visits a check takes now.
    visits: u32,
    /// The points are being counted.
    pub counting: bool,
    next_id: u64,
    pub library_id: Option<String>,
    /// Removed from the library while open: it comes back only when asked for.
    pub removed: bool,
    /// The ids the saved file has.
    on_disk: Vec<Option<NodeId>>,
    tree_version: u64,
    saved_tree: u64,
    notes_version: u64,
    saved_notes: u64,
}

/// Work that ends with the game.
#[derive(Default)]
pub struct Tasks(Vec<AbortHandle>);

impl Tasks {
    pub fn add(&mut self, task: AbortHandle) {
        self.0.retain(|t| !t.is_finished());
        self.0.push(task);
    }
}

impl Drop for Tasks {
    fn drop(&mut self) {
        self.0.iter().for_each(AbortHandle::abort);
    }
}

impl Game {
    /// A game that starts now, against the engine or between two people.
    pub fn start(generation: u64, tree: Tree, player: Player, settings: &Settings) -> Game {
        Game::new(generation, format!("new-{generation}"), tree, Some(player), settings)
    }

    fn new(generation: u64, id: String, tree: Tree, player: Option<Player>, settings: &Settings) -> Game {
        let mut game = Game {
            generation, id, player, tree, nodes: HashMap::new(), current: 0, main_end: 0, main: HashSet::new(), ended: false, thinking: None,
            problem: None, entries: vec![], shown: HashSet::new(), chat: None, tasks: Tasks::default(), busy: None, looking: HashSet::new(), light: false, terms: Terms::new(&settings.level),
            thresholds: settings.thresholds(), network: None, visits: settings.engine.visits(), counting: false, next_id: 0, library_id: None, removed: false, on_disk: vec![], tree_version: 1, saved_tree: 0,
            notes_version: 0, saved_notes: 0,
        };
        let end = *game.tree.main_line().last().unwrap_or(&0);
        game.set_end(end);
        game.current = game.line(end)[0];
        game.ensure(game.current);
        game
    }

    /// A game from the library, with what was written about it before.
    pub fn restore(generation: u64, id: String, tree: Tree, notebook: Notebook, analyses: HashMap<NodeId, Analysis>, settings: &Settings) -> Result<Game, String> {
        let moves = tree.main_line().iter().filter(|&&n| tree.play(n).is_some()).count();
        if moves > MAX_MOVES {
            return Err(format!("This record has {moves} moves. Sidestone opens games of up to {MAX_MOVES}."));
        }
        if tree.longest_path() > MAX_LINE {
            return Err("This record has too many notes and set-up stones between its moves to open.".into());
        }
        let mut game = Game::new(generation, id.clone(), tree, notebook.player, settings);
        game.library_id = Some(id);
        if let Some(end) = notebook.main_end.filter(|&n| game.attached(n)) {
            game.set_end(end);
        }
        game.ended = notebook.ended;
        game.entries = notebook.entries.into_iter().filter(|e| game.attached(e.node)).collect();
        for e in &mut game.entries {
            // The app was closed while this was written.
            if let ThreadEntry::Answer { status: status @ AnswerStatus::Streaming, .. } = &mut e.body {
                *status = AnswerStatus::Stopped;
            }
        }
        // Ids go on after the ones that are there.
        game.next_id = game.entries.iter().filter_map(|e| e.body.id().strip_prefix('e')?.parse::<u64>().ok()).max().map_or(0, |n| n.saturating_add(1));
        let line = game.line(game.main_end);
        for &n in &line {
            game.ensure(n);
        }
        game.light = notebook.light;
        let area = usize::from(game.tree.size()).pow(2);
        for (n, a) in analyses {
            let Some(node) = game.nodes.get_mut(&n).filter(|_| a.ownership.len() == area) else { continue };
            let slot = match a.depth { Depth::Quick => &mut node.quick, Depth::First => &mut node.first, Depth::Checked => &mut node.checked };
            node.visits = asked_with(a.visits, game.visits);
            *slot = Some(Arc::new(a));
        }
        let long = game.long_visits();
        for (n, a) in notebook.second_looks.into_iter().chain(notebook.first_looks) {
            let Ok(a) = serde_json::from_value::<Analysis>(a) else { continue };
            let Some(node) = game.nodes.get_mut(&n).filter(|_| a.ownership.len() == area) else { continue };
            match a.depth {
                Depth::Quick => {}
                Depth::First => node.first = Some(Arc::new(a)),
                Depth::Checked => (node.deep_visits, node.deep) = (asked_with(a.visits, long), Some(Arc::new(a))),
            }
        }
        for &n in &line {
            game.judge(n);
        }
        if game.player.is_some() {
            game.current = game.main_end;
        }
        game.on_disk = (0..game.tree.len()).map(Some).collect();
        game.saved_tree = game.tree_version;
        game.saved_notes = game.notes_version;
        Ok(game)
    }

    /// The move on the board as the file in the library numbers it. None when that is where the game opens anyway.
    /// For a move that is not in the file it is the last one before it that is.
    pub fn saved_place(&self) -> Option<NodeId> {
        if self.player.is_some() && self.current == self.main_end { return None }
        self.tree.path(self.current).into_iter().rev().find_map(|n| self.on_disk.get(n).copied().flatten())
    }

    // --- Where things are ----------------------------------------------------------------------

    pub fn kind(&self) -> GameKind {
        if self.player.is_some() { GameKind::Play } else { GameKind::Record }
    }

    pub fn you(&self) -> Option<Color> {
        self.player.as_ref()?.you
    }

    /// Two people play each other at this computer, or did. The coach speaks to both of them.
    pub fn two_people(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.you.is_none())
    }

    /// A game played here that still goes on.
    pub fn live(&self) -> bool {
        self.player.is_some() && !self.ended
    }

    /// The last move of the game itself.
    pub fn tip(&self) -> NodeId {
        self.main_end
    }

    pub fn on_main(&self, id: NodeId) -> bool {
        self.main.contains(&id)
    }

    /// Whether the node is still part of the record. A move that was taken back is not.
    pub fn attached(&self, id: NodeId) -> bool {
        self.tree.path(id).first() == Some(&0)
    }

    fn set_end(&mut self, end: NodeId) {
        self.main_end = end;
        self.main = self.tree.path(end).into_iter().collect();
    }

    fn has_move(&self, id: NodeId) -> bool {
        self.tree.play(id).is_some()
    }

    /// The position the line through `id` starts from, then one node for each move. Nodes that
    /// only hold a comment or place stones are passed over; their stones show with the next move.
    pub fn line(&self, id: NodeId) -> Vec<NodeId> {
        let all = if self.on_main(id) { self.tree.path(self.main_end) } else { self.tree.line_through(id) };
        let first = all.iter().position(|&n| self.has_move(n)).unwrap_or(all.len());
        let start = all[first.saturating_sub(1)];
        std::iter::once(start).chain(all.into_iter().skip(first).filter(|&n| n != start && self.has_move(n))).take(MAX_MOVES + 1).collect()
    }

    /// The move before this one, or the start.
    fn before(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.tree.parent(id).filter(|_| self.has_move(id))?;
        let mut at = parent;
        while !self.has_move(at) {
            match self.tree.parent(at) {
                Some(p) => at = p,
                None => return Some(parent),
            }
        }
        Some(at)
    }

    /// The positions before and after a move, when the one is what the move was played in.
    fn around(&self, id: NodeId) -> Option<(&Node, &Node)> {
        let (before, after) = (self.nodes.get(&self.before(id)?)?, self.nodes.get(&id)?);
        let parent = self.nodes.get(&self.tree.parent(id)?)?;
        // Two moves in a row by one side: the engine looked at the other one's best move.
        let turn = self.tree.play(id)?.color == before.position.to_play();
        (turn && Arc::ptr_eq(&before.position, &parent.position)).then_some((before, after))
    }

    /// Whether this move can get a verdict at all. The pass that ends the game never does.
    fn can_be_judged(&self, id: NodeId) -> bool {
        let asked = |n: &Node| n.checked.is_some() || !n.unreadable && n.position.passes() < 2;
        self.around(id).is_some_and(|(b, a)| asked(b) && asked(a))
    }

    /// Whether this answer is by the strong network that is in use.
    fn ours(&self, a: &Analysis) -> bool {
        self.network.as_ref().is_none_or(|n| *n == a.network)
    }

    /// The analyses to judge a move by. None when stones were set up between the two positions, or
    /// when the two searches cannot be compared.
    fn sides(&self, id: NodeId) -> Option<Sides<'_>> {
        let (before, after) = self.around(id)?;
        // One that can't be asked about again stays as it is.
        let last = before.unreadable || after.unreadable;
        // Two looks of one kind, by one network and asked with the same visits.
        let pair = |b: Option<&'_ Arc<Analysis>>, a: Option<&'_ Arc<Analysis>>, visits: (u32, u32)| {
            b.zip(a).is_some_and(|(b, a)| b.network == a.network && alike(visits.0, visits.1))
        };
        let checks = pair(before.checked.as_ref(), after.checked.as_ref(), (before.visits, after.visits)).then(|| before.visits.min(after.visits));
        let checked_by_us = checks.filter(|_| before.checked.as_ref().is_some_and(|b| self.ours(b)));
        // Older second looks give way to checks that went deeper, as after a change of the visits.
        let visits = before.deep_visits.min(after.deep_visits);
        if let (Some(b), Some(a)) = (&before.deep, &after.deep)
            && self.ours(b)
            && pair(Some(b), Some(a), (before.deep_visits, after.deep_visits))
            && checked_by_us.is_none_or(|v| visits >= v)
        {
            return Some(Sides { before: b, after: Some(a), visits, second: true });
        }
        // First looks never take the place of two checks that can be compared, whatever their visits.
        if self.light
            && checked_by_us.is_none()
            && let (Some(b), Some(a)) = (&before.first, &after.first)
            && self.ours(b)
            && pair(Some(b), Some(a), (0, 0))
        {
            return Some(Sides { before: b, after: Some(a), visits: 0, second: last });
        }
        Some(Sides { before: before.checked.as_ref()?, after: after.checked.as_ref().filter(|_| checks.is_some()), visits: checks.unwrap_or(0), second: last })
    }

    pub fn number(&self, id: NodeId) -> u32 {
        self.line(id).iter().position(|&n| n == id).unwrap_or(0) as u32
    }

    /// Works out the positions up to this node.
    fn ensure(&mut self, id: NodeId) {
        let mut missing = vec![];
        let mut at = Some(id);
        while let Some(n) = at.filter(|n| !self.nodes.contains_key(n)) {
            missing.push(n);
            at = self.tree.parent(n);
        }
        for n in missing.into_iter().rev() {
            let parent = self.tree.parent(n).map(|p| &self.nodes[&p]);
            let setup = self.tree.setup(n);
            let play = self.tree.play(n);
            let mut legal = parent.is_none_or(|p| p.legal);
            let mut told = parent.is_some_and(|p| p.told);
            let position = match parent {
                // A remark on its own. Sharing the position says that nothing changed.
                Some(parent) if setup.is_empty() && play.is_none() => parent.position.clone(),
                _ => {
                    let mut position = parent.map_or_else(|| self.tree.position(n), |p| (*p.position).clone());
                    if !setup.is_empty() || parent.is_none() {
                        if parent.is_some() { place(&mut position, &setup) }
                        told |= setup.to_play.is_some();
                        if !told && play.is_none() {
                            position.set_to_play(self.tree.first_to_play(n, &position));
                        }
                        // The engine gets the stones as they lie from here on.
                        legal = true;
                    }
                    if let Some(m) = play.filter(|_| parent.is_some()) {
                        let at = Point::from_gtp(&m.point, self.tree.size());
                        told = true;
                        if position.play(m.color, at).is_err() {
                            legal = false;
                            let _ = position.play_record(m.color, at);
                        }
                    }
                    Arc::new(position)
                }
            };
            let node = Node {
                position, legal, told, quick: None, first: None, checked: None, visits: 0, deep: None, deep_visits: 0, doubt: false, unreadable: false, signals: None, facts: None, short: false, cost: None, visited: false,
            };
            self.nodes.insert(n, node);
        }
    }

    pub fn position(&mut self, id: NodeId) -> Arc<Position> {
        self.ensure(id);
        self.nodes[&id].position.clone()
    }

    /// The best that is known about a position. After both sides passed that is what was known before.
    pub fn best(&self, id: NodeId) -> Option<&Arc<Analysis>> {
        let mut at = id;
        while self.nodes.get(&at).is_some_and(|n| n.position.passes() >= 2) {
            at = self.tree.parent(at)?;
        }
        let node = self.nodes.get(&at)?;
        node.deep.as_ref().or(node.checked.as_ref()).or(node.first.as_ref()).or(node.quick.as_ref())
    }

    fn is_checked(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|n| n.visits == self.visits && n.checked.as_ref().is_some_and(|a| self.ours(a)))
    }

    fn has_first(&self, id: NodeId) -> bool {
        self.nodes.get(&id).and_then(|n| n.first.as_ref()).is_some_and(|a| self.ours(a))
    }

    /// Whether two looks of the same kind stand beside this move, by the network in use.
    fn is_covered(&self, id: NodeId) -> bool {
        self.sides(id).is_some_and(|s| s.after.is_some() && self.ours(s.before))
    }

    /// The light way: every position gets a first look or a check, and the two sides of a move the
    /// same one. A first look beside a check costs next to nothing, as the engine remembers it.
    /// A move that waits for new checks in any case needs none.
    fn lacks_first(&self, id: NodeId) -> bool {
        !self.has_first(id)
            && (self.nodes.get(&id).is_some_and(|n| n.checked.as_ref().is_none_or(|a| !self.ours(a)))
                || self.next_moves(id).into_iter().chain([id]).any(|m| self.has_move(m) && self.can_be_judged(m) && !self.is_covered(m) && !self.is_outdated(m)))
    }

    /// The visits of a second look.
    fn long_visits(&self) -> u32 {
        self.visits.saturating_mul(SECOND_LOOK)
    }

    /// A loss that a first look can neither find nor take back.
    fn is_large(&self, id: NodeId) -> bool {
        self.nodes.get(&id).and_then(|n| n.cost).is_some_and(|c| c >= self.thresholds.doubt())
    }

    /// The light way does not check a whole game again when the visits or the network change. A move
    /// that had cost much is, and until then what was said about it stays.
    fn is_outdated(&self, id: NodeId) -> bool {
        self.light && self.is_large(id) && self.sides(id).is_none_or(|s| s.after.is_none() || !self.ours(s.before) || s.visits < self.visits)
    }

    /// The position a doubtful move still needs a longer look at, the one before it or its own, and
    /// the visits for it. After first looks that is a check with the normal ones.
    fn next_look(&self, id: NodeId) -> Option<(NodeId, Option<u32>)> {
        let doubt = self.nodes.get(&id)?.doubt;
        if !doubt && !self.is_outdated(id) { return None }
        let sides = [self.before(id)?, id];
        if self.light && let Some(n) = sides.into_iter().find(|&n| self.lacks(n, Depth::Checked)) {
            return Some((n, None));
        }
        if !doubt { return None }
        let long = self.long_visits();
        // One with other visits is no match for the one that is asked now.
        let has = |n: &NodeId| self.nodes.get(n).is_some_and(|n| n.deep_visits == long && n.deep.as_ref().is_some_and(|a| self.ours(a)));
        // Two long looks by two networks are not a pair either.
        let network = |n: &NodeId| self.nodes.get(n).and_then(|n| n.deep.as_ref()).map(|a| &a.network);
        let node = sides.iter().find(|n| !has(n)).or_else(|| (network(&sides[0]) != network(&id)).then_some(&sides[0])).copied()?;
        Some((node, Some(long)))
    }

    // --- Moving about and playing --------------------------------------------------------------

    pub fn go(&mut self, node: NodeId) -> Result<(), String> {
        if !self.attached(node) || !self.line(node).contains(&node) {
            return Err("That move is not in this game.".into());
        }
        self.ensure(node);
        self.current = node;
        self.nodes.get_mut(&node).expect("it was just worked out").visited = true;
        Ok(())
    }

    pub fn step(&mut self, by: i64) {
        let line = self.line(self.current);
        let at = line.iter().position(|&n| n == self.current).unwrap_or(0) as i64;
        let to = at.saturating_add(by).clamp(0, line.len() as i64 - 1) as usize;
        // Every move passed on the way counts as seen, as in a replay.
        let _ = self.go(line[to]);
    }

    pub fn go_to_main_line(&mut self) {
        let back = self.tree.path(self.current).into_iter().rev().find(|&n| self.on_main(n)).unwrap_or(0);
        if self.go(back).is_err() {
            self.current = self.line(self.main_end)[0];
        }
    }

    /// Whether `last`, the newest move the person saw, still is that. With two people a second click
    /// that comes too fast would otherwise move for the other side.
    pub fn nothing_since(&self, last: Option<NodeId>) -> Result<(), String> {
        let gone_on = self.live() && self.two_people() && last.is_some_and(|last| last != self.main_end);
        if gone_on { Err("The game has gone on since then, so this move was not played.".into()) } else { Ok(()) }
    }

    /// Plays for the side to move at the current position.
    pub fn play(&mut self, point: &str) -> Result<(), String> {
        let position = self.position(self.current);
        let size = position.size();
        if self.live() {
            if self.current != self.main_end {
                return Err("You are looking at an earlier move. Go back to the game to play on.".into());
            }
            if self.you().is_some_and(|you| you != position.to_play()) {
                return Err("Wait for your opponent's move.".into());
            }
        }
        let at = sidestone_core::board::parse_move(point, size).ok_or("That is not a point on this board.")?;
        position.as_ref().clone().play(position.to_play(), at).map_err(|e| e.to_string())?;
        if self.number(self.current) as usize >= MAX_MOVES {
            return Err("This line is as long as Sidestone can follow.".into());
        }
        let node = self.append(self.current, position.to_play(), at.map_or("pass".into(), |p| p.gtp(size)))?;
        self.go(node)?;
        if at.is_none() && self.two_people() && self.live() && !self.both_passed() {
            let (who, other) = (name(position.to_play()), name(position.to_play().other()));
            self.notice(node, &format!("{who} passed"), format!("If {other} passes too, the game ends and is counted. If not, {other} plays on."), vec![]);
        }
        Ok(())
    }

    /// Adds a move to the record. In a live game it becomes the end of the game.
    pub fn append(&mut self, parent: NodeId, color: Color, point: String) -> Result<NodeId, String> {
        let had = self.tree.len();
        let node = self.tree.add_move(parent, &Play { color, point }).map_err(|e| e.to_string())?;
        if self.tree.len() > had {
            self.tree_version += 1;
        }
        self.ensure(node);
        if self.live() && parent == self.main_end {
            self.set_end(node);
        }
        Ok(node)
    }

    /// Takes back the person's last move and everything after it. With two people that is the last
    /// move, whoever played it.
    ///
    /// `wanted` is the move to take back and the last move the person saw. A game goes on while a
    /// button is pressed, and then neither another move may go nor one that nobody has seen.
    pub fn undo(&mut self, wanted: Option<(NodeId, NodeId)>) -> Result<(), String> {
        if !self.live() {
            return Err("The game is over. Step back through the moves instead.".into());
        }
        let fresh = self.fresh();
        let own = match wanted {
            Some((node, last)) if last != self.main_end || !fresh.contains(&node) => return Err("The game has gone on since then, so nothing was taken back.".into()),
            Some((node, _)) => node,
            None => *fresh.first().ok_or(if self.two_people() { "There is no move to take back yet." } else { "You have not played a move yet." })?,
        };
        let back = self.before(own).unwrap_or(0);
        self.tree.remove(own).map_err(|e| e.to_string())?;
        self.tree_version += 1;
        self.set_end(back);
        self.thinking = None;
        self.problem = None;
        let tree = &self.tree;
        let kept = |n: NodeId| tree.path(n).first() == Some(&0);
        self.nodes.retain(|&n, _| kept(n));
        self.entries.retain(|e| kept(e.node));
        self.notes_version += 1;
        if let Some((id, cancel)) = &self.chat
            && !self.entries.iter().any(|e| e.body.id() == id)
        {
            cancel.cancel();
            self.chat = None;
        }
        self.go(back)
    }

    /// The moves of a game that goes on which the coach looks at first and which may be taken back,
    /// the newest first: the person's last one. With two people the last of each side, as the
    /// other one often answers before the check is done.
    pub fn fresh(&self) -> Vec<NodeId> {
        if !self.live() { return vec![] }
        let (count, you) = if self.two_people() { (2, None) } else { (1, self.you()) };
        let mine = |n: &NodeId| self.tree.play(*n).is_some_and(|m| you.is_none_or(|you| you == m.color));
        self.tree.path(self.main_end).into_iter().rev().filter(mine).take(count).collect()
    }

    /// The moves the coach may speak about after any change. Two people can play faster than the
    /// engine checks, and a note that comes a few moves late is still worth reading.
    pub fn talked_about(&self) -> Vec<NodeId> {
        let mut nodes = if self.live() && self.two_people() {
            self.tree.path(self.main_end).into_iter().rev().filter(|&n| self.has_move(n)).take(NOTE_BACK).collect()
        } else {
            self.fresh()
        };
        // As they were played.
        nodes.reverse();
        if !nodes.contains(&self.current) { nodes.push(self.current) }
        nodes
    }

    pub fn end(&mut self, result: String) {
        self.ended = true;
        self.thinking = None;
        self.problem = None;
        self.set_result(result);
    }

    pub fn set_result(&mut self, result: String) {
        let mut info = self.tree.info();
        info.result = result;
        self.tree.set_info(&info);
        self.tree_version += 1;
        self.notes_version += 1;
    }

    /// A game that ended with two passes, and whose points are not counted yet.
    pub fn uncounted(&self) -> bool {
        self.player.is_some() && self.ended && self.both_passed() && !self.counting && self.tree.info().result.is_empty()
    }

    pub fn both_passed(&self) -> bool {
        self.nodes.get(&self.main_end).is_some_and(|n| n.position.passes() >= 2)
    }

    /// Whether the opponent has to move and nobody is thinking about it yet.
    pub fn needs_reply(&self) -> bool {
        self.live() && self.thinking.is_none() && self.problem.is_none() && self.nodes.get(&self.main_end).zip(self.you()).is_some_and(|(n, you)| n.position.to_play() != you)
    }

    // --- What to ask the engine ----------------------------------------------------------------

    /// The position as the engine takes it. After a move against the rules, the stones as they lie.
    pub fn engine_line(&mut self, id: NodeId) -> Result<Line, String> {
        self.ensure(id);
        let node = &self.nodes[&id];
        if node.legal {
            return self.tree.line(id).map_err(|e| e.to_string());
        }
        let p = &node.position;
        let setup = p.points().filter_map(|q| Some(Play { color: p.at(q)?, point: q.gtp(p.size()) })).collect();
        Ok(Line { size: p.size(), rules: p.rules(), komi: p.komi(), setup, moves: vec![], to_play: p.to_play() })
    }

    /// Whether the engine still has something to say about this position.
    fn lacks(&self, id: NodeId, depth: Depth) -> bool {
        let Some(node) = self.nodes.get(&id) else { return false };
        // After two passes KataGo sees a clean-up phase, not the game.
        !node.unreadable
            && node.position.passes() < 2
            && match depth {
                Depth::Quick => node.quick.is_none() && node.first.is_none() && node.checked.is_none(),
                Depth::First => self.light && self.lacks_first(id),
                Depth::Checked => !self.is_checked(id),
            }
    }

    /// The next question about the board in front of the person, the most urgent first: the graph,
    /// then the two sides of the moves that the coach may have to speak about.
    pub fn next_in_front(&mut self, able: Able) -> Option<Job> {
        let here = self.current;
        self.ensure(here);
        let mut wanted: Vec<(NodeId, Option<u32>)> = vec![];
        let first = |n: NodeId| (n, None);
        if self.live() {
            let fresh = self.fresh();
            for &n in &fresh {
                wanted.extend(self.before(n).map(first));
                wanted.push(first(n));
            }
            wanted.extend(fresh.iter().filter_map(|&n| self.next_look(n)));
            wanted.extend([here, self.main_end].map(first));
        } else {
            wanted.push(first(here));
            wanted.extend(self.before(here).map(first));
            wanted.extend(self.next_look(here));
            // The replay goes there next, and waits less when the answer is on its way. The light way
            // saves this one when a first look already found the move to be fine.
            wanted.extend(self.next_moves(here).first().copied().filter(|n| !self.light || self.nodes.get(n).is_none_or(|n| n.facts.is_none())).map(first));
        }
        if self.light {
            wanted.sort_by_key(|(_, visits)| visits.is_some());
        }
        let quick = able.quick.then(|| [here, self.main_end].into_iter().find(|&n| (n == here || self.live()) && self.lacks(n, Depth::Quick))).flatten();
        if let Some(n) = quick {
            return self.job(n, Depth::Quick, None);
        }
        let (node, visits) = wanted.into_iter().filter(|_| able.checked).find(|&(n, visits)| visits.is_some() || self.lacks(n, Depth::Checked))?;
        self.job(node, Depth::Checked, visits)
    }

    fn job(&mut self, node: NodeId, depth: Depth, visits: Option<u32>) -> Option<Job> {
        self.engine_line(node).ok().map(|line| Job { node, depth, line, visits, asked: visits.unwrap_or(self.visits) })
    }

    /// The whole game in one question for the quick network: the line, and the node of each turn.
    pub fn sweep(&mut self) -> Option<(Line, Vec<NodeId>)> {
        let nodes = self.line(self.main_end);
        for &n in &nodes {
            self.ensure(n);
        }
        let good = nodes.iter().take_while(|n| self.nodes[n].legal && self.nodes[n].position.passes() < 2).count();
        // For a few positions the questions about the board do.
        if nodes[..good].iter().filter(|&&n| self.lacks(n, Depth::Quick)).count() < 4 {
            return None;
        }
        let line = self.tree.line(*nodes[..good].last()?).ok()?;
        // Stones set up in mid-game start a new line there.
        let from = good.checked_sub(line.moves.len() + 1)?;
        Some((line, nodes[from..good].to_vec()))
    }

    /// The next position of the game to look at while nothing else is asked: from the board on,
    /// then the part before it. A helper only takes first looks, which go side by side.
    pub fn next_behind(&mut self, able: Able, helper: bool) -> Option<Job> {
        if helper && !(self.light && able.checked) { return None }
        let nodes = self.line(self.main_end);
        for &n in &nodes {
            self.ensure(n);
        }
        let at = nodes.iter().position(|&n| n == self.current).unwrap_or(0);
        let order: Vec<NodeId> = nodes[at..].iter().chain(nodes[..at].iter().rev()).copied().collect();
        let find = |g: &Game, depth| order.iter().copied().find(|&n| Some(n) != g.busy && !g.looking.contains(&n) && g.lacks(n, depth));
        if able.quick && let Some(n) = find(self, Depth::Quick) {
            return if helper { None } else { self.job(n, Depth::Quick, None) };
        }
        if !able.checked { return None }
        if self.light {
            if let Some(n) = find(self, Depth::First) {
                let job = self.job(n, Depth::First, None)?;
                self.looking.insert(n);
                return Some(job);
            }
            // Doubts wait until every first look is back: a check wants the whole computer.
            if helper || !self.looking.is_empty() { return None }
        } else if let Some(n) = find(self, Depth::Checked) {
            return self.job(n, Depth::Checked, None);
        }
        let looks = || order.iter().filter_map(|&n| self.next_look(n));
        // A second look near the limit takes as long as eight checks. The light way keeps these for
        // the end, so that all the other moves are settled soon.
        let next = looks().find(|(_, visits)| self.light && visits.is_none()).or_else(|| looks().next());
        let (node, visits) = next.filter(|(n, _)| Some(*n) != self.busy)?;
        self.job(node, Depth::Checked, visits)
    }

    /// Whether an answer to this question is still of use to somebody.
    pub fn still_wanted(&mut self, job: &Job, in_front: bool, able: Able) -> bool {
        let lacking = match job.visits {
            // One with the visits of before would only be made again.
            None => self.lacks(job.node, job.depth) && (job.depth != Depth::Checked || job.asked == self.visits),
            Some(_) => self.next_moves(job.node).into_iter().chain([job.node]).any(|n| self.next_look(n).is_some_and(|(at, visits)| at == job.node && visits == job.visits)),
        };
        if !self.attached(job.node) || !lacking {
            return false;
        }
        if !in_front {
            return true;
        }
        let Some(next) = self.next_in_front(able) else { return false };
        // A replay faster than the strong network would otherwise drop every check half way, and so
        // would two people who play fast.
        let passed = (!self.live() || self.two_people()) && job.depth == Depth::Checked && next.depth == Depth::Checked && self.near(job.node);
        passed || (next.node, next.depth, next.visits) == (job.node, job.depth, job.visits)
    }

    /// Whether the person has only just gone past this position.
    pub fn near(&self, id: NodeId) -> bool {
        let line = self.line(self.current);
        let at = line.iter().position(|&n| n == self.current).unwrap_or(0);
        line[at.saturating_sub(NOTE_BACK)..=at].contains(&id)
    }

    pub fn refuse(&mut self, id: NodeId) {
        if let Some(n) = self.nodes.get_mut(&id) {
            n.unreadable = true;
            self.judge_around(id);
        }
    }

    /// Takes the engine's answer about a position. False when the position is gone. `asked` is the
    /// number of visits the question had, which need not be the one that is set now.
    pub fn learn(&mut self, id: NodeId, analysis: Analysis, asked: u32) -> bool {
        self.take(id, analysis, |node, analysis| match analysis.depth {
            Depth::Quick => node.quick = Some(analysis),
            Depth::First => node.first = Some(analysis),
            Depth::Checked => (node.checked, node.visits) = (Some(analysis), asked),
        })
    }

    /// Takes the answer of a second look.
    pub fn learn_more(&mut self, id: NodeId, analysis: Analysis, asked: u32) -> bool {
        self.take(id, analysis, |node, analysis| (node.deep, node.deep_visits) = (Some(analysis), asked))
    }

    fn take(&mut self, id: NodeId, analysis: Analysis, keep: impl FnOnce(&mut Node, Arc<Analysis>)) -> bool {
        if !self.attached(id) {
            return false;
        }
        self.ensure(id);
        self.answered_by(&analysis);
        let node = self.nodes.get_mut(&id).expect("it was just worked out");
        keep(node, Arc::new(analysis));
        node.signals = None;
        self.notes_version += 1;
        self.judge_around(id);
        true
    }

    /// Keeps which strong network answers now, whether it was a first or a second look.
    fn answered_by(&mut self, analysis: &Analysis) {
        if analysis.depth != Depth::Quick && self.network.as_ref() != Some(&analysis.network) {
            self.network = Some(analysis.network.clone());
        }
    }

    /// The person chose another strong network. No name fits until it answers, so everything is
    /// checked again; the verdicts there are stay until then.
    pub fn new_network(&mut self) {
        self.network = Some(String::new());
    }

    fn judge_around(&mut self, id: NodeId) {
        self.judge(id);
        for child in self.next_moves(id) {
            self.judge(child);
        }
    }

    /// The moves played from here, also behind nodes that only hold a remark.
    pub fn next_moves(&self, id: NodeId) -> Vec<NodeId> {
        let mut found = vec![];
        let mut look: Vec<NodeId> = self.tree.children(id).iter().rev().copied().collect();
        while let Some(n) = look.pop() {
            if self.has_move(n) { found.push(n) } else { look.extend(self.tree.children(n).iter().rev()) }
        }
        found
    }

    // --- What is known about a move ------------------------------------------------------------

    /// Settles what a move cost, once both sides of it are checked.
    fn judge(&mut self, id: NodeId) {
        if !self.nodes.contains_key(&id) || self.sides(id).is_none_or(|s| s.after.is_none()) {
            return;
        }
        let Some(Found { facts, doubt, cost }) = self.assess(id) else { return };
        let short = self.by_first_looks(id);
        let node = self.nodes.get_mut(&id).expect("looked up above");
        node.doubt = doubt;
        if facts.verdict.is_some() {
            (node.facts, node.short) = (Some(Arc::new(facts)), short);
        } else if doubt && (!short || node.short) {
            // What a shorter look said does not hold any more. What checks said stays until the next ones.
            node.facts = None;
        }
        if !short { node.cost = cost }
    }

    /// What is known about a move now, and whether a longer look has to settle its verdict.
    fn assess(&self, id: NodeId) -> Option<Found> {
        let play = self.tree.play(id)?;
        let position = &self.nodes[&self.tree.parent(id)?].position;
        let sides = self.sides(id);
        let facts = |after: Option<&Analysis>| {
            let mut facts = move_facts(position, play.color, &play.point, sides.as_ref().map(|s| &**s.before), after, &self.thresholds);
            facts.move_number = self.number(id);
            facts
        };
        let found = facts(sides.as_ref().and_then(|s| s.after).map(|a| &**a));
        let cost = found.loss;
        let again = sides.as_ref().is_some_and(|s| !s.second);
        if sides.as_ref().is_some_and(|s| s.after.is_some_and(|a| a.depth == Depth::First)) {
            // First looks give no verdict when the loss is worth a doubt, however large it is, or
            // when checks have seen such a loss before.
            let large = again && self.is_large(id);
            let doubt = large || again && found.verdict.is_none();
            return Some(Found { facts: if large { facts(None) } else { found }, doubt, cost });
        }
        let close = found.verdict >= Some(Verdict::Mistake) && found.loss.is_some_and(|l| l < (self.thresholds.mistake * CLOSE).max(self.thresholds.blunder));
        let doubt = close && again;
        Some(Found { facts: if doubt { facts(None) } else { found }, doubt, cost })
    }

    /// Everything known about the move of this node, with a verdict only when it may have one.
    pub fn facts_of(&mut self, id: NodeId) -> Option<MoveFacts> {
        self.ensure(id);
        if let Some(f) = &self.nodes[&id].facts {
            return Some(f.as_ref().clone());
        }
        self.assess(id).map(|found| found.facts)
    }

    /// Takes the settings that change what the coach says.
    pub fn configure(&mut self, settings: &Settings, new_level: bool) {
        if new_level {
            self.terms = Terms::new(&settings.level);
        }
        self.visits = settings.engine.visits();
        if self.thresholds != settings.thresholds() {
            self.thresholds = settings.thresholds();
            self.judge_all();
        }
    }

    /// Takes the way moves are checked. A verdict from first looks goes when the thorough way
    /// begins, and one from checks stays in either way. True when the way has changed.
    pub fn check_lightly(&mut self, light: bool) -> bool {
        let changed = self.light != light;
        if changed {
            self.light = light;
            // The library has to hear that first looks count now, or do not any more.
            if self.nodes.values().any(|n| n.first.is_some()) { self.notes_version += 1; }
            self.judge_all();
        }
        changed
    }

    fn judge_all(&mut self) {
        let ids: Vec<NodeId> = self.nodes.keys().copied().collect();
        for &id in &ids {
            let node = self.nodes.get_mut(&id).expect("listed above");
            (node.facts, node.short, node.doubt) = (None, false, false);
        }
        for id in ids {
            self.judge(id);
        }
    }

    /// The phase of the position at the end of this part of a line.
    fn phase(&mut self, line: &[NodeId]) -> PhaseReading {
        let mut tracker = PhaseTracker::default();
        let (&last, before) = line.split_last().expect("a line has a start");
        for &n in before {
            let (signals, number) = self.signals(n);
            tracker.advance(&signals, number);
        }
        self.ensure(last);
        let mut reading = tracker.next(&self.nodes[&last].position, self.best(last).map(|a| &**a));
        if self.ended && last == self.main_end && reading.phase != Phase::Finished {
            reading.phase = Phase::Finished;
            reading.text = "The game is over.".into();
        }
        reading
    }

    fn signals(&mut self, id: NodeId) -> (Signals, u32) {
        self.ensure(id);
        let node = &self.nodes[&id];
        let signals = node.signals.unwrap_or_else(|| Signals::read(&node.position, self.best(id).map(|a| &**a)));
        let number = node.position.move_number();
        self.nodes.get_mut(&id).expect("it was just worked out").signals = Some(signals);
        (signals, number)
    }

    pub fn position_facts(&mut self, id: NodeId) -> PositionFacts {
        let line = self.line(id);
        let at = line.iter().position(|&n| n == id).unwrap_or(0);
        let phase = self.phase(&line[..=at]);
        let mut facts = position_facts(&self.nodes[&id].position, self.best(id).map(|a| &**a), &phase);
        facts.move_number = at as u32;
        facts
    }

    // --- The coach -----------------------------------------------------------------------------

    fn new_id(&mut self) -> String {
        self.next_id += 1;
        format!("e{}", self.next_id - 1)
    }

    /// Adds to the thread and returns the entry's id.
    pub fn say(&mut self, node: NodeId, about_move: bool, body: impl FnOnce(String, u32) -> ThreadEntry) -> String {
        let id = self.new_id();
        let body = body(id.clone(), self.number(node));
        self.entries.push(Entry { node, about_move, body });
        self.notes_version += 1;
        id
    }

    /// A notice that judges no move.
    pub fn notice(&mut self, node: NodeId, title: &str, text: String, sources: Vec<Source>) {
        let title = title.to_string();
        self.say(node, false, |id, move_number| ThreadEntry::Note { id, move_number, note: Note { move_number, verdict: None, title, text, sources }, can_take_back: false });
    }

    /// Takes back a notice that starts with these words.
    pub fn unsay(&mut self, node: NodeId, start: &str) {
        self.entries.retain(|e| !(e.node == node && matches!(&e.body, ThreadEntry::Note { note, .. } if note.text.starts_with(start))));
    }

    /// Finds an entry that may have gone in the meantime.
    pub fn entry(&mut self, id: &str) -> Option<&mut ThreadEntry> {
        self.notes_version += 1;
        self.entries.iter_mut().map(|e| &mut e.body).find(|e| e.id() == id)
    }

    /// Lets the coach speak about a move, if it has something to say and may say it now. Returns
    /// the entry's id with the note and its facts.
    ///
    /// `able` tells whether a verdict can still come: then the coach waits for it.
    pub fn comment(&mut self, id: NodeId, settings: &Settings, able: Able) -> Option<(String, Note, MoveFacts)> {
        if !self.attached(id) || !self.has_move(id) {
            return None;
        }
        self.ensure(id);
        let old = self.entries.iter().position(|e| e.node == id && e.about_move);
        let settled = self.nodes[&id].facts.clone();
        match (&settled, old) {
            (None, _) if able.checked && !self.nodes[&id].unreadable => return None,
            (None, Some(_)) => return None,
            // A note made without the engine gives way to one with a verdict, and so does one whose
            // verdict a longer look or another limit has changed.
            (Some(f), Some(i)) if !matches!(&self.entries[i].body, ThreadEntry::Note { note, .. } if note.verdict != f.verdict) => return None,
            _ => {}
        }
        // The check of this move is on its way.
        if able.checked && self.by_first_looks(id) && (id == self.current || self.fresh().contains(&id)) {
            return None;
        }
        let you = self.you();
        if !self.live() {
            // Notes on a record come as the person reaches the move, not all at once.
            if !self.near(id) || id != self.current && !self.nodes[&id].visited {
                return None;
            }
        }
        let facts = settled.map(|f| (*f).clone()).or_else(|| self.facts_of(id))?;
        // Both of two people are here, so every move is somebody's own.
        let whose = if self.two_people() { Some(facts.color) } else { you };
        if !wants_note(settings.coach, &facts, whose) {
            if let Some(i) = old.filter(|&i| matches!(&self.entries[i].body, ThreadEntry::Note { note, .. } if note.verdict.is_some())) {
                self.entries.remove(i);
                self.notes_version += 1;
            }
            return None;
        }
        let mut terms = std::mem::take(&mut self.terms);
        let note = move_note(&facts, &self.scene(id)?, &mut terms);
        self.terms = terms;
        let mut note = note;
        // The verdict has its own mark beside the title.
        note.title = played(&facts, you);
        if let Some(i) = old {
            self.entries.remove(i);
        }
        let said = note.clone();
        let entry = self.say(id, true, |id, move_number| ThreadEntry::Note { id, move_number, note: said, can_take_back: false });
        Some((entry, note, facts))
    }

    fn by_first_looks(&self, id: NodeId) -> bool {
        self.sides(id).is_some_and(|s| s.after.is_some_and(|a| a.depth == Depth::First))
    }

    fn scene(&self, id: NodeId) -> Option<Scene<'_>> {
        let sides = self.sides(id);
        Some(Scene {
            before: &self.nodes[&self.tree.parent(id)?].position,
            before_analysis: sides.as_ref().map(|s| &**s.before),
            after_analysis: sides.and_then(|s| s.after).map(|a| &**a),
            you: self.you(),
        })
    }

    /// Says once that a new part of the game has begun.
    pub fn announce_phase(&mut self) {
        if !self.live() || self.best(self.main_end).is_none() {
            return;
        }
        let line = self.line(self.main_end);
        let reading = self.phase(&line);
        let (title, advice) = match reading.phase {
            Phase::Middle if self.last_phase_notice() == Some(ENDGAME) && self.two_people() => (FIGHT, "Each side should look after its stones that are in danger before it goes back to the borders."),
            Phase::Middle if self.last_phase_notice() == Some(ENDGAME) => (FIGHT, "Look after the stones that are in danger before you go back to the borders."),
            Phase::Middle if self.two_people() => (MIDDLE, "Each side should look after its own weak groups first, then lean on the other's."),
            Phase::Middle => (MIDDLE, "Look after your weak groups first, then lean on your opponent's."),
            Phase::Endgame if self.two_people() => (ENDGAME, "From here the game is about borders. Close the ones worth most, and prefer moves the other side has to answer."),
            Phase::Endgame => (ENDGAME, "From here the game is about borders. Close the ones worth most, and prefer moves your opponent has to answer."),
            _ => return,
        };
        let said = self.last_phase_notice();
        if said == Some(title) || said == Some(FIGHT) && title == MIDDLE {
            return;
        }
        let score = self.best(self.main_end).map(|a| score_text(a.score)).unwrap_or_default();
        self.notice(self.main_end, title, format!("{} {advice}", reading.text), vec![Source { kind: SourceKind::Engine, label: format!("KataGo · {score}") }]);
    }

    fn last_phase_notice(&self) -> Option<&'static str> {
        self.entries.iter().rev().find_map(|e| match &e.body {
            ThreadEntry::Note { note, .. } if note.verdict.is_none() => [MIDDLE, ENDGAME, FIGHT].into_iter().find(|t| *t == note.title),
            _ => None,
        })
    }

    /// Looks back at one side's moves, or at both. In a game against the engine that is always the
    /// person's own.
    pub fn review(&mut self, side: Option<Color>) -> Review {
        let line = self.line(self.main_end);
        let mut tracker = PhaseTracker::default();
        let mut moves = vec![];
        for (i, &n) in line.iter().enumerate() {
            let (signals, number) = self.signals(n);
            let phase = tracker.advance(&signals, number);
            let Some(play) = self.tree.play(n).filter(|_| i > 0) else { continue };
            let node = &self.nodes[&n];
            let blank = Note { move_number: i as u32, verdict: None, title: String::new(), text: String::new(), sources: vec![] };
            let (facts, note) = match &node.facts {
                Some(f) if f.verdict >= Some(Verdict::Mistake) => {
                    let scene = self.scene(n).expect("a move has a position before it");
                    // Every note stands alone here, so words are not explained over and over.
                    let mut note = move_note(f, &scene, &mut Terms::new("1d"));
                    note.title = played(f, self.you());
                    ((**f).clone(), note)
                }
                Some(f) => ((**f).clone(), blank),
                None => (unjudged(i as u32, play), blank),
            };
            moves.push(ReviewMove { facts, phase, note, open: self.can_be_judged(n), board: node.position.board_string() });
        }
        review(&moves, self.you().or(side), self.you().is_some())
    }

    // --- For the interface ---------------------------------------------------------------------

    pub fn view(&mut self, settings: &Settings, revision: u64) -> GameView {
        self.ensure(self.current);
        let line = self.line(self.current);
        for &n in &line {
            self.ensure(n);
        }
        let at = line.iter().position(|&n| n == self.current).unwrap_or(0);
        let facts = self.position_facts(self.current);
        let fresh = if settings.offer_take_back { self.fresh() } else { vec![] };
        let here: HashSet<NodeId> = line.iter().copied().collect();
        let thread = self.entries.iter().filter(|e| here.contains(&e.node)).map(|e| {
            let mut body = e.body.clone();
            if let ThreadEntry::Note { can_take_back, note, .. } = &mut body {
                *can_take_back = e.about_move && fresh.contains(&e.node) && note.verdict >= Some(Verdict::Mistake);
            }
            body
        });
        let thread = thread.collect();
        let position = &self.nodes[&self.current].position;
        let info = self.tree.info();
        GameView {
            id: self.id.clone(),
            kind: self.kind(),
            saved: self.saved(),
            removed: self.removed,
            you: self.you(),
            two_people: self.two_people(),
            opponent: self.player.as_ref().filter(|p| p.you.is_some()).map(|p| opponent_text(&p.rank)),
            node: self.current,
            move_number: at as u32,
            line_length: line.len() as u32 - 1,
            board: position.board_string(),
            to_play: position.to_play(),
            last_move: self.tree.play(self.current).filter(|_| at > 0).map(|m| m.point),
            ko_point: position.ko().map(|p| p.gtp(position.size())),
            captures: Captures { black: position.captures(Color::Black), white: position.captures(Color::White) },
            line: line.iter().enumerate().skip(1).filter_map(|(i, &n)| self.item(n, i as u32, line[i - 1])).collect(),
            variation: !self.on_main(self.current),
            analysis: self.best(self.current).map(|a| Analysis { ownership_stdev: vec![], ..(**a).clone() }),
            facts: Some(facts),
            thinking: self.thinking.is_some(),
            ended: !self.live(),
            result: Some(info.result.clone()).filter(|r| !r.is_empty()),
            info,
            thread,
            revision,
            problem: self.problem.clone(),
        }
    }

    fn item(&self, id: NodeId, number: u32, before: NodeId) -> Option<MoveItem> {
        let Play { color, point } = self.tree.play(id)?;
        let node = &self.nodes[&id];
        let taken = node.position.captures(color).saturating_sub(self.nodes[&before].position.captures(color));
        Some(MoveItem {
            node: id, number, color, point,
            verdict: node.facts.as_ref().and_then(|f| f.verdict),
            loss: node.facts.as_ref().and_then(|f| f.loss),
            score_after: self.best(id).map(|a| a.score),
            key: node.facts.as_ref().map_or(taken >= KEY_CAPTURE, |f| is_key_move(f)),
            // In a variation only the move on the board is looked at again.
            checking: self.light && node.doubt && node.facts.is_none() && (self.on_main(id) || id == self.current),
            short: node.short && node.facts.is_some(),
        })
    }

    // --- Saving --------------------------------------------------------------------------------

    /// A game played here saves itself. A record counts as changed once moves were tried in it.
    pub fn saved(&self) -> bool {
        self.library_id.is_some() && (self.live() || self.saved_tree == self.tree_version)
    }

    fn saves_itself(&self) -> bool {
        !self.removed && (self.library_id.is_some() || self.player.is_some() && self.main_end != 0)
    }

    /// Whether there is something to write without being asked: moves, and notes or analyses.
    pub fn unsaved(&self) -> (bool, bool) {
        if !self.saves_itself() { return (false, false) }
        (self.player.is_some() && self.saved_tree != self.tree_version, self.saved_notes != self.notes_version)
    }

    /// `asked`: the person wants the game saved with everything tried in it.
    pub fn save_plan(&self, asked: bool) -> Option<SavePlan> {
        let (tree, notes) = self.unsaved();
        if !asked && !tree && !notes {
            return None;
        }
        let tree = (asked || tree).then(|| self.tree.clone());
        let ids = if tree.is_some() { self.tree.saved_ids() } else { self.on_disk.clone() };
        let saved = |n: NodeId| ids.get(n).copied().flatten();
        let entries = self.entries.iter().filter_map(|e| Some(Entry { node: saved(e.node)?, ..e.clone() })).collect();
        let looks = |which: fn(&Node) -> &Option<Arc<Analysis>>| self.nodes.iter().filter_map(|(&n, node)| Some((saved(n)?, compact(which(node).as_ref()?)))).collect();
        let (second_looks, first_looks) = (looks(|n| &n.deep), looks(|n| &n.first));
        // Moves tried in a variation are nobody's task any more, so they keep no game open.
        let doubts = self.nodes.iter().filter(|(n, node)| self.light && node.doubt && node.facts.is_none() && self.on_main(**n)).count() as u32;
        let notebook = Notebook { player: self.player.clone(), ended: self.ended, main_end: saved(self.main_end), entries, second_looks, first_looks, doubts, light: self.light };
        let analyses = self.nodes.iter().filter_map(|(&n, node)| Some((saved(n)?, node.checked.as_ref().or(node.quick.as_ref())?.clone()))).collect();
        Some(SavePlan { library_id: self.library_id.clone(), tree, notebook, analyses, ids, tree_version: self.tree_version, notes_version: self.notes_version })
    }

    pub fn was_saved(&mut self, plan: Saved) {
        self.library_id = Some(plan.library_id);
        self.removed = false;
        self.on_disk = plan.ids;
        if plan.wrote_tree {
            self.saved_tree = plan.tree_version;
        }
        self.saved_notes = plan.notes_version;
    }

    pub fn forget_file(&mut self) {
        self.library_id = None;
        self.removed = true;
        self.on_disk = vec![];
        self.saved_tree = 0;
    }
}

/// The two analyses around a move.
struct Sides<'a> {
    before: &'a Arc<Analysis>,
    /// None when it is missing or cannot be compared with the one before.
    after: Option<&'a Arc<Analysis>>,
    /// The visits both were asked with, none for first looks.
    visits: u32,
    /// They are as good as they get: a longer look, or one that can't be repeated.
    second: bool,
}

/// What the looks at both sides of a move say.
struct Found {
    /// With a verdict only when it may have one.
    facts: MoveFacts,
    /// A longer look has to settle it.
    doubt: bool,
    /// The loss they saw, also when it is not said yet.
    cost: Option<f64>,
}

/// The visits a saved search was asked with: the ones set now, if it has about as many.
fn asked_with(has: u32, set: u32) -> u32 {
    if alike(has, set) { set } else { has }
}

/// Whether two searches had about the same visits, as a comparison needs. The engine may add a few.
fn alike(a: u32, b: u32) -> bool {
    a.max(b) <= a.min(b) + a.min(b) / 4 + 2
}

/// An analysis without the digits nobody reads: a game's file stays under about a megabyte.
pub fn compact(a: &Analysis) -> Value {
    let mut v = json!(Analysis { ownership_stdev: vec![], ownership: vec![], ..a.clone() });
    v["ownership"] = a.ownership.iter().map(|o| json!((f64::from(*o) * 100.0).round() / 100.0)).collect();
    v
}

/// What a finished save tells the game.
pub struct Saved { library_id: String, ids: Vec<Option<NodeId>>, wrote_tree: bool, tree_version: u64, notes_version: u64 }

impl SavePlan {
    pub fn done(self, library_id: String) -> Saved {
        Saved { library_id, wrote_tree: self.tree.is_some(), ids: self.ids, tree_version: self.tree_version, notes_version: self.notes_version }
    }
}

fn unjudged(move_number: u32, play: Play) -> MoveFacts {
    MoveFacts {
        move_number, color: play.color, point: play.point, verdict: None, loss: None, score_before: None, score_after: None, best: None,
        punish: vec![], motifs: vec![], best_motifs: vec![], captured: 0,
    }
}

pub fn name(color: Color) -> &'static str {
    match color { Color::Black => "Black", Color::White => "White" }
}

/// "You played S14".
fn played(m: &MoveFacts, you: Option<Color>) -> String {
    let who = if you == Some(m.color) { "You" } else { name(m.color) };
    if m.point == "pass" { format!("{who} passed") } else { format!("{who} played {}", m.point) }
}

pub fn score_text(score: f64) -> String {
    let v = format!("{:.1}", score.abs());
    if v == "0.0" { "Even".into() } else { format!("{}+{v}", if score > 0.0 { "B" } else { "W" }) }
}

fn opponent_text(rank: &str) -> String {
    if rank == "max" { "full strength".into() } else { format!("plays like {}", rank.replace('k', " kyu").replace('d', " dan")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABLE: Able = Able { quick: true, checked: true };

    impl Game {
        /// An answer with as many visits as it was asked for.
        fn hear(&mut self, id: NodeId, a: Analysis) -> bool { let asked = a.visits; self.learn(id, a, asked) }
        fn hear_more(&mut self, id: NodeId, a: Analysis) -> bool { let asked = a.visits; self.learn_more(id, a, asked) }
    }

    fn new_game(size: u8, you: Color) -> Game {
        let tree = Tree::new(&GameInfo { size, komi: 6.5, ..Default::default() }).unwrap();
        Game::start(1, tree, Player { you: Some(you), rank: "10k".into() }, &Settings::default())
    }

    /// An answer that says this score, with one best move.
    fn says(size: u8, depth: Depth, score: f64, best: &str) -> Analysis {
        let candidates = vec![sidestone_core::types::Candidate { point: best.into(), visits: 40, winrate: 0.5, score, loss: 0.0, pv: vec![best.into()] }];
        Analysis { depth, network: "strong".into(), visits: 40, winrate: 0.5, score, score_stdev: 5.0, candidates, ownership: vec![0.0; usize::from(size).pow(2)], ownership_stdev: vec![] }
    }

    fn reply(g: &mut Game, point: &str) -> NodeId {
        let (at, color) = (g.tip(), g.position(g.tip()).to_play());
        let n = g.append(at, color, point.into()).unwrap();
        g.go(n).unwrap();
        n
    }

    #[test]
    fn a_blunder_is_told_after_the_reply_and_taking_back_removes_both_moves() {
        let mut g = new_game(9, Color::Black);
        let settings = Settings::default();
        assert!(g.hear(g.current, says(9, Depth::Checked, 0.0, "E5")));
        g.play("A1").unwrap();
        let own = g.current;
        assert_eq!(g.play("B2"), Err("Wait for your opponent's move.".into()));
        let answer = reply(&mut g, "E5");

        // The quick network alone never blames a move, however bad it looks.
        g.hear(own, says(9, Depth::Quick, -40.0, "E5"));
        assert!(g.comment(own, &settings, ABLE).is_none());
        // The check of the move arrives when the board already shows the reply.
        g.hear(own, says(9, Depth::Checked, -20.0, "E5"));
        let (_, note, _) = g.comment(own, &settings, ABLE).unwrap();
        assert_eq!((note.verdict, note.title.as_str()), (Some(Verdict::Blunder), "You played A1"));
        assert!(!note.text.contains("E5"), "the better move stays unnamed: {}", note.text);
        assert!(g.comment(own, &settings, ABLE).is_none(), "a move is judged once");
        let v = g.view(&settings, 1);
        assert_eq!((v.move_number, v.line[0].verdict, v.line[1].verdict), (2, Some(Verdict::Blunder), None));
        assert!(matches!(&v.thread[..], [ThreadEntry::Note { move_number: 1, can_take_back: true, .. }]));

        g.undo(None).unwrap();
        let v = g.view(&settings, 2);
        assert_eq!((v.move_number, v.line_length, v.thread.len(), v.board.contains(['X', 'O'])), (0, 0, 0, false));
        // Answers that were on their way belong to moves that are gone, and stay out.
        assert!(!g.hear(own, says(9, Depth::Checked, 3.0, "E5")) && !g.hear(answer, says(9, Depth::Checked, 3.0, "E5")));
        // The same move again is a new node, not judged by the old answers.
        g.play("A1").unwrap();
        assert_ne!(g.current, own);
        assert_eq!(g.view(&settings, 3).line[0].verdict, None);
    }

    fn two_people(size: u8) -> Game {
        let info = GameInfo { size, komi: 6.5, black: "Anna".into(), white: "Ben".into(), ..Default::default() };
        Game::start(1, Tree::new(&info).unwrap(), Player::two_people(), &Settings::default())
    }

    /// What a check says about the position after each move: both sides blunder on the first line.
    fn both_blunder(g: &mut Game) -> [NodeId; 3] {
        let start = g.current;
        g.play("A1").unwrap();
        let black = g.current;
        g.play("J9").unwrap();
        [start, black, g.current]
    }

    #[test]
    fn two_people_take_turns_and_nobody_is_waited_for() {
        let mut g = two_people(9);
        assert!(g.live() && g.two_people() && g.you().is_none() && g.kind() == GameKind::Play);
        assert_eq!(g.undo(None), Err("There is no move to take back yet.".into()));
        for (point, turn) in [("E5", Color::White), ("C3", Color::Black), ("G7", Color::White)] {
            g.play(point).unwrap();
            assert!(!g.needs_reply());
            let v = g.view(&Settings::default(), 1);
            assert_eq!((v.to_play, v.you, v.two_people, v.opponent, v.ended), (turn, None, true, None, false));
        }
        g.step(-1);
        assert!(g.play("D4").unwrap_err().contains("earlier move"));
        g.step(1);
        // One pass asks the other side, and the second one is the end.
        g.play("pass").unwrap();
        let v = g.view(&Settings::default(), 1);
        assert!(matches!(&v.thread[..], [ThreadEntry::Note { note, can_take_back: false, .. }] if note.title == "White passed" && note.text.starts_with("If Black passes too")), "{:?}", v.thread);
        assert!(!g.both_passed());
        g.play("pass").unwrap();
        assert!(g.both_passed() && !g.needs_reply());
        assert_eq!(g.view(&Settings::default(), 1).thread.len(), 1);
        g.end(String::new());
        assert!(g.uncounted());
        assert!(g.undo(None).is_err());
        // The game against the engine asks nobody else to pass.
        assert!(!new_game(9, Color::Black).two_people());
    }

    #[test]
    fn both_colours_get_a_note_also_when_the_reply_was_faster_than_the_check() {
        let settings = Settings::default();
        let mut g = two_people(9);
        let [start, black, white] = both_blunder(&mut g);
        for n in [start, black, white] { g.hear(n, says(9, Depth::Quick, 0.0, "E5")); }
        // Both sides of the newest move first, then the one before it.
        let mut order = vec![];
        while let Some(job) = g.next_in_front(ABLE) {
            order.push(job.node);
            let score = if job.node == black { -20.0 } else { 0.0 };
            g.hear(job.node, says(9, Depth::Checked, score, "E5"));
            for n in g.talked_about() { g.comment(n, &settings, ABLE); }
        }
        assert_eq!(order, [black, white, start]);
        let v = g.view(&settings, 1);
        let said: Vec<_> = v.thread.iter().map(|e| match e {
            ThreadEntry::Note { note, can_take_back, .. } => (note.title.as_str(), note.verdict, *can_take_back),
            _ => panic!("{e:?}"),
        }).collect();
        assert_eq!(said, [("White played J9", Some(Verdict::Blunder), true), ("Black played A1", Some(Verdict::Blunder), true)]);
        for e in &v.thread {
            let ThreadEntry::Note { note, .. } = e else { continue };
            let words: Vec<_> = note.text.split(|c: char| !c.is_alphabetic()).map(str::to_lowercase).collect();
            assert!(!words.iter().any(|w| ["you", "your", "opponent"].contains(&w.as_str())), "{}", note.text);
            assert!(!note.text.contains("E5"), "the better move stays unnamed: {}", note.text);
        }

        // Three moves on, the first note stays and offers nothing any more.
        g.play("E5").unwrap();
        g.play("D4").unwrap();
        let v = g.view(&settings, 1);
        assert!(v.thread.iter().all(|e| matches!(e, ThreadEntry::Note { can_take_back: false, .. })) && v.thread.len() == 2);
        // Quiet stays quiet.
        let mut g = two_people(9);
        let nodes = both_blunder(&mut g);
        for (n, score) in nodes.into_iter().zip([0.0, -20.0, 0.0]) { g.hear(n, says(9, Depth::Checked, score, "E5")); }
        let quiet = Settings { coach: sidestone_core::coach::CoachMode::Quiet, ..Settings::default() };
        assert!(nodes.iter().all(|&n| g.comment(n, &quiet, ABLE).is_none()));
    }

    #[test]
    fn a_check_goes_on_when_two_people_play_faster_than_the_engine() {
        let mut g = two_people(9);
        let hear_quick = |g: &mut Game| { let n = g.current; g.hear(n, says(9, Depth::Quick, 0.0, "E5")); };
        hear_quick(&mut g);
        g.play("A1").unwrap();
        hear_quick(&mut g);
        let job = g.next_in_front(ABLE).unwrap();
        for p in ["B2", "C3", "D4"] {
            g.play(p).unwrap();
            hear_quick(&mut g);
            assert!(g.still_wanted(&job, true, ABLE), "{p}");
        }
        g.hear(job.node, says(9, Depth::Checked, 0.0, "E5"));
        assert!(!g.still_wanted(&job, true, ABLE));
        // A note that comes three moves late is still said.
        let first = g.line(g.tip())[1];
        g.hear(first, says(9, Depth::Checked, -20.0, "E5"));
        assert!(g.talked_about().contains(&first) && g.comment(first, &Settings::default(), ABLE).is_some());
    }

    #[test]
    fn the_light_way_speaks_to_both_sides_too() {
        let settings = Settings::default();
        let mut g = two_people(9);
        g.check_lightly(true);
        let [start, black, white] = both_blunder(&mut g);
        // First looks alone blame nobody: checks of the last two moves come first.
        for (n, score) in [(start, 0.0), (black, -20.0), (white, 0.0)] { g.hear(n, says(9, Depth::First, score, "E5")); }
        assert!([black, white].iter().all(|&n| g.comment(n, &settings, ABLE).is_none()));
        let mut asked = 0;
        while let Some(job) = g.next_in_front(ABLE) {
            asked += 1;
            assert!(asked < 9, "asks for ever: {job:?}");
            let a = says(9, job.depth, if job.node == black { -20.0 } else { 0.0 }, "E5");
            if job.visits.is_some() { g.learn_more(job.node, a, job.asked) } else { g.learn(job.node, a, job.asked) };
        }
        for n in [white, black] {
            assert_eq!(g.comment(n, &settings, ABLE).unwrap().1.verdict, Some(Verdict::Blunder));
        }
    }

    #[test]
    fn two_people_take_back_the_move_that_was_meant_and_no_other() {
        let mut g = two_people(9);
        let [_, black, white] = both_blunder(&mut g);
        // The button on White's move.
        g.undo(Some((white, white))).unwrap();
        assert_eq!((g.current, g.tip()), (black, black));
        // It is pressed once more, or arrives late: the move is gone.
        assert!(g.undo(Some((white, white))).is_err());
        g.play("C3").unwrap();
        let white = g.current;
        // The person saw Black's move as the last one, but White has answered since.
        assert!(g.undo(Some((black, black))).unwrap_err().contains("gone on"));
        assert_eq!(g.tip(), white);
        // With both in sight, both go.
        g.undo(Some((black, white))).unwrap();
        assert_eq!((g.number(g.tip()), g.nodes.contains_key(&white)), (0, false));
        // The plain one takes one move, whoever played it.
        for p in ["E5", "C3", "G7"] { g.play(p).unwrap(); }
        g.undo(None).unwrap();
        assert_eq!((g.number(g.tip()), g.position(g.tip()).to_play()), (2, Color::Black));
        // One further back is not on offer.
        let line = g.line(g.tip());
        g.play("D7").unwrap();
        assert!(g.undo(Some((line[1], g.tip()))).is_err());
    }

    #[test]
    fn a_click_that_was_meant_for_one_side_never_moves_for_the_other() {
        let mut g = two_people(9);
        let seen = Some(g.tip());
        assert!(g.nothing_since(seen).is_ok());
        g.play("pass").unwrap();
        // The second half of a double click saw the board before the first pass.
        assert!(g.nothing_since(seen).unwrap_err().contains("gone on"));
        assert!(g.nothing_since(Some(g.tip())).is_ok() && g.nothing_since(None).is_ok());
        // Against the engine the turn itself says no.
        let mut g = new_game(9, Color::Black);
        g.play("pass").unwrap();
        assert!(g.nothing_since(Some(0)).is_ok());
    }

    #[test]
    fn every_phase_notice_speaks_to_both_of_two_people() {
        let settings = Settings::default();
        // The notice of the endgame was given, and the first moves of a middle game follow it.
        for two in [true, false] {
            let mut g = if two { two_people(9) } else { new_game(9, Color::Black) };
            for p in ["C3", "G7", "C7", "G3", "E5", "E3", "E7", "C5", "G5", "D4", "F6", "F4", "D6", "H5", "B5", "E2", "E8", "C4"] {
                let (tip, color) = (g.tip(), g.position(g.tip()).to_play());
                let node = g.append(tip, color, p.into()).unwrap();
                g.go(node).unwrap();
                g.hear(node, Analysis { score_stdev: 12.0, ..says(9, Depth::Checked, 0.0, "E5") });
            }
            g.notice(g.tip(), ENDGAME, String::new(), vec![]);
            g.announce_phase();
            let v = g.view(&settings, 1);
            let Some(ThreadEntry::Note { note, .. }) = v.thread.iter().rfind(|e| matches!(e, ThreadEntry::Note { note, .. } if note.title == FIGHT)) else { panic!("{:?}", v.thread) };
            assert_eq!(note.text.split(' ').any(|w| ["you", "your"].contains(&w)), !two, "{}", note.text);
        }
    }

    #[test]
    fn guided_coaching_treats_the_moves_of_two_people_as_their_own() {
        let guided = Settings { coach: sidestone_core::coach::CoachMode::Guided, ..Settings::default() };
        let mut g = two_people(9);
        let start = g.current;
        g.play("E5").unwrap();
        let black = g.current;
        g.play("E4").unwrap();
        let white = g.current;
        g.play("G7").unwrap();
        let third = g.current;
        // White loses a little, which only the side that played it would hear about.
        for (n, score) in [(start, 0.0), (black, 0.0), (white, 3.0), (third, 3.0)] { g.hear(n, says(9, Depth::Checked, score, "C7")); }
        let said: Vec<_> = [black, white, third].map(|n| g.comment(n, &guided, ABLE).is_some()).into();
        assert_eq!(said, [false, true, false], "a plain good move needs no word");
        assert!(g.comment(white, &Settings::default(), ABLE).is_none());
    }

    #[test]
    fn a_review_of_two_people_covers_both_or_the_side_that_was_chosen() {
        let mut g = two_people(9);
        let nodes = both_blunder(&mut g);
        for (n, score) in nodes.into_iter().zip([0.0, -20.0, 10.0]) { g.hear(n, says(9, Depth::Checked, score, "E5")); }
        g.end("W+R".into());
        let (both, black, white) = (g.review(None), g.review(Some(Color::Black)), g.review(Some(Color::White)));
        assert_eq!((both.moves.len(), both.total, both.headline.as_str()), (2, 2, "Two moves cost 50 points, all in the opening."));
        assert_eq!((black.moves[0].move_number, black.total, black.headline.as_str()), (1, 1, "One of Black's moves cost 20 points."));
        assert_eq!((white.moves[0].move_number, white.total, white.headline.as_str()), (2, 1, "One of White's moves cost 30 points."));
        // Against the engine it is always the person's own side, whatever is asked.
        let mut g = new_game(9, Color::Black);
        g.hear(g.current, says(9, Depth::Checked, 0.0, "E5"));
        g.play("A1").unwrap();
        g.hear(g.current, says(9, Depth::Checked, -20.0, "E5"));
        assert_eq!(g.review(Some(Color::White)), g.review(None));
        assert_eq!(g.review(None).headline, "One of your moves cost 20 points.");
    }

    #[test]
    fn a_game_of_two_people_is_saved_and_goes_on_and_an_old_notebook_still_loads() {
        let settings = Settings::default();
        let mut g = two_people(9);
        assert_eq!(g.unsaved(), (false, false), "an empty game is not kept");
        let nodes = both_blunder(&mut g);
        for (n, score) in nodes.into_iter().zip([0.0, -20.0, 0.0]) { g.hear(n, says(9, Depth::Checked, score, "E5")); }
        for n in g.talked_about() { g.comment(n, &settings, ABLE); }
        assert!(g.unsaved().0);
        let plan = g.save_plan(false).unwrap();
        let written = serde_json::to_value(&plan.notebook).unwrap();
        assert_eq!(written["player"], json!({ "you": null, "rank": "" }));
        let analyses = plan.analyses.iter().map(|(n, a)| (*n, (**a).clone())).collect();
        let mut back = Game::restore(2, "m1".into(), plan.tree.unwrap(), serde_json::from_value(written).unwrap(), analyses, &settings).unwrap();
        let v = back.view(&settings, 1);
        assert_eq!((v.two_people, v.ended, v.move_number, v.to_play, v.thread.len()), (true, false, 2, Color::Black, 2));
        assert_eq!((v.info.black.as_str(), v.info.white.as_str()), ("Anna", "Ben"));
        assert!(v.thread.iter().all(|e| matches!(e, ThreadEntry::Note { can_take_back: true, .. })));
        back.play("E5").unwrap();
        assert!(!back.needs_reply());

        // As the versions before this one wrote it.
        let old = json!({ "player": { "you": "white", "rank": "10k" }, "ended": false, "mainEnd": 1, "entries": [] });
        let tree = Tree::parse(b"(;SZ[9]KM[6.5]PB[Sidestone]PW[You];B[ee])").unwrap();
        let mut g = Game::restore(3, "m2".into(), tree, serde_json::from_value(old).unwrap(), HashMap::new(), &settings).unwrap();
        let v = g.view(&settings, 1);
        assert_eq!((v.you, v.two_people, v.opponent.as_deref(), v.ended), (Some(Color::White), false, Some("plays like 10 kyu"), false));
    }

    #[test]
    fn the_engine_is_asked_about_the_move_that_may_need_a_word_first() {
        let mut g = new_game(9, Color::Black);
        let start = g.current;
        g.play("E5").unwrap();
        let own = g.current;
        let first = g.next_in_front(ABLE).unwrap();
        assert_eq!((first.node, first.depth, first.line.moves.len()), (own, Depth::Quick, 1));
        g.hear(own, says(9, Depth::Quick, 0.0, "C3"));
        let tip = reply(&mut g, "C3");
        g.hear(tip, says(9, Depth::Quick, 0.0, "G7"));
        let mut order = vec![];
        while let Some(job) = g.next_in_front(ABLE) {
            assert_eq!(job.depth, Depth::Checked);
            order.push(job.node);
            g.hear(job.node, says(9, Depth::Checked, 0.0, "E5"));
        }
        assert_eq!(order, [start, own, tip]);
        assert!(g.next_in_front(Able { quick: true, checked: false }).is_none());
    }

    #[test]
    fn a_record_keeps_its_main_line_when_moves_are_tried() {
        let sgf = b"(;SZ[9]KM[6.5];B[ee];C[only words];W[cc];B[gg])";
        let mut g = Game::restore(1, "g1".into(), Tree::parse(sgf).unwrap(), Notebook::default(), HashMap::new(), &Settings::default()).unwrap();
        let settings = Settings::default();
        let v = g.view(&settings, 1);
        assert_eq!((v.move_number, v.line_length, v.ended, v.saved), (0, 3, true, true));
        g.step(100);
        let end = g.current;
        // Walking on leaves a running check alone, jumping away does not.
        g.nodes.values_mut().for_each(|n| n.quick = Some(Arc::new(says(9, Depth::Quick, 0.0, "E5"))));
        g.step(-1);
        let job = g.next_in_front(ABLE).unwrap();
        assert_eq!((job.node, job.depth), (g.current, Depth::Checked));
        g.step(1);
        assert!(g.still_wanted(&job, true, ABLE));
        g.hear(end, says(9, Depth::Checked, 0.0, "E5"));
        g.hear(job.node, says(9, Depth::Checked, 0.0, "E5"));
        assert!(!g.still_wanted(&job, true, ABLE));
        // Beyond the last move of the record is a variation too.
        g.play("C5").unwrap();
        let v = g.view(&settings, 2);
        assert_eq!((v.variation, v.move_number, v.line_length, v.saved), (true, 4, 4, false));
        g.go_to_main_line();
        assert_eq!((g.current, g.view(&settings, 3).line_length), (end, 3));
        // The record's own next move is no variation.
        g.step(-1);
        g.play("G3").unwrap();
        assert_eq!((g.current, g.view(&settings, 4).variation), (end, false));
        assert!(!g.unsaved().0, "trying moves does not write over the record");
        let plan = g.save_plan(true).unwrap();
        let again = Tree::parse(plan.tree.as_ref().unwrap().to_sgf().as_bytes()).unwrap();
        let g = Game::restore(2, "g1".into(), again, plan.notebook, HashMap::new(), &settings).unwrap();
        assert_eq!(g.line(g.tip()).len(), 4, "the tried move is kept, and still not part of the game");
    }

    #[test]
    fn a_saved_game_comes_back_with_its_thread_and_verdicts() {
        let settings = Settings::default();
        let mut g = new_game(9, Color::Black);
        g.hear(g.current, says(9, Depth::Checked, 0.0, "E5"));
        g.play("B1").unwrap();
        g.undo(None).unwrap();
        g.play("A1").unwrap();
        let own = g.current;
        g.hear(own, says(9, Depth::Checked, -20.0, "E5"));
        g.comment(own, &settings, ABLE).unwrap();
        reply(&mut g, "E5");
        g.say(own, false, |id, move_number| ThreadEntry::Answer { id, move_number, text: "So far".into(), sources: vec![], model: "m".into(), status: AnswerStatus::Streaming, error: None, dropped: 0, unread: false });
        let before = g.view(&settings, 1);

        let plan = g.save_plan(false).unwrap();
        let tree = Tree::parse(plan.tree.as_ref().unwrap().to_sgf().as_bytes()).unwrap();
        let notebook = serde_json::from_value(serde_json::to_value(&plan.notebook).unwrap()).unwrap();
        let analyses = plan.analyses.iter().map(|(n, a)| (*n, (**a).clone())).collect();
        let mut back = Game::restore(2, "m1".into(), tree, notebook, analyses, &settings).unwrap();
        let after = back.view(&settings, 1);
        assert_eq!((after.move_number, after.you, after.ended, after.board), (2, Some(Color::Black), false, before.board));
        assert_eq!(after.line[0].verdict, Some(Verdict::Blunder));
        assert_eq!(after.thread[0], before.thread[0]);
        assert!(matches!(&after.thread[1], ThreadEntry::Answer { status: AnswerStatus::Stopped, text, .. } if text == "So far"));
        back.undo(None).unwrap();
        assert_eq!(back.view(&settings, 2).move_number, 0);
    }

    #[test]
    fn a_move_against_the_rules_in_a_record_does_not_stop_the_analysis() {
        // White retakes a ko at once, which the engine would refuse as a line of moves.
        let sgf = b"(;SZ[9]KM[0]AB[ba][ab][bc]AW[ca][db][cc][bb]PL[B];B[cb];W[bb];B[gg])";
        let mut g = Game::restore(1, "g1".into(), Tree::parse(sgf).unwrap(), Notebook::default(), HashMap::new(), &Settings::default()).unwrap();
        let line = g.line(g.tip());
        assert!(Position::from_line(&g.tree.line(line[2]).unwrap()).is_err());
        for n in line {
            let told = Position::from_line(&g.engine_line(n).unwrap()).expect("the engine gets only legal lines");
            assert_eq!(told.board_string(), g.position(n).board_string());
            assert_eq!(told.to_play(), g.position(n).to_play());
        }
    }

    fn record(sgf: &str) -> Game {
        Game::restore(1, "g1".into(), Tree::parse(sgf.as_bytes()).unwrap(), Notebook::default(), HashMap::new(), &Settings::default()).unwrap()
    }

    #[test]
    fn a_remark_between_two_moves_does_not_hide_what_the_next_one_cost() {
        let settings = Settings { coach: sidestone_core::coach::CoachMode::Guided, ..Settings::default() };
        let mut g = record("(;SZ[9]KM[6.5];B[ee];W[gc];C[a remark on its own];B[aa];W[cg];AB[dd];B[gg])");
        let line = g.line(g.tip());
        for (i, &n) in line.iter().enumerate() {
            let score = if i >= 3 { -20.0 } else { 0.0 };
            assert!(g.hear(n, says(9, Depth::Checked, score, "E5")));
        }
        let v = g.view(&settings, 1);
        assert_eq!(v.line.iter().map(|m| m.verdict.is_some()).collect::<Vec<_>>(), [true, true, true, true, false], "after set-up stones the engine saw another board");
        assert_eq!(v.line[2].verdict, Some(Verdict::Blunder));
        assert!(g.next_moves(line[2]).contains(&line[3]), "the coach is told about the move behind the remark");
        g.go(line[3]).unwrap();
        assert_eq!(g.comment(line[3], &settings, ABLE).unwrap().1.verdict, Some(Verdict::Blunder));
        assert_eq!(g.review(None).moves.len(), 1);
    }

    #[test]
    fn a_loss_just_over_the_limit_is_called_a_mistake_only_after_a_second_look() {
        let settings = Settings::default();
        for (more, verdict) in [(-7.0, Verdict::Mistake), (-3.0, Verdict::Slack)] {
            let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg])");
            g.step(1);
            let (start, own) = (g.line(g.tip())[0], g.current);
            g.hear(own, says(9, Depth::Quick, 0.0, "E5"));
            g.hear(start, says(9, Depth::Checked, 0.0, "E5"));
            g.hear(own, says(9, Depth::Checked, -7.0, "E5"));
            assert!(g.comment(own, &settings, ABLE).is_none() && g.facts_of(own).unwrap().verdict.is_none());
            for node in [start, own] {
                let job = g.next_in_front(ABLE).unwrap();
                assert_eq!((job.node, job.visits), (node, Some(160)));
                assert!(g.still_wanted(&job, true, ABLE));
                g.hear_more(node, Analysis { visits: 160, ..says(9, Depth::Checked, if node == own { more } else { 0.0 }, "E5") });
                assert!(!g.still_wanted(&job, false, ABLE));
            }
            assert_eq!(g.view(&settings, 1).line[0].verdict, Some(verdict));
            // Then the move that a replay comes to next, and nothing after that.
            let (next, ahead) = (g.tip(), g.next_in_front(ABLE).unwrap());
            assert_eq!((ahead.node, ahead.visits), (next, None));
            g.hear(next, says(9, Depth::Checked, more, "E5"));
            assert!(g.next_in_front(ABLE).is_none());

            g.library_id = Some("g1".into());
            let plan = g.save_plan(true).unwrap();
            let notebook = serde_json::from_value(serde_json::to_value(&plan.notebook).unwrap()).unwrap();
            let analyses = plan.analyses.iter().map(|(n, a)| (*n, (**a).clone())).collect();
            let mut back = Game::restore(2, "g1".into(), plan.tree.unwrap(), notebook, analyses, &settings).unwrap();
            assert_eq!(back.view(&settings, 1).line[0].verdict, Some(verdict), "the second look is kept with the game");
        }
    }

    #[test]
    fn another_strong_network_ends_with_a_verdict_and_nothing_left_to_ask() {
        let settings = Settings::default();
        let by = |network: &str, visits, score| Analysis { network: network.into(), visits, ..says(9, Depth::Checked, score, "E5") };
        for told in [false, true] {
            let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg])");
            g.step(1);
            let (start, own) = (g.line(g.tip())[0], g.current);
            g.hear(own, says(9, Depth::Quick, 0.0, "E5"));
            g.hear(start, by("strong", 40, 0.0));
            g.hear(own, by("strong", 40, -7.0));
            // Changed between the first look and the second one.
            if told { g.new_network() }
            let mut asked = 0;
            while let Some(job) = g.next_in_front(ABLE) {
                asked += 1;
                assert!(asked < 9, "asks for ever: {job:?}");
                let (visits, score) = (job.visits.unwrap_or(40), if job.node == own { -7.0 } else { 0.0 });
                if job.visits.is_some() { g.hear_more(job.node, by("other", visits, score)) } else { g.hear(job.node, by("other", visits, score)) };
            }
            assert_eq!(g.view(&settings, 1).line[0].verdict, Some(Verdict::Mistake));
        }
    }

    #[test]
    fn a_checked_game_is_checked_again_by_a_new_network_and_keeps_its_verdicts_until_then() {
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg])");
        for (n, score) in g.line(g.tip()).into_iter().zip([0.0, -20.0, -20.0]) { g.hear(n, says(9, Depth::Checked, score, "E5")); }
        assert!(g.next_behind(ABLE, false).is_none());
        g.new_network();
        assert!(g.next_behind(ABLE, false).is_some());
        assert_eq!(g.view(&Settings::default(), 1).line[0].verdict, Some(Verdict::Blunder));
    }

    #[test]
    fn a_large_mistake_gets_a_second_look_too() {
        // 10.8 points at 40 visits were 25.8 at 400: a blunder that was only called a mistake.
        let settings = Settings::default();
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg])");
        g.step(1);
        let (start, own) = (g.line(g.tip())[0], g.current);
        g.hear(start, says(9, Depth::Checked, 0.0, "E5"));
        g.hear(own, says(9, Depth::Checked, -10.8, "E5"));
        assert_eq!(g.facts_of(own).unwrap().verdict, None);
        for (node, score) in [(start, 0.0), (own, -25.8)] {
            g.hear_more(node, Analysis { visits: 160, ..says(9, Depth::Checked, score, "E5") });
        }
        assert_eq!(g.view(&settings, 1).line[0].verdict, Some(Verdict::Blunder));
    }

    #[test]
    fn a_review_ends_when_the_passes_that_end_the_game_are_all_that_is_left() {
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg];B[];W[];B[])");
        for n in g.line(g.tip()) {
            while g.lacks(n, Depth::Checked) { g.hear(n, says(9, Depth::Checked, 0.0, "E5")); }
        }
        assert!(g.next_behind(ABLE, false).is_none());
        let review = g.review(None);
        assert_eq!((review.analysed, review.total), (3, 3), "{}", review.headline);
    }

    #[test]
    fn a_fight_after_the_endgame_began_is_told() {
        let mut g = new_game(9, Color::Black);
        g.hear(g.current, says(9, Depth::Checked, 0.0, "E5"));
        g.notice(g.current, ENDGAME, "Borders.".into(), vec![]);
        for (own, answer) in [("A1", "A9"), ("J1", "J9"), ("A3", "A7"), ("C1", "C9"), ("E1", "E9"), ("G1", "G9"), ("J3", "J7"), ("C3", "C7"), ("G3", "G7")] {
            g.play(own).unwrap();
            let node = g.current;
            reply(&mut g, answer);
            for n in [node, g.tip()] { g.hear(n, says(9, Depth::Checked, 0.0, "E5")); }
        }
        let title = |g: &Game| g.last_phase_notice();
        g.announce_phase();
        let first = title(&g);
        g.announce_phase();
        assert_eq!((first, title(&g)), (Some(FIGHT), Some(FIGHT)), "once is enough");
        assert_eq!(g.entries.len(), 2);
    }

    /// Answers every question of the background, `score` for the first looks and `checks` for the
    /// longer ones. Returns the positions of the first looks, the checks and the second looks.
    fn work_through(g: &mut Game, score: &dyn Fn(NodeId) -> f64, checks: &dyn Fn(NodeId) -> f64) -> [Vec<NodeId>; 3] {
        let [mut short, mut long, mut second] = [vec![], vec![], vec![]];
        while let Some(job) = g.next_behind(ABLE, false) {
            assert!(short.len() + long.len() < 99, "asks for ever: {job:?}");
            match job.depth {
                Depth::Quick => { g.hear(job.node, says(9, Depth::Quick, 0.0, "E5")); }
                Depth::First => {
                    assert!(long.is_empty(), "first looks come first");
                    g.looking.remove(&job.node);
                    g.hear(job.node, Analysis { visits: 4, ..says(9, Depth::First, score(job.node), "E5") });
                    short.push(job.node);
                }
                Depth::Checked if job.visits == Some(160) => {
                    g.hear_more(job.node, Analysis { visits: 160, ..says(9, Depth::Checked, checks(job.node), "E5") });
                    second.push(job.node);
                }
                Depth::Checked => {
                    assert!(second.is_empty(), "second looks come last");
                    g.hear(job.node, says(9, Depth::Checked, checks(job.node), "E5"));
                    long.push(job.node);
                }
            }
        }
        [short, long, second]
    }

    #[test]
    fn the_light_way_looks_again_before_it_says_mistake() {
        let settings = Settings::default();
        // The first looks see 3.5, 4 and 20 points; the checks 0, 20 and 7. Then one of 2.5 points.
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg];B[cc];W[];B[dd])");
        assert!(g.check_lightly(true));
        let line = g.line(g.tip());
        let at = |scores: [f64; 6]| { let line = line.clone(); move |n: NodeId| scores[line.iter().position(|&l| l == n).unwrap()] };
        let (first, checks) = (at([0.0, -3.5, 0.5, -19.5, -19.5, -22.0]), at([0.0, 0.0, 20.0, 13.0, 0.0, 0.0]));

        // Several helpers at once each get a position of their own, and none a check.
        while g.lacks(line[5], Depth::Quick) { let n = g.next_behind(ABLE, false).unwrap().node; g.hear(n, says(9, Depth::Quick, 0.0, "E5")); }
        let taken: Vec<_> = std::iter::from_fn(|| g.next_behind(ABLE, true)).map(|j| (j.node, j.depth)).collect();
        assert_eq!(taken, line.iter().map(|&n| (n, Depth::First)).collect::<Vec<_>>());
        assert!(g.next_behind(ABLE, false).is_none(), "checks wait for the last first look");
        for &(n, _) in &taken[..5] { g.hear(n, Analysis { visits: 4, ..says(9, Depth::First, first(n), "E5") }); }
        g.looking.clear();
        let v = g.view(&settings, 1);
        assert!(v.line.iter().all(|m| m.verdict < Some(Verdict::Mistake)), "never from the first look alone");
        assert_eq!(v.line.iter().map(|m| m.checking).collect::<Vec<_>>(), [true, true, true, false, false]);
        assert!(v.line[2].loss.is_none() && g.review(None).analysed == 1);
        assert_eq!(serde_json::to_value(g.save_plan(true).unwrap().notebook).unwrap()["doubts"], 3);

        // The loss of 7 is close to the limit, so it gets the second look of the thorough way too.
        assert_eq!(work_through(&mut g, &first, &checks), [vec![line[5]], line[..4].to_vec(), line[2..4].to_vec()]);
        let v = g.view(&settings, 2);
        assert_eq!(v.line.iter().map(|m| m.verdict).collect::<Vec<_>>(), [Some(Verdict::Good), Some(Verdict::Blunder), Some(Verdict::Mistake), Some(Verdict::Good), Some(Verdict::Slack)]);
        assert!(v.line.iter().all(|m| !m.checking));
        let r = g.review(None);
        assert_eq!((r.analysed, r.total, r.moves.len()), (5, 5, 2));

        // A saved game keeps all of it, and the way it is checked is asked for again.
        g.library_id = Some("g1".into());
        let plan = g.save_plan(true).unwrap();
        let notebook = serde_json::from_value(serde_json::to_value(&plan.notebook).unwrap()).unwrap();
        let analyses = plan.analyses.iter().map(|(n, a)| (*n, (**a).clone())).collect();
        let mut back = Game::restore(2, "g1".into(), plan.tree.unwrap(), notebook, analyses, &settings).unwrap();
        back.check_lightly(true);
        assert_eq!(serde_json::to_value(back.view(&settings, 2).line).unwrap(), serde_json::to_value(&v.line).unwrap());
        assert!(back.next_behind(ABLE, false).is_none());

        // The thorough way: what rests on first looks goes, what rests on checks stays.
        assert!(g.check_lightly(false) && !g.check_lightly(false));
        let v = g.view(&settings, 3);
        assert_eq!(v.line.iter().map(|m| m.verdict).collect::<Vec<_>>(), [Some(Verdict::Good), Some(Verdict::Blunder), Some(Verdict::Mistake), None, None]);
        assert_eq!(g.next_behind(ABLE, false).map(|j| (j.depth, j.visits)), Some((Depth::Checked, None)));
    }

    #[test]
    fn a_first_look_and_a_check_are_never_compared() {
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg];B[cc])");
        g.check_lightly(true);
        let line = g.line(g.tip());
        // The board got its check, the position after it a first look that is 20 points away.
        g.hear(line[1], says(9, Depth::Checked, 0.0, "E5"));
        g.hear(line[2], Analysis { visits: 4, ..says(9, Depth::First, 20.0, "E5") });
        assert!(g.view(&Settings::default(), 1).line.iter().all(|m| m.verdict.is_none() && !m.checking));
        // So the board gets a first look as well.
        let [short, long, _] = work_through(&mut g, &|n| if n == line[0] { 0.0 } else { 20.0 }, &|_| 0.0);
        assert!(short.contains(&line[1]) && short.len() == 3 && long.is_empty(), "{short:?} {long:?}");
        assert!(g.view(&Settings::default(), 1).line.iter().all(|m| m.verdict == Some(Verdict::Good) || m.verdict == Some(Verdict::Best)));
        // Other visits: the old check does not count any more, and nothing is judged from it.
        let mut settings = Settings::default();
        settings.engine.checked_visits = 200;
        g.configure(&settings, false);
        assert!(!g.is_checked(line[1]));
    }

    #[test]
    fn the_board_gets_its_check_at_once_in_the_light_way_too() {
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg];B[cc])");
        g.check_lightly(true);
        let line = g.line(g.tip());
        for &n in &line { g.hear(n, Analysis { visits: 4, ..says(9, Depth::First, if n == line[0] { 0.0 } else { -4.0 }, "E5") }); }
        g.go(line[1]).unwrap();
        let settings = Settings { coach: sidestone_core::coach::CoachMode::Guided, ..Settings::default() };
        assert!(g.comment(line[1], &settings, ABLE).is_none());
        for n in [line[1], line[0]] {
            let job = g.next_in_front(ABLE).unwrap();
            assert_eq!((job.node, job.depth, job.visits), (n, Depth::Checked, None));
            assert!(g.still_wanted(&job, true, ABLE));
            g.hear(n, says(9, Depth::Checked, if n == line[1] { -8.0 } else { 0.0 }, "E5"));
        }
        // The next move is fine, so it is not checked in advance. This one is close to the limit.
        assert!(g.comment(line[1], &settings, ABLE).is_none() && g.view(&settings, 1).line[0].checking);
        let more = |g: &mut Game, n, score| { g.hear_more(n, Analysis { visits: 160, ..says(9, Depth::Checked, score, "E5") }); };
        for n in [line[0], line[1]] {
            let job = g.next_in_front(ABLE).unwrap();
            assert_eq!((job.node, job.visits), (n, Some(160)));
            more(&mut g, n, if n == line[1] { -8.0 } else { 0.0 });
        }
        assert!(g.next_in_front(ABLE).is_none());
        assert_eq!(g.comment(line[1], &settings, ABLE).unwrap().1.verdict, Some(Verdict::Mistake));
        // What the coach said gives way when a longer look says something else.
        more(&mut g, line[1], -20.0);
        assert_eq!(g.comment(line[1], &settings, ABLE).unwrap().1.verdict, Some(Verdict::Blunder));
        assert_eq!(g.entries.len(), 1);
    }

    #[test]
    fn searches_of_different_length_are_not_compared() {
        let mut settings = Settings::default();
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg])");
        let line = g.line(g.tip());
        g.hear(line[0], says(9, Depth::Checked, 0.0, "E5"));
        settings.engine.checked_visits = 200;
        g.configure(&settings, false);
        g.hear(line[1], Analysis { visits: 200, ..says(9, Depth::Checked, -20.0, "E5") });
        assert_eq!(g.view(&settings, 1).line[0].verdict, None);
        assert!(g.lacks(line[0], Depth::Checked), "the old search is made again");
        g.hear(line[0], Analysis { visits: 200, ..says(9, Depth::Checked, 0.0, "E5") });
        assert_eq!(g.view(&settings, 2).line[0].verdict, Some(Verdict::Blunder));
    }

    /// One question of the background after another, answered by `score` with as many visits as asked.
    fn settle(g: &mut Game, score: &dyn Fn(NodeId) -> f64) -> Vec<(NodeId, u32)> {
        let mut asked = vec![];
        while let Some(job) = g.next_behind(ABLE, false) {
            assert!(asked.len() < 99, "asks for ever: {job:?}");
            g.looking.clear();
            let visits = if job.depth == Depth::First { 4 } else { job.asked };
            let a = Analysis { visits, ..says(9, job.depth, score(job.node), "E5") };
            if job.visits.is_some() { g.hear_more(job.node, a) } else { g.hear(job.node, a) };
            if job.depth != Depth::Quick { asked.push((job.node, visits)) }
        }
        asked
    }

    fn with_visits(visits: u32) -> Settings {
        let mut settings = Settings::default();
        settings.engine.checked_visits = visits;
        settings
    }

    #[test]
    fn two_second_looks_with_different_visits_are_not_compared() {
        for light in [false, true] {
            let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg];B[cc])");
            g.check_lightly(light);
            let line = g.line(g.tip());
            // Black's first move costs 8, and so does the second one.
            let score = |n: NodeId| [0.0, -8.0, -8.0, -16.0][line.iter().position(|&l| l == n).unwrap()];
            settle(&mut g, &score);
            let verdicts = |g: &mut Game| g.view(&Settings::default(), 1).line.iter().map(|m| m.verdict).collect::<Vec<_>>();
            assert_eq!(verdicts(&mut g), [Some(Verdict::Mistake), Some(Verdict::Good), Some(Verdict::Mistake)]);
            g.configure(&with_visits(100), false);
            // The position that both share gets a longer look, which sees more. White's answer would
            // be a blunder of 20 points against the old look beside it.
            g.learn_more(line[1], Analysis { visits: 402, ..says(9, Depth::Checked, -28.0, "E5") }, 400);
            assert!(g.sides(line[1]).is_none_or(|s| s.before.depth == Depth::Checked && s.visits == 40));
            assert_eq!(verdicts(&mut g)[1], Some(Verdict::Good), "160 visits against 402");
            settle(&mut g, &score);
            assert_eq!(verdicts(&mut g), [Some(Verdict::Blunder), Some(Verdict::Good), Some(Verdict::Mistake)]);
            for &n in &line[1..] {
                let (s, before) = (g.sides(n).unwrap(), g.before(n).unwrap());
                assert!(s.after.is_some() && (!s.second || g.nodes[&n].deep_visits == g.nodes[&before].deep_visits));
            }
        }
    }

    #[test]
    fn a_check_that_ran_while_the_visits_changed_does_not_count_as_a_new_one() {
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg])");
        g.step(1);
        let (start, own) = (g.line(g.tip())[0], g.current);
        g.hear(own, says(9, Depth::Quick, 0.0, "E5"));
        let old = g.next_in_front(ABLE).unwrap();
        assert_eq!((old.node, old.asked), (own, 40));
        g.configure(&with_visits(400), false);
        assert!(!g.still_wanted(&old, true, ABLE) && !g.still_wanted(&old, false, ABLE));
        // It was ready at that very moment. The new check beside it says something else.
        g.learn(own, says(9, Depth::Checked, -14.0, "E5"), old.asked);
        g.learn(start, Analysis { visits: 401, ..says(9, Depth::Checked, 0.0, "E5") }, 400);
        assert_eq!(g.view(&Settings::default(), 1).line[0].verdict, None);
        let again = g.next_in_front(ABLE).unwrap();
        assert_eq!((again.node, again.visits, again.asked), (own, None, 400));
        g.learn(own, Analysis { visits: 403, ..says(9, Depth::Checked, -14.0, "E5") }, 400);
        assert_eq!(g.view(&Settings::default(), 1).line[0].verdict, Some(Verdict::Blunder));

        // The same for a second look.
        g.learn(own, Analysis { visits: 400, ..says(9, Depth::Checked, -7.0, "E5") }, 400);
        let old = g.next_in_front(ABLE).unwrap();
        assert_eq!(old.visits, Some(1600));
        g.configure(&with_visits(100), false);
        assert!(!g.still_wanted(&old, false, ABLE));
    }

    #[test]
    fn a_first_look_does_not_take_back_what_checks_have_found() {
        for visits in [200, 10] {
            let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg];B[cc])");
            let line = g.line(g.tip());
            for &n in &line { g.hear(n, says(9, Depth::Checked, if n == line[0] { 0.0 } else { -14.0 }, "E5")); }
            let settings = with_visits(visits);
            g.library_id = Some("g1".into());
            let plan = g.save_plan(true).unwrap();
            let notebook: Notebook = serde_json::from_value(serde_json::to_value(&plan.notebook).unwrap()).unwrap();
            let analyses: HashMap<_, _> = plan.analyses.iter().map(|(n, a)| (*n, (**a).clone())).collect();
            let back = Game::restore(2, "g1".into(), plan.tree.unwrap(), notebook, analyses, &settings).unwrap();
            for (mut g, name) in [(g, "open"), (back, "opened again")] {
                g.configure(&settings, false);
                g.check_lightly(true);
                for &n in &line { g.hear(n, Analysis { visits: 4, ..says(9, Depth::First, 0.0, "E5") }); }
                assert_eq!(g.view(&settings, 1).line[0].verdict, Some(Verdict::Blunder), "{name}, {visits}");
                // One side gets a new check, and the old pair is gone. The verdict waits for the other side.
                g.hear(line[1], Analysis { visits, ..says(9, Depth::Checked, -14.0, "E5") });
                let v = g.view(&settings, 1);
                assert!(v.line[0].verdict == Some(Verdict::Blunder) && !v.line[0].short, "{name}, {visits}");
                let asked = settle(&mut g, &|n| if n == line[1] { -14.0 } else { 0.0 });
                assert_eq!(asked, [(line[0], visits)], "{name}: only this move is checked again");
                assert_eq!(g.view(&settings, 1).line[0].verdict, Some(Verdict::Blunder));
                assert_eq!(g.sides(line[1]).unwrap().visits, visits);
                // Checks may take it back.
                g.hear(line[1], Analysis { visits, ..says(9, Depth::Checked, 0.0, "E5") });
                assert_eq!(g.view(&settings, 1).line[0].verdict, Some(Verdict::Good));
            }
        }
    }

    #[test]
    fn more_visits_ask_again_about_the_mistakes_of_the_light_way_only() {
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg];B[cc])");
        let line = g.line(g.tip());
        for &n in &line { g.hear(n, says(9, Depth::Checked, if n == line[0] { 0.0 } else { -14.0 }, "E5")); }
        g.check_lightly(true);
        assert!(settle(&mut g, &|_| 0.0).is_empty());
        g.configure(&with_visits(200), false);
        let score = |n: NodeId| if n == line[0] { 0.0 } else { -14.0 };
        // The position after the mistake has only a new check now, so the next move gets first looks.
        assert_eq!(settle(&mut g, &score), [(line[0], 200), (line[1], 200), (line[1], 4), (line[2], 4)]);
        assert!(g.view(&Settings::default(), 1).line.iter().all(|m| m.verdict.is_some()));
    }

    #[test]
    fn a_network_that_is_new_does_not_clear_a_blunder_with_a_first_look() {
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg])");
        let line = g.line(g.tip());
        for &n in &line { g.hear(n, says(9, Depth::Checked, if n == line[0] { 0.0 } else { -14.0 }, "E5")); }
        g.check_lightly(true);
        g.new_network();
        let mut checks = 0;
        while let Some(job) = g.next_behind(ABLE, false) {
            g.looking.clear();
            assert_eq!(g.view(&Settings::default(), 1).line[0].verdict, Some(Verdict::Blunder));
            checks += u32::from(job.depth == Depth::Checked);
            assert!(checks < 9, "asks for ever: {job:?}");
            g.hear(job.node, Analysis { network: "other".into(), visits: if job.depth == Depth::First { 4 } else { 40 }, ..says(9, job.depth, 0.0, "E5") });
        }
        assert_eq!((checks, g.view(&Settings::default(), 1).line[0].verdict), (2, Some(Verdict::Good)));
    }

    #[test]
    fn a_move_that_was_tried_is_not_called_checking_when_nobody_checks_it() {
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg])");
        g.check_lightly(true);
        settle(&mut g, &|_| 0.0);
        g.play("G7").unwrap();
        let tried = g.current;
        let loss = |g: &mut Game| {
            for (n, score) in [(g.before(tried).unwrap(), 0.0), (tried, -7.0)] { g.hear(n, says(9, Depth::Checked, score, "E5")); }
        };
        loss(&mut g);
        let item = |g: &mut Game| g.view(&Settings::default(), 1).line.into_iter().find(|m| m.node == tried).unwrap();
        assert!(item(&mut g).checking, "its second look comes next");
        g.play("C7").unwrap();
        settle(&mut g, &|_| 0.0);
        // Nothing in front asks for more than the last move and its two sides.
        while let Some(job) = g.next_in_front(ABLE) {
            assert_eq!(job.visits, None);
            g.hear(job.node, says(9, job.depth, -7.0, "E5"));
        }
        let m = item(&mut g);
        assert_eq!((m.verdict, m.loss, m.checking), (None, None, false));
        assert_eq!(g.save_plan(true).unwrap().notebook.doubts, 0);
        g.step(-1);
        assert!(item(&mut g).checking && g.next_in_front(ABLE).unwrap().visits == Some(160));
    }

    #[test]
    fn the_place_in_a_game_is_named_as_in_its_file() {
        // The move C7 is taken back, so the numbers in memory and in the file part ways.
        let mut g = two_people(9);
        for p in ["E5", "C7"] { g.play(p).unwrap(); }
        g.undo(None).unwrap();
        for p in ["C3", "G7", "D4"] { g.play(p).unwrap(); }
        assert_eq!(g.saved_place(), None, "a game that goes on opens at its end anyway");
        g.step(-2);
        let plan = g.save_plan(false).unwrap();
        let (tree, notebook) = (Tree::parse(plan.tree.as_ref().unwrap().to_sgf().as_bytes()).unwrap(), serde_json::from_value(serde_json::to_value(&plan.notebook).unwrap()).unwrap());
        g.was_saved(plan.done("g1".into()));
        let place = g.saved_place().unwrap();
        assert_ne!(place, g.current);
        let mut back = Game::restore(2, "g1".into(), tree, notebook, HashMap::new(), &Settings::default()).unwrap();
        back.go(place).unwrap();
        let settings = Settings::default();
        let (was, is) = (g.view(&settings, 1), back.view(&settings, 1));
        assert_eq!((is.move_number, is.last_move, is.board), (2, was.last_move, was.board));
    }

    #[test]
    fn a_saved_game_says_whether_its_first_looks_count() {
        let mut g = record("(;SZ[9]KM[6.5];B[aa];W[gg])");
        g.check_lightly(true);
        settle(&mut g, &|_| 0.0);
        let v = g.view(&Settings::default(), 1);
        assert!(v.line.iter().all(|m| m.short && m.verdict == Some(Verdict::Good)), "good after a short look only");
        g.library_id = Some("g1".into());
        let plan = g.save_plan(true).unwrap();
        assert_eq!((plan.notebook.light, plan.notebook.doubts), (true, 0));
        g.was_saved(plan.done("g1".into()));
        assert!(!g.unsaved().1);
        g.check_lightly(false);
        assert!(g.unsaved().1 && !g.save_plan(false).unwrap().notebook.light);
        assert_eq!(g.review(None).analysed, 0);
    }

    #[test]
    fn a_file_made_of_set_up_stones_and_remarks_opens_fast_or_not_at_all() {
        let from = std::time::Instant::now();
        let many = |n: usize, node: &str| format!("(;SZ[19]{};B[aa])", node.repeat(n));
        let mut g = record(&many(4000, ";AB[dd]AW[ee]"));
        assert_eq!(g.view(&Settings::default(), 1).line_length, 1);
        g.step(1);
        assert_eq!(g.engine_line(g.current).unwrap().setup.len(), 2);
        let too_many = Tree::parse(many(60_000, ";C[x]").as_bytes()).unwrap();
        assert!(Game::restore(1, "g".into(), too_many, Notebook::default(), HashMap::new(), &Settings::default()).is_err());
        assert!(from.elapsed().as_secs() < 5, "{:?}", from.elapsed());
    }
}
