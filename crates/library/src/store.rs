//! The library folder:
//! - `games/<id>.sgf`: one file per game that is the person's own, came from OGS, or was
//!   changed after it came in a collection.
//! - `collections/<key>.sgf`: a downloaded collection as one SGF file with many games. A hundred
//!   thousand small files would take four times the space and minutes to write.
//! - `collections/<key>.json`: the version we have, and the games the person deleted from it.
//! - `notes/<id>.json`: the conversation and the analyses of a game.
//! - `index.db`: an SQLite index of all that, for the list and the search. It holds nothing of
//!   its own: opening the library compares it with the files and reads again what differs.
//!
//! An id starts with "m" for the person's own games and "g" for downloaded ones. Ids of games
//! that come from outside are made from the moves, so notes find their game again when a
//! collection is removed and downloaded once more.
use crate::{Result, iso_time};
use rusqlite::{Connection, OptionalExtension, Transaction, params, params_from_iter, types::Value as Sql};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sidestone_core::sgf::{MAX_BYTES, Tree};
use sidestone_core::types::{Color, Depth, GameInfo};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA_VERSION: i64 = 2;
const SCHEMA: &str = "
CREATE TABLE game(
    n INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, shelf INTEGER NOT NULL, size INTEGER NOT NULL,
    moves INTEGER NOT NULL, added INTEGER NOT NULL, date TEXT NOT NULL, hash TEXT NOT NULL,
    source TEXT, analysed INTEGER NOT NULL, open INTEGER NOT NULL, stamp TEXT, search TEXT NOT NULL);
CREATE INDEX game_order ON game(added DESC, date, n);
CREATE INDEX game_shelf ON game(shelf, added DESC, date, n);
CREATE INDEX game_hash ON game(hash);
CREATE INDEX game_source ON game(source) WHERE source IS NOT NULL;
CREATE TABLE card(n INTEGER PRIMARY KEY, info TEXT NOT NULL, thumb BLOB NOT NULL);
CREATE TABLE collection(c INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, name TEXT NOT NULL, stamp TEXT NOT NULL);
CREATE TABLE member(c INTEGER NOT NULL, n INTEGER NOT NULL, start INTEGER, length INTEGER, PRIMARY KEY(c, n)) WITHOUT ROWID;
CREATE INDEX member_game ON member(n);
";

/// The collection of games imported from OGS one by one.
const OGS_KEY: &str = "ogs";
const OGS_NAME: &str = "Online Go Server";
/// The collection that holds all the others; a game in a smaller one is shown under that.
pub(crate) const WHOLE_KEY: &str = "games";
/// The thumbnail shows the board after this many moves.
const THUMB_MOVES: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shelf {
    /// Played here, or opened from the person's files.
    Local,
    Downloaded,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryGame {
    pub id: String,
    pub shelf: Shelf,
    pub info: GameInfo,
    pub moves: u32,
    pub added: String,
    pub collection: Option<String>,
    /// The board after 60 moves or the last, row by row from the top left: ".", "X", "O".
    pub thumb: String,
    /// All its moves have been checked by the strong network.
    pub analysed: bool,
    /// A game played here, against the engine or by two people, that can still be played on. After
    /// two passes it cannot, also while it waits for its count. The names in a file prove nothing.
    pub unfinished: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibraryQuery {
    pub shelf: Option<Shelf>,
    /// Words that must all be found among players, event, date, place and name of the game.
    pub text: String,
    pub collection: Option<String>,
    pub size: Option<u8>,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CollectionCount {
    pub name: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibraryPage {
    pub total: u32,
    pub games: Vec<LibraryGame>,
    /// Every collection in the library, whatever the query.
    pub collections: Vec<CollectionCount>,
}

/// What the app keeps beside a game. The library only counts the checked positions in it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Sidecar {
    pub thread: Value,
    pub analyses: Value,
}

impl Sidecar {
    /// How many positions the strong network has looked at. The app keeps its short looks with the
    /// notes. They count when the game is checked the light way and none waits for a longer one.
    fn checked(&self) -> u32 {
        let light = self.thread["light"] == true;
        if light && self.thread["doubts"].as_u64() > Some(0) { return 0 }
        let depth = json!(Depth::Checked);
        let mut nodes: HashSet<String> = self.analyses.as_object().into_iter().flatten().filter(|(_, a)| a["depth"] == depth).map(|(n, _)| n.clone()).collect();
        nodes.extend(self.thread["firstLooks"].as_array().filter(|_| light).into_iter().flatten().map(|look| look[0].to_string()));
        nodes.len() as u32
    }

    /// A game played here, unlike a record, that is not over.
    fn open(&self) -> bool {
        self.thread["player"].is_object() && self.thread["ended"] != true
    }

    fn about(&self) -> About {
        About { checked: self.checked(), open: self.open() }
    }
}

/// What the index takes from the notes of a game.
#[derive(Debug, Clone, Copy, Default)]
struct About { checked: u32, open: bool }

/// What came of adding a game from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Added {
    New(String),
    /// The same moves are already on that shelf.
    Already(String),
}

/// Kept in `collections/<key>.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct CollectionFile {
    pub name: String,
    pub etag: Option<String>,
    /// Ids of games the person deleted from this collection.
    pub removed: HashSet<String>,
}

pub struct Library {
    dir: PathBuf,
    // Two connections, so that the list still answers while a collection is being added.
    read: Mutex<Connection>,
    write: Mutex<Connection>,
}

impl Library {
    /// Opens or makes the library in this folder. Quick when the index is up to date; without
    /// one, every game is read again.
    pub fn open(dir: &Path) -> Result<Library> {
        for folder in ["games", "collections", "notes"] {
            fs::create_dir_all(dir.join(folder)).map_err(|e| format!("Could not make the library folder: {e}"))?;
        }
        Self::with_index(dir).or_else(|_| {
            // Damaged, or from another version. Everything in it can be read from the games.
            for name in ["index.db", "index.db-wal", "index.db-shm"] {
                remove_file(&dir.join(name))?;
            }
            Self::with_index(dir)
        })
    }

    fn with_index(dir: &Path) -> Result<Library> {
        let path = dir.join("index.db");
        let write = connect(&path).map_err(index_error)?;
        let read = connect(&path).map_err(index_error)?;
        let library = Library { dir: dir.to_path_buf(), read: Mutex::new(read), write: Mutex::new(write) };
        library.upgrade()?;
        library.sync()?;
        Ok(library)
    }

    /// Adds to the index of version 0.1.0 what the notes say. Made anew it would lose when each game
    /// came here, and with that the order of the list.
    fn upgrade(&self) -> Result<()> {
        let mut db = lock(&self.write);
        let tx = db.transaction().map_err(index_error)?;
        if tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).map_err(index_error)? == SCHEMA_VERSION { return Ok(()) }
        tx.execute_batch("ALTER TABLE game ADD COLUMN open INTEGER NOT NULL DEFAULT 0").map_err(index_error)?;
        for (id, _) in files_in(&self.dir.join("notes"), "json") {
            let open = self.sidecar(&id).ok().flatten().is_some_and(|s| s.open());
            if open { tx.execute("UPDATE game SET open = 1 WHERE id = ?", [id]).map_err(index_error)?; }
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION).map_err(index_error)?;
        tx.commit().map_err(index_error)
    }

    /// Forgets the index and reads every game again.
    pub fn rebuild(&self) -> Result<()> {
        lock(&self.write)
            .execute_batch("BEGIN; DELETE FROM game; DELETE FROM card; DELETE FROM collection; DELETE FROM member; COMMIT;")
            .map_err(index_error)?;
        self.sync()
    }

    pub fn list(&self, query: &LibraryQuery) -> Result<LibraryPage> {
        let mut wanted: Vec<&str> = vec![];
        let mut values: Vec<Sql> = vec![];
        if let Some(shelf) = query.shelf {
            wanted.push("shelf = ?");
            values.push(shelf_number(shelf).into());
        }
        if let Some(size) = query.size {
            wanted.push("size = ?");
            values.push(i64::from(size).into());
        }
        if let Some(name) = &query.collection {
            wanted.push("n IN (SELECT n FROM member JOIN collection USING(c) WHERE name = ?)");
            values.push(name.clone().into());
        }
        for word in fold(&query.text).split_whitespace().take(8) {
            wanted.push("instr(search, ?) > 0");
            values.push(word.to_string().into());
        }
        let wanted = if wanted.is_empty() { "1".to_string() } else { wanted.join(" AND ") };
        let db = lock(&self.read);
        let run = || -> rusqlite::Result<LibraryPage> {
            let count = format!("SELECT count(*) FROM game WHERE {wanted}");
            let total = db.prepare_cached(&count)?.query_row(params_from_iter(&values), |r| r.get(0))?;
            let mut paged = values.clone();
            paged.extend([i64::from(query.limit.min(500)).into(), i64::from(query.offset).into()]);
            let page = format!(
                "SELECT {CARD} FROM (SELECT n FROM game WHERE {wanted} ORDER BY added DESC, date, n LIMIT ? OFFSET ?) AS page
                 JOIN game USING(n) JOIN card USING(n) ORDER BY added DESC, date, n"
            );
            let games = db.prepare_cached(&page)?.query_map(params_from_iter(&paged), read_card)?.collect::<rusqlite::Result<_>>()?;
            let collections = db
                .prepare_cached("SELECT name, count(*) FROM member JOIN collection USING(c) GROUP BY c ORDER BY key = ?, name")?
                .query_map([WHOLE_KEY], |r| Ok(CollectionCount { name: r.get(0)?, count: r.get(1)? }))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(LibraryPage { total, games, collections })
        };
        run().map_err(index_error)
    }

    pub fn get(&self, id: &str) -> Result<LibraryGame> {
        lock(&self.read)
            .query_row(&format!("SELECT {CARD} FROM game JOIN card USING(n) WHERE id = ?"), [id], read_card)
            .optional()
            .map_err(index_error)?
            .ok_or_else(gone)
    }

    pub fn load(&self, id: &str) -> Result<Tree> {
        // Held to the end: a collection may not be replaced between finding a game and reading it.
        let db = lock(&self.read);
        let (own, place) = db
            .query_row("SELECT stamp IS NOT NULL, n FROM game WHERE id = ?", [id], |r| Ok((r.get::<_, bool>(0)?, r.get::<_, i64>(1)?)))
            .optional()
            .map_err(index_error)?
            .ok_or_else(gone)?;
        let failed = |e: std::io::Error| format!("Could not read the game: {e}");
        let bytes = if own {
            read_bounded(&self.game_path(id)).map_err(failed)?
        } else {
            let (key, start, length): (String, i64, i64) = db
                .query_row("SELECT key, start, length FROM member JOIN collection USING(c) WHERE n = ? AND start IS NOT NULL", [place], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .map_err(index_error)?;
            let mut file = File::open(self.collection_path(&key, "sgf")).map_err(failed)?;
            file.seek(SeekFrom::Start(start as u64)).map_err(failed)?;
            let mut bytes = vec![0; (length as usize).min(MAX_BYTES)];
            file.read_exact(&mut bytes).map_err(failed)?;
            bytes
        };
        Tree::parse(&bytes).map_err(|e| e.to_string())
    }

    /// Saves a game played or changed here. Without an id it becomes a new game of the person's.
    /// A downloaded game keeps its place and its id; the collection's file is not touched.
    pub fn save(&self, id: Option<&str>, tree: &Tree) -> Result<String> {
        let id = match id {
            Some(id) if known_id(id) => id.to_string(),
            Some(_) => return Err(gone()),
            None => new_id(),
        };
        let row = Row::of(tree);
        let mut db = lock(&self.write);
        let stamp = self.write_game(&id, tree, true)?;
        let tx = db.transaction().map_err(index_error)?;
        put_own(&tx, &id, &row, now(), &stamp, self.noted()(&id)).map_err(index_error)?;
        tx.commit().map_err(index_error)?;
        Ok(id)
    }

    /// Adds games from outside, all or as many as go well. The same game is kept once per shelf.
    pub fn add(&self, shelf: Shelf, trees: &[Tree]) -> Result<Vec<Added>> {
        // Before the lock, so that large games do not keep others from saving.
        let rows: Vec<Row> = trees.iter().map(Row::of).collect();
        let mut db = lock(&self.write);
        let tx = db.transaction().map_err(index_error)?;
        let mut done = vec![];
        let (now, noted) = (now(), self.noted());
        for (tree, row) in trees.iter().zip(rows) {
            let there = tx
                .prepare_cached("SELECT id FROM game WHERE hash = ? AND shelf = ?")
                .and_then(|mut q| q.query_row(params![row.hash, shelf_number(shelf)], |r| r.get(0)).optional())
                .map_err(index_error)?;
            if let Some(id) = there {
                done.push(Added::Already(id));
                continue;
            }
            let id = id_of(shelf, &row.hash);
            let stamp = self.write_game(&id, tree, false)?;
            put_own(&tx, &id, &row, now, &stamp, noted(&id)).map_err(index_error)?;
            done.push(Added::New(id));
        }
        tx.commit().map_err(index_error)?;
        Ok(done)
    }

    /// Deletes games and their notes. Ids that are not there are passed over.
    pub fn delete(&self, ids: &[String]) -> Result<()> {
        let mut db = lock(&self.write);
        let tx = db.transaction().map_err(index_error)?;
        let mut removed: HashMap<String, Vec<String>> = HashMap::new();
        for id in ids.iter().filter(|id| known_id(id)) {
            let keys = tx
                .prepare_cached("SELECT key FROM member JOIN collection USING(c) JOIN game USING(n) WHERE id = ? AND start IS NOT NULL")
                .and_then(|mut q| q.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>())
                .map_err(index_error)?;
            for key in keys {
                removed.entry(key).or_default().push(id.clone());
            }
            remove_file(&self.game_path(id))?;
            remove_file(&self.notes_path(id))?;
            tx.execute("DELETE FROM card WHERE n = (SELECT n FROM game WHERE id = ?)", [id])
                .and_then(|_| tx.execute("DELETE FROM member WHERE n = (SELECT n FROM game WHERE id = ?)", [id]))
                .and_then(|_| tx.execute("DELETE FROM game WHERE id = ?", [id]))
                .map_err(index_error)?;
        }
        for (key, ids) in removed {
            let mut about = self.collection_file(&key)?.unwrap_or_default();
            about.removed.extend(ids);
            self.write_collection_file(&key, &about)?;
        }
        tx.commit().map_err(index_error)
    }

    pub fn sidecar(&self, id: &str) -> Result<Option<Sidecar>> {
        if !known_id(id) {
            return Ok(None);
        }
        let path = self.notes_path(id);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("Could not read the notes of this game: {e}")),
        };
        Ok(serde_json::from_slice(&bytes).ok().or_else(|| {
            // Put a damaged file aside, so that the next save does not write over it.
            let _ = fs::rename(&path, path.with_extension("damaged"));
            None
        }))
    }

    pub fn set_sidecar(&self, id: &str, sidecar: &Sidecar) -> Result<()> {
        if !known_id(id) {
            return Err(gone());
        }
        let bytes = serde_json::to_vec(sidecar).map_err(|e| e.to_string())?;
        let db = lock(&self.write);
        write_atomic(&self.notes_path(id), &bytes, true).map_err(|e| format!("Could not save the notes: {e}"))?;
        let about = sidecar.about();
        db.execute("UPDATE game SET analysed = moves > 0 AND ? >= moves, open = ? WHERE id = ?", params![about.checked, about.open, id]).map_err(index_error)?;
        Ok(())
    }

    /// The game that was downloaded from this address, if it is here. The person's own files are
    /// not asked: what an address in them says is not certain, nor that the game was over.
    pub fn from_source(&self, source: &str) -> Result<Option<String>> {
        lock(&self.read)
            .prepare_cached("SELECT id FROM game WHERE source = ? AND shelf = 1 LIMIT 1")
            .and_then(|mut q| q.query_row([source], |r| r.get(0)).optional())
            .map_err(index_error)
    }

    // --- collections ---

    /// How many games of a collection are here. None when it is not installed.
    pub(crate) fn collection_size(&self, key: &str) -> Result<Option<u32>> {
        if !self.collection_path(key, "sgf").exists() {
            return Ok(None);
        }
        lock(&self.read)
            .query_row("SELECT count(*) FROM member JOIN collection USING(c) WHERE key = ?", [key], |r| r.get(0))
            .map(Some)
            .map_err(index_error)
    }

    pub(crate) fn collection_file(&self, key: &str) -> Result<Option<CollectionFile>> {
        match fs::read(self.collection_path(key, "json")) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("Could not read the collection: {e}")),
        }
    }

    fn write_collection_file(&self, key: &str, about: &CollectionFile) -> Result<()> {
        let bytes = serde_json::to_vec(about).map_err(|e| e.to_string())?;
        write_atomic(&self.collection_path(key, "json"), &bytes, true).map_err(|e| format!("Could not save the collection: {e}"))
    }

    pub(crate) fn collection_path(&self, key: &str, extension: &str) -> PathBuf {
        self.dir.join("collections").join(format!("{key}.{extension}"))
    }

    /// Puts a finished collection file in place of the old one, with its games in the index.
    pub(crate) fn install(&self, key: &str, file: &Path, about: &CollectionFile, games: &[Placed]) -> Result<()> {
        let mut db = lock(&self.write);
        let path = self.collection_path(key, "sgf");
        let tx = db.transaction().map_err(index_error)?;
        let stamp = stamp(file).map_err(|e| format!("Could not read the collection: {e}"))?;
        put_collection(&tx, key, about, &stamp, games, self.noted()).map_err(index_error)?;
        // From here until the commit nobody may read, or they would look in the new file with
        // places of the old one.
        let _reading = lock(&self.read);
        self.write_collection_file(key, about)?;
        fs::rename(file, &path).map_err(|e| format!("Could not save the collection: {e}"))?;
        tx.commit().map_err(index_error)
    }

    /// Removes a collection. Games the person changed stay; notes stay for another time.
    pub(crate) fn uninstall(&self, key: &str) -> Result<()> {
        let mut db = lock(&self.write);
        let tx = db.transaction().map_err(index_error)?;
        drop_collection(&tx, key).map_err(index_error)?;
        let _reading = lock(&self.read);
        remove_file(&self.collection_path(key, "sgf"))?;
        remove_file(&self.collection_path(key, "json"))?;
        tx.commit().map_err(index_error)
    }

    // --- files ---

    fn game_path(&self, id: &str) -> PathBuf {
        self.dir.join("games").join(format!("{id}.sgf"))
    }

    fn notes_path(&self, id: &str) -> PathBuf {
        self.dir.join("notes").join(format!("{id}.json"))
    }

    fn write_game(&self, id: &str, tree: &Tree, durable: bool) -> Result<String> {
        let path = self.game_path(id);
        write_atomic(&path, tree.to_sgf().as_bytes(), durable)
            .and_then(|()| stamp(&path))
            .map_err(|e| format!("Could not save the game: {e}"))
    }

    /// Tells what the notes of a game say about it. Looks in the notes folder once, not once per game.
    fn noted(&self) -> impl Fn(&str) -> About {
        let noted: HashSet<String> = files_in(&self.dir.join("notes"), "json").into_iter().map(|(id, _)| id).collect();
        move |id| if noted.contains(id) { self.sidecar(id).ok().flatten().map(|s| s.about()).unwrap_or_default() } else { About::default() }
    }

    /// Makes the index say what the files say.
    fn sync(&self) -> Result<()> {
        let mut db = lock(&self.write);
        let tx = db.transaction().map_err(index_error)?;
        let known = |sql: &str| -> rusqlite::Result<HashMap<String, String>> { tx.prepare(sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect() };

        let mut indexed = known("SELECT key, stamp FROM collection WHERE stamp <> ''").map_err(index_error)?;
        for (key, path) in files_in(&self.dir.join("collections"), "sgf") {
            let Ok(stamp) = stamp(&path) else { continue };
            if indexed.remove(&key).as_ref() != Some(&stamp) {
                let about = self.collection_file(&key)?.unwrap_or_else(|| CollectionFile { name: key.clone(), ..Default::default() });
                let games = read_collection(&path, &about.removed)?;
                put_collection(&tx, &key, &about, &stamp, &games, self.noted()).map_err(index_error)?;
            }
        }
        for key in indexed.keys() {
            drop_collection(&tx, key).map_err(index_error)?;
        }

        let noted = self.noted();
        let mut indexed = known("SELECT id, stamp FROM game WHERE stamp IS NOT NULL").map_err(index_error)?;
        for (id, path) in files_in(&self.dir.join("games"), "sgf") {
            let Ok(stamp) = stamp(&path) else { continue };
            if !known_id(&id) || indexed.remove(&id).as_ref() == Some(&stamp) {
                continue;
            }
            // One damaged file must not close the library.
            let Some(tree) = read_bounded(&path).ok().and_then(|b| Tree::parse(&b).ok()) else { continue };
            put_own(&tx, &id, &Row::of(&tree), changed(&path), &stamp, noted(&id)).map_err(index_error)?;
        }
        for id in indexed.keys() {
            tx.execute("UPDATE game SET stamp = NULL WHERE id = ?", [id]).map_err(index_error)?;
        }
        sweep(&tx).map_err(index_error)?;
        tx.commit().map_err(index_error)
    }
}

// ---------------------------------------------------------------------------------------------
// The index

/// A game as the index holds it.
pub(crate) struct Row {
    pub hash: String,
    size: u8,
    moves: u32,
    date: String,
    source: Option<String>,
    search: String,
    info: String,
    thumb: Vec<u8>,
}

/// A game and where it is in its collection's file.
pub(crate) struct Placed {
    pub row: Row,
    pub start: i64,
    pub length: i64,
}

impl Row {
    pub fn of(tree: &Tree) -> Row {
        let info = tree.info();
        let line = tree.main_line();
        let plays: Vec<_> = line.iter().filter_map(|&n| tree.play(n).map(|p| (n, p))).collect();
        let mut hash = Sha256::new();
        hash.update([info.size]);
        let mut stone = |mark: char, point: &str| {
            hash.update([mark as u8]);
            hash.update(point);
        };
        for &node in &line {
            let setup = tree.setup(node);
            let mut stones: Vec<_> = setup.stones.iter().map(|s| (if s.color == Color::Black { 'X' } else { 'O' }, s.point.as_str())).collect();
            stones.extend(setup.cleared.iter().map(|p| ('.', p.as_str())));
            // The order in which a file lists its handicap stones means nothing.
            stones.sort();
            stones.iter().for_each(|(mark, point)| stone(*mark, point));
            if let Some(play) = tree.play(node) {
                stone(if play.color == Color::Black { 'B' } else { 'W' }, &play.point);
            }
        }
        // Two unfinished or empty records are only the same game if the players and day agree.
        if plays.len() < 20 {
            hash.update(format!("{}|{}|{}|{}", info.black, info.white, info.date, info.event));
        }
        let hash = hash.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect();
        let shown = plays.get(THUMB_MOVES - 1).or(plays.last()).map(|(n, _)| *n).unwrap_or(tree.root());
        Row {
            hash,
            size: info.size,
            moves: plays.len() as u32,
            date: sort_date(&info.date),
            source: crate::ogs::ogs_source(&info),
            search: search_text(&info),
            info: serde_json::to_string(&info).unwrap_or_default(),
            thumb: pack_board(&tree.position(shown).board_string()),
        }
    }
}

const CARD: &str = "id, shelf, moves, added, analysed, open, info, thumb, size,
    (SELECT name FROM member JOIN collection USING(c) WHERE member.n = game.n ORDER BY key = 'games' LIMIT 1)";

fn read_card(r: &rusqlite::Row) -> rusqlite::Result<LibraryGame> {
    let size: u8 = r.get(8)?;
    let info: GameInfo = serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default();
    Ok(LibraryGame {
        id: r.get(0)?,
        shelf: if r.get::<_, i64>(1)? == 0 { Shelf::Local } else { Shelf::Downloaded },
        moves: r.get(2)?,
        added: iso_time(r.get(3)?),
        analysed: r.get(4)?,
        unfinished: r.get::<_, bool>(5)? && info.result.is_empty(),
        info,
        thumb: unpack_board(&r.get::<_, Vec<u8>>(7)?, usize::from(size) * usize::from(size)),
        collection: r.get(9)?,
    })
}

fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(10))?;
    db.pragma_update(None, "journal_mode", "wal")?;
    db.pragma_update(None, "synchronous", "normal")?;
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version == 0 {
        db.execute_batch(&format!("BEGIN; {SCHEMA} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?;
    } else if !(1..=SCHEMA_VERSION).contains(&version) {
        return Err(rusqlite::Error::InvalidQuery);
    }
    db.query_row("SELECT count(*) FROM collection", [], |_| Ok(()))?;
    Ok(db)
}

fn put_row(tx: &Transaction, id: &str, row: &Row, added: i64, stamp: Option<&str>, about: About) -> rusqlite::Result<i64> {
    let shelf = shelf_number(if id.starts_with('m') { Shelf::Local } else { Shelf::Downloaded });
    // `added`, `analysed` and `open` stay as they were when the game is already here.
    let n = tx
        .prepare_cached(
            "INSERT INTO game(id, shelf, size, moves, added, date, hash, source, analysed, open, stamp, search)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET size = ?3, moves = ?4, date = ?6, hash = ?7, source = ?8, stamp = ?11, search = ?12
             RETURNING n",
        )?
        .query_row(params![id, shelf, row.size, row.moves, added, row.date, row.hash, row.source, row.moves > 0 && about.checked >= row.moves, about.open, stamp, row.search], |r| r.get(0))?;
    tx.prepare_cached("INSERT OR REPLACE INTO card(n, info, thumb) VALUES(?, ?, ?)")?.execute(params![n, row.info, row.thumb])?;
    Ok(n)
}

/// A game with a file of its own.
fn put_own(tx: &Transaction, id: &str, row: &Row, added: i64, stamp: &str, about: About) -> rusqlite::Result<()> {
    let n = put_row(tx, id, row, added, Some(stamp), about)?;
    if row.source.is_some() && id.starts_with('g') {
        tx.execute("INSERT OR IGNORE INTO collection(key, name, stamp) VALUES(?, ?, '')", [OGS_KEY, OGS_NAME])?;
        tx.execute("INSERT OR IGNORE INTO member(c, n) SELECT c, ? FROM collection WHERE key = ?", params![n, OGS_KEY])?;
    }
    Ok(())
}

fn put_collection(tx: &Transaction, key: &str, about: &CollectionFile, stamp: &str, games: &[Placed], noted: impl Fn(&str) -> About) -> rusqlite::Result<()> {
    let c: i64 = tx.query_row(
        "INSERT INTO collection(key, name, stamp) VALUES(?1, ?2, ?3) ON CONFLICT(key) DO UPDATE SET name = ?2, stamp = ?3 RETURNING c",
        [key, &about.name, stamp],
        |r| r.get(0),
    )?;
    tx.execute("DELETE FROM member WHERE c = ?", [c])?;
    let now = now();
    for game in games {
        let id = id_of(Shelf::Downloaded, &game.row.hash);
        let there: Option<i64> = tx.prepare_cached("SELECT n FROM game WHERE id = ?")?.query_row([&id], |r| r.get(0)).optional()?;
        let n = match there {
            Some(n) => n,
            None => put_row(tx, &id, &game.row, now, None, noted(&id))?,
        };
        tx.prepare_cached("INSERT OR IGNORE INTO member(c, n, start, length) VALUES(?, ?, ?, ?)")?.execute(params![c, n, game.start, game.length])?;
    }
    sweep(tx)
}

fn drop_collection(tx: &Transaction, key: &str) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM member WHERE c = (SELECT c FROM collection WHERE key = ?)", [key])?;
    tx.execute("DELETE FROM collection WHERE key = ?", [key])?;
    sweep(tx)
}

/// Takes out games that are in no file any more.
fn sweep(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(
        "DELETE FROM game WHERE stamp IS NULL AND n NOT IN (SELECT n FROM member WHERE start IS NOT NULL);
         DELETE FROM card WHERE n NOT IN (SELECT n FROM game);
         DELETE FROM member WHERE n NOT IN (SELECT n FROM game);",
    )
}

/// Finds the games in a collection file we wrote ourselves, by counting parentheses outside values.
fn read_collection(path: &Path, removed: &HashSet<String>) -> Result<Vec<Placed>> {
    let bytes = fs::read(path).map_err(|e| format!("Could not read the collection: {e}"))?;
    let mut spans = vec![];
    let (mut depth, mut start, mut at) = (0usize, 0, 0);
    let mut in_value = false;
    while at < bytes.len() {
        match (bytes[at], in_value) {
            (b'\\', true) => at += 1,
            (b']', true) => in_value = false,
            (_, true) => {}
            (b'[', _) => in_value = true,
            (b'(', _) => {
                if depth == 0 {
                    start = at;
                }
                depth += 1;
            }
            (b')', _) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    spans.push(start..at + 1);
                }
            }
            _ => {}
        }
        at += 1;
    }
    let read = |span: &Range<usize>| {
        let row = Row::of(&Tree::parse(&bytes[span.clone()]).ok()?);
        Some(Placed { row, start: span.start as i64, length: span.len() as i64 })
    };
    // The whole database takes one core half a minute.
    let share = spans.len().div_ceil(std::thread::available_parallelism().map_or(1, |n| n.get())).max(1);
    let mut games: Vec<Placed> = std::thread::scope(|scope| {
        let parts: Vec<_> = spans.chunks(share).map(|part| scope.spawn(move || part.iter().filter_map(read).collect::<Vec<_>>())).collect();
        parts.into_iter().flat_map(|part| part.join().unwrap_or_default()).collect()
    });
    let mut seen = HashSet::new();
    games.retain(|game| {
        let id = id_of(Shelf::Downloaded, &game.row.hash);
        !removed.contains(&id) && seen.insert(id)
    });
    Ok(games)
}

// ---------------------------------------------------------------------------------------------
// Search

/// Names of one person. A game under one of them is found under all.
const SAME_PERSON: &[&[&str]] = &[
    &["Honinbo Shusaku", "Yasuda Shusaku", "Kuwahara Shusaku"],
    &["Honinbo Shusai", "Tamura Hoju", "Tamura Yasuhisa"],
    &["Honinbo Jowa", "Kadono Jowa"],
    &["Honinbo Shuwa", "Tsuchiya Shuwa"],
    &["Honinbo Shuho", "Murase Shuho"],
    &["Inoue Gennan Inseki", "Hattori Rittetsu"],
    &["Go Seigen", "Wu Qingyuan"],
    &["Rin Kaiho", "Lin Haifeng"],
    &["Cho Chikun", "Jo Chikun", "Cho Ch'i-hun"],
    &["Lee Sedol", "Yi Se-tol"],
    &["Lee Changho", "Yi Ch'ang-ho"],
    &["Cho Hunhyun", "Cho Hun-hyeon"],
    &["Takagawa Kaku", "Takagawa Shukaku", "Honinbo Shukaku"],
    &["Fujisawa Hideyuki", "Fujisawa Shuko"],
];

fn search_text(info: &GameInfo) -> String {
    let game_name = info.extra.get("GN").map_or("", String::as_str);
    let mut text = fold(&[info.black.as_str(), &info.white, &info.event, &info.date, &info.place, game_name].join("\n"));
    static NAMES: LazyLock<Vec<Vec<String>>> = LazyLock::new(|| SAME_PERSON.iter().map(|names| names.iter().map(|n| fold(n)).collect()).collect());
    let players = fold(&format!("{}\n{}", info.black, info.white));
    for names in NAMES.iter() {
        if names.iter().any(|n| players.contains(n)) {
            names.iter().for_each(|n| text.extend(["\n", n]));
        }
    }
    text
}

/// Small letters without accents or apostrophes, for the text and for what the person types.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        out.push(match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' | 'đ' => 'd',
            'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
            'ì'..='ï' | 'ī' | 'ı' => 'i',
            'ł' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
            'ř' => 'r',
            'ś' | 'š' | 'ş' | 'ș' => 's',
            'ť' | 'ţ' | 'ț' => 't',
            'ù'..='ü' | 'ū' | 'ŭ' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            '\'' | '’' | '`' | '\u{300}'..='\u{36f}' => continue,
            c => c,
        });
    }
    out
}

/// "ca. 1650" to "1650", "1846-09-11,14" to itself. No year sorts last.
fn sort_date(date: &str) -> String {
    let b = date.as_bytes();
    let year = b.windows(4).position(|w| w.iter().all(u8::is_ascii_digit));
    year.map_or("9999".into(), |at| date[at..].chars().take(10).collect())
}

// ---------------------------------------------------------------------------------------------
// Small things

/// Four points to a byte.
fn pack_board(board: &str) -> Vec<u8> {
    let cell = |c: &u8| match c { b'X' => 1, b'O' => 2, _ => 0 };
    board.as_bytes().chunks(4).map(|four| four.iter().enumerate().fold(0, |byte, (i, c)| byte | cell(c) << (2 * i))).collect()
}

fn unpack_board(packed: &[u8], points: usize) -> String {
    (0..points).map(|i| match packed.get(i / 4).map_or(0, |byte| byte >> (2 * (i % 4)) & 3) { 1 => 'X', 2 => 'O', _ => '.' }).collect()
}

fn shelf_number(shelf: Shelf) -> i64 {
    match shelf { Shelf::Local => 0, Shelf::Downloaded => 1 }
}

pub(crate) fn id_of(shelf: Shelf, hash: &str) -> String {
    format!("{}{hash}", if shelf == Shelf::Local { 'm' } else { 'g' })
}

/// An id becomes a file name, so nothing else may pass for one.
fn known_id(id: &str) -> bool {
    id.len() == 17 && id.starts_with(['m', 'g']) && id[1..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn new_id() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let seed = format!("{nanos} {} {}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    let hash: String = Sha256::digest(seed).iter().take(8).map(|b| format!("{b:02x}")).collect();
    id_of(Shelf::Local, &hash)
}

fn gone() -> String {
    "This game is no longer in the library.".into()
}

fn index_error(e: rusqlite::Error) -> String {
    format!("The library's index could not be used: {e}")
}

fn lock(db: &Mutex<Connection>) -> MutexGuard<'_, Connection> {
    db.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> i64 {
    seconds(SystemTime::now())
}

fn seconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn changed(path: &Path) -> i64 {
    fs::metadata(path).and_then(|m| m.modified()).map_or_else(|_| now(), seconds)
}

/// Changes whenever the file does.
fn stamp(path: &Path) -> std::io::Result<String> {
    let meta = fs::metadata(path)?;
    let nanos = meta.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    Ok(format!("{nanos}:{}", meta.len()))
}

fn files_in(dir: &Path, extension: &str) -> Vec<(String, PathBuf)> {
    let paths = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    paths.filter(|p| p.extension().is_some_and(|x| x == extension)).filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), p))).collect()
}

fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(format!("Could not delete a file of the library: {e}")),
        _ => Ok(()),
    }
}

/// At most one byte more than a record may have, so that the reader refuses it by itself.
pub(crate) fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = vec![];
    File::open(path)?.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Writes beside the file and swaps it in, so that a crash leaves the old file whole. `durable`
/// waits for the disk: for what exists nowhere else.
fn write_atomic(path: &Path, bytes: &[u8], durable: bool) -> std::io::Result<()> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let write = || {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        if durable {
            file.sync_all()?;
        }
        drop(file);
        fs::rename(&tmp, path)
    };
    write().inspect_err(|_| drop(fs::remove_file(&tmp)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, SHUSAKU, SHUSAKU_2};
    use serde_json::json;
    use sidestone_core::types::Play;

    fn tree(text: &str) -> Tree {
        Tree::parse(text.as_bytes()).unwrap()
    }

    fn all(text: &str) -> LibraryQuery {
        LibraryQuery { text: text.into(), limit: 100, ..Default::default() }
    }

    fn new_id_of(added: Vec<Added>) -> String {
        match added.into_iter().next() {
            Some(Added::New(id)) => id,
            other => panic!("not added: {other:?}"),
        }
    }

    /// Installs these games as the collection "shusaku".
    fn install(library: &Library, games: &[&str]) {
        let new = library.collection_path("shusaku", "sgf.part");
        let mut text = String::new();
        let mut placed = vec![];
        for game in games {
            let game = tree(game).to_sgf();
            placed.push(Placed { row: Row::of(&tree(&game)), start: text.len() as i64, length: game.len() as i64 });
            text.push_str(&game);
        }
        fs::write(&new, text).unwrap();
        let about = CollectionFile { name: "Honinbo Shusaku".into(), ..Default::default() };
        library.install("shusaku", &new, &about, &placed).unwrap();
    }

    #[test]
    fn only_a_game_played_here_without_a_result_is_unfinished() {
        let dir = Folder::new("unfinished");
        let library = Library::open(&dir).unwrap();
        let notes = |you: Value| Sidecar { thread: json!({ "player": { "you": you, "rank": "" } }), analyses: json!({}) };
        let ours = library.save(None, &tree("(;PB[Anna]PW[Ben]SZ[9];B[ee])")).unwrap();
        library.set_sidecar(&ours, &notes(Value::Null)).unwrap();
        let mine = library.save(None, &tree("(;PB[You]PW[Sidestone]SZ[9];B[cc])")).unwrap();
        library.set_sidecar(&mine, &notes(json!("black"))).unwrap();
        // The same names in a file of somebody else's, which no game here goes on from.
        let file = library.save(None, &tree("(;PB[You]PW[Sidestone]SZ[9];B[gg])")).unwrap();
        library.set_sidecar(&file, &Sidecar { thread: json!({ "player": null }), analyses: json!({}) }).unwrap();
        let state = |l: &Library| [&ours, &mine, &file].map(|id| l.get(id).unwrap().unfinished);
        assert_eq!(state(&library), [true, true, false]);
        library.rebuild().unwrap();
        assert_eq!(state(&library), [true, true, false]);
        library.save(Some(&ours), &tree("(;PB[Anna]PW[Ben]SZ[9]RE[B+R];B[ee])")).unwrap();
        assert_eq!(state(&library), [false, true, false]);
        // Both passed, and there was no engine to count: it is over all the same.
        library.set_sidecar(&mine, &Sidecar { thread: json!({ "player": { "you": null, "rank": "" }, "ended": true }), analyses: json!({}) }).unwrap();
        assert_eq!(state(&library), [false, false, false]);
        library.rebuild().unwrap();
        assert_eq!(state(&library), [false, false, false]);
    }

    #[test]
    fn an_index_of_the_first_version_keeps_its_order_and_learns_which_games_go_on() {
        let dir = Folder::new("upgrade");
        let library = Library::open(&dir).unwrap();
        install(&library, &[SHUSAKU, SHUSAKU_2]);
        let ogs = new_id_of(library.add(Shelf::Downloaded, &[tree("(;SZ[9]PB[c]SO[https://online-go.com/game/7];B[aa])")]).unwrap());
        let mine = library.save(None, &tree("(;PB[You]PW[Sidestone]SZ[9];B[cc])")).unwrap();
        library.set_sidecar(&mine, &Sidecar { thread: json!({ "player": { "you": "black", "rank": "10k" }, "ended": false }), analyses: json!({}) }).unwrap();
        // Long ago the collection, then the two others, and the index as version 0.1.0 leaves it.
        lock(&library.write).execute_batch("UPDATE game SET added = 1000; UPDATE game SET added = 2000 WHERE stamp IS NOT NULL; ALTER TABLE game DROP COLUMN open; PRAGMA user_version = 1").unwrap();
        drop(library);
        for _ in 0..2 {
            let library = Library::open(&dir).unwrap();
            let list = library.list(&all("")).unwrap().games;
            assert_eq!(list.iter().map(|g| g.added == iso_time(2000)).collect::<Vec<_>>(), [true, true, false, false]);
            assert!(list[..2].iter().any(|g| g.id == ogs));
            assert_eq!(list.iter().filter(|g| g.unfinished).map(|g| &g.id).collect::<Vec<_>>(), [&mine]);
            library.set_sidecar(&mine, &Sidecar { thread: json!({ "player": { "you": "black", "rank": "10k" } }), analyses: json!({}) }).unwrap();
            library.save(None, &tree("(;SZ[9];B[aa])")).map(|id| library.delete(&[id])).unwrap().unwrap();
        }
    }

    #[test]
    fn a_lost_or_damaged_index_is_made_again_from_the_files() {
        let dir = Folder::new("rebuild");
        let library = Library::open(&dir).unwrap();
        // A comment with parentheses must not confuse where a game ends.
        install(&library, &[SHUSAKU, "(;PB[a]PW[b]SZ[9]C[odd ) \\] ( text];B[ee](;W[cc])(;W[gg]))", SHUSAKU_2]);
        let own = library.save(None, &tree("(;PB[You]PW[Sidestone 10k]SZ[9]DT[2026-12-01];B[ee];W[cc])")).unwrap();
        let notes = |depth: &str| Sidecar { thread: json!(["hello"]), analyses: json!({"0": {"depth": "checked"}, "1": {"depth": depth}}) };
        library.set_sidecar(&own, &notes("quick")).unwrap();
        assert!(!library.get(&own).unwrap().analysed, "a quick look checks nothing");
        // Short looks count as well, but not while one of them has left a doubt.
        let short = |doubts: u32, light: bool| Sidecar { thread: json!({"doubts": doubts, "light": light, "firstLooks": [[0, {}], [1, {}]]}), ..notes("quick") };
        library.set_sidecar(&own, &short(1, true)).unwrap();
        assert!(!library.get(&own).unwrap().analysed);
        library.set_sidecar(&own, &short(0, false)).unwrap();
        assert!(!library.get(&own).unwrap().analysed, "nor when the game is checked in full after all");
        library.set_sidecar(&own, &short(0, true)).unwrap();
        assert!(library.get(&own).unwrap().analysed);
        library.set_sidecar(&own, &notes("checked")).unwrap();
        let ogs = new_id_of(library.add(Shelf::Downloaded, &[tree("(;SZ[9]PB[c]SO[https://online-go.com/game/7];B[aa])")]).unwrap());
        let gone = library.list(&all("1846-09-11")).unwrap().games.remove(0);
        library.delete(std::slice::from_ref(&gone.id)).unwrap();

        let forget_added = |mut page: LibraryPage| {
            page.games.iter_mut().for_each(|g| g.added.clear());
            page.games.sort_by(|a, b| a.id.cmp(&b.id));
            page
        };
        let before = forget_added(library.list(&all("")).unwrap());
        assert_eq!(before.total, 4);
        assert!(before.games.iter().find(|g| g.id == own).unwrap().analysed);
        drop(library);
        for damage in [None, Some("not a database, but long enough to be looked at".repeat(200))] {
            for name in ["index.db", "index.db-wal", "index.db-shm"] {
                let _ = fs::remove_file(dir.join(name));
            }
            if let Some(text) = damage {
                fs::write(dir.join("index.db"), text).unwrap();
            }
            let library = Library::open(&dir).unwrap();
            assert_eq!(forget_added(library.list(&all("")).unwrap()), before);
            assert_eq!(library.from_source("https://online-go.com/game/7").unwrap(), Some(ogs.clone()));
            for game in &before.games {
                assert_eq!(library.load(&game.id).unwrap().info(), game.info);
            }
            assert_eq!(library.sidecar(&own).unwrap().unwrap().thread, json!(["hello"]));
        }
    }

    #[test]
    fn games_are_found_by_other_names_accents_and_year() {
        let dir = Folder::new("search");
        let library = Library::open(&dir).unwrap();
        library.add(Shelf::Local, &[tree("(;PB[Müller]PW[Ōta]EV[Berlin Open]DT[1999-05-01];B[aa])"), tree(SHUSAKU)]).unwrap();
        let found = |text: &str| library.list(&all(text)).unwrap().games.into_iter().map(|g| g.info.black).collect::<Vec<_>>();
        // The file says "Yasuda Shusaku", as he was called then.
        for text in ["honinbo shusaku", "KUWAHARA", "gennan 1846", "yasuda"] {
            assert_eq!(found(text), ["Yasuda Shusaku"], "{text}");
        }
        for text in ["muller", "ota berlin", "1999", "MÜLL"] {
            assert_eq!(found(text), ["Müller"], "{text}");
        }
        assert!(found("muller 1846").is_empty());
        assert!(found("100%").is_empty());
        let nine = LibraryQuery { size: Some(9), ..all("") };
        assert_eq!(library.list(&nine).unwrap().total, 0);
    }

    #[test]
    fn the_same_moves_are_kept_once_on_a_shelf() {
        let dir = Folder::new("dedupe");
        let library = Library::open(&dir).unwrap();
        let first = new_id_of(library.add(Shelf::Local, &[tree(SHUSAKU)]).unwrap());
        let renamed = SHUSAKU.replace("Yasuda Shusaku", "Someone Else");
        assert_eq!(library.add(Shelf::Local, &[tree(&renamed)]).unwrap(), [Added::Already(first)]);
        // Two games that have hardly begun are only the same if the players are.
        let begun = |name: &str| tree(&format!("(;PB[{name}]SZ[9];B[ee])"));
        let two = library.add(Shelf::Local, &[begun("a"), begun("b"), begun("a")]).unwrap();
        assert!(matches!(two.as_slice(), [Added::New(_), Added::New(_), Added::Already(_)]));
        install(&library, &[SHUSAKU]);
        assert_eq!(library.list(&all("")).unwrap().total, 4);
    }

    #[test]
    fn a_collection_leaves_but_a_changed_game_stays() {
        let dir = Folder::new("changed");
        let library = Library::open(&dir).unwrap();
        install(&library, &[SHUSAKU, SHUSAKU_2]);
        let page = library.list(&LibraryQuery { collection: Some("Honinbo Shusaku".into()), limit: 1, offset: 1, ..Default::default() }).unwrap();
        assert_eq!((page.total, page.games.len(), page.collections[0].count), (2, 1, 2));
        let id = &page.games[0].id;
        let mut game = library.load(id).unwrap();
        let end = *game.main_line().last().unwrap();
        game.add_move(end - 1, &Play { color: Color::Black, point: "A1".into() }).unwrap();
        assert_eq!(&library.save(Some(id), &game).unwrap(), id);
        library.uninstall("shusaku").unwrap();
        let left = library.list(&all("")).unwrap();
        assert_eq!((left.total, &left.games[0].id, left.collections.len()), (1, id, 0));
        assert_eq!(library.load(id).unwrap().children(end - 1).len(), 2);
    }

    #[test]
    fn the_picture_shows_the_board_after_sixty_moves() {
        let game = tree(SHUSAKU);
        let row = Row::of(&game);
        let shown = unpack_board(&row.thumb, 361);
        assert_eq!(shown, game.position(60).board_string());
        assert_ne!(shown, game.position(61).board_string());
        assert_eq!(row.moves, 325);
    }

    #[test]
    fn an_id_cannot_leave_the_library_folder() {
        let dir = Folder::new("ids");
        let library = Library::open(&dir.join("library")).unwrap();
        fs::write(dir.join("mine.sgf"), "x").unwrap();
        for id in ["../../mine", "m../../../../mine", "", "m0123456789ABCDEF"] {
            assert!(library.save(Some(id), &tree(SHUSAKU)).is_err());
            assert!(library.set_sidecar(id, &Sidecar::default()).is_err());
            assert!(library.load(id).is_err());
            library.delete(&[id.to_string()]).unwrap();
        }
        assert!(dir.join("mine.sgf").exists());
    }
}
