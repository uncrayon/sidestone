//! Finished games from the Online Go Server (online-go.com).
//!
//! OGS serves games that are still being played to anyone who asks, so the only guard against
//! analysing one is ours: nothing is kept unless the server says `phase == "finished"`.
//! Games are read as JSON, never as SGF: it costs the server less and leaves out what the
//! players said to each other.
use crate::store::{Added, Library, Shelf};
use crate::{Result, USER_AGENT, iso_date};
use futures_util::StreamExt;
use reqwest::header::{ACCEPT, RETRY_AFTER};
use reqwest::{Client, Url, redirect};
use serde::Serialize;
use serde_json::Value;
use sidestone_core::board::Point;
use sidestone_core::sgf::{SgfError, Tree};
use sidestone_core::types::{Color, GameInfo, Play, Rules};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const HOST: &str = "https://online-go.com";
const PAGE: u32 = 50;
const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_WAIT: Duration = Duration::from_secs(30);
const REMEMBER: Duration = Duration::from_secs(300);
const TRIES: u32 = 4;

const STILL_PLAYING: &str = "This game is still being played. You can add it to the library once it is finished.";
const PRIVATE: &str = "This game is private, so Sidestone cannot get it.";
const NOT_FOUND: &str = "OGS has no such game.";
const UNCLEAR: &str = "OGS sent an answer Sidestone does not understand. Try again later.";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OgsPlayer {
    pub id: u64,
    pub name: String,
    pub rank: String,
    pub professional: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OgsGame {
    pub id: u64,
    pub black: String,
    pub white: String,
    pub black_rank: String,
    pub white_rank: String,
    pub date: String,
    pub size: u8,
    pub handicap: u32,
    /// As SGF writes it: "B+R", "W+5.5", "Void".
    pub result: String,
    pub in_library: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OgsPage {
    pub games: Vec<OgsGame>,
    pub more: bool,
}

/// One for the whole app: it keeps the requests in line, one at a time and a second apart.
pub struct Ogs {
    client: Client,
    host: String,
    gap: Duration,
    last: tokio::sync::Mutex<Option<Instant>>,
    recent: Mutex<HashMap<String, (Instant, Value)>>,
}

impl Ogs {
    pub fn new() -> Result<Ogs> {
        Ogs::at(HOST, Duration::from_secs(1))
    }

    fn at(host: &str, gap: Duration) -> Result<Ogs> {
        let client = Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(15))
            // A game that does not exist takes OGS ten seconds to look up.
            .timeout(Duration::from_secs(40))
            .redirect(redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Ogs { client, host: host.into(), gap, last: Default::default(), recent: Default::default() })
    }

    /// Players whose name starts with this text.
    pub async fn players(&self, query: &str) -> Result<Vec<OgsPlayer>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(vec![]);
        }
        let found = self.get("/api/v1/players/", &[("username__istartswith", query), ("page_size", "20")], NOT_FOUND).await?;
        let player = |p: &Value| {
            let professional = p["professional"].as_bool().unwrap_or(false);
            Some(OgsPlayer { id: p["id"].as_u64()?, name: name(&p["username"]), rank: rank(&p["ranking"], professional), professional })
        };
        Ok(found["results"].as_array().ok_or(UNCLEAR)?.iter().filter_map(player).collect())
    }

    /// A player's finished games, newest first. Pages start at 1. Games Sidestone cannot open
    /// (teams, large or oblong boards) are left out, so a page may hold fewer than 50.
    pub async fn games(&self, library: &Library, player: u64, page: u32) -> Result<OgsPage> {
        let (page, size) = (page.max(1).to_string(), PAGE.to_string());
        let filter = [("ended__isnull", "false"), ("annulled", "false"), ("ordering", "-ended"), ("page_size", &size), ("page", &page)];
        let found = self.get(&format!("/api/v1/players/{player}/games/"), &filter, "OGS has no more games of this player.").await?;
        let mut games: Vec<OgsGame> = found["results"].as_array().ok_or(UNCLEAR)?.iter().filter_map(listed).collect();
        for game in &mut games {
            game.in_library = library.from_source(&link(game.id))?.is_some();
        }
        Ok(OgsPage { games, more: found["next"].is_string() })
    }

    /// Adds one finished game to the downloaded shelf, by its number or a pasted link. Returns
    /// its library id.
    pub async fn import(&self, library: &Library, reference: &str) -> Result<String> {
        let id = game_id(reference)?;
        if let Some(here) = library.from_source(&link(id))? {
            return Ok(here);
        }
        let game = self.get(&format!("/termination-api/game/{id}"), &[], NOT_FOUND).await?;
        let tree = record(id, &game)?;
        match library.add(Shelf::Downloaded, &[tree])?.pop() {
            Some(Added::New(id) | Added::Already(id)) => Ok(id),
            None => Err(UNCLEAR.into()),
        }
    }

    async fn get(&self, path: &str, query: &[(&str, &str)], missing: &str) -> Result<Value> {
        let mut url = Url::parse(&format!("{}{path}", self.host)).map_err(|e| e.to_string())?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let key = url.to_string();
        // The lock is held to the end, so the next request waits for this one's answer.
        let mut last = self.last.lock().await;
        if let Some((at, value)) = self.recent().get(&key) && at.elapsed() < REMEMBER {
            return Ok(value.clone());
        }
        for attempt in 1..=TRIES {
            if let Some(rest) = last.and_then(|at| self.gap.checked_sub(at.elapsed())) {
                tokio::time::sleep(rest).await;
            }
            let sent = self.client.get(url.clone()).header(ACCEPT, "application/json").send().await;
            *last = Some(Instant::now());
            let response = sent.map_err(offline)?;
            let status = response.status().as_u16();
            let asked = response.headers().get(RETRY_AFTER).and_then(|v| v.to_str().ok()?.trim().parse().ok()).map(Duration::from_secs);
            match status {
                200 => {
                    let value: Value = serde_json::from_slice(&body(response).await?).map_err(|_| UNCLEAR)?;
                    *last = Some(Instant::now());
                    // Whole games are not remembered: finished ones are in the library, and
                    // the others may finish at any moment.
                    if !path.starts_with("/termination-api/") {
                        let mut recent = self.recent();
                        recent.retain(|_, (at, _)| at.elapsed() < REMEMBER);
                        recent.insert(key, (Instant::now(), value.clone()));
                    }
                    return Ok(value);
                }
                // A missing game is "400: Error 404 resolving game".
                400 | 404 => return Err(missing.into()),
                401 | 403 => return Err("OGS does not let others see this. It may be private or still being played.".into()),
                429 | 500..=599 => {
                    let wait = asked.unwrap_or(self.gap * 2u32.pow(attempt));
                    if attempt == TRIES || wait > MAX_WAIT {
                        break;
                    }
                    tokio::time::sleep(wait).await;
                }
                _ => return Err(format!("OGS answered {status}. Try again later.")),
            }
        }
        Err("OGS is busy. Try again in a few minutes.".into())
    }

    fn recent(&self) -> std::sync::MutexGuard<'_, HashMap<String, (Instant, Value)>> {
        self.recent.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn offline(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "OGS took too long to answer. Try again in a moment.".into()
    } else {
        "Could not reach OGS. Check your internet connection.".into()
    }
}

async fn body(response: reqwest::Response) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        bytes.extend_from_slice(&chunk.map_err(offline)?);
        if bytes.len() > MAX_BODY {
            return Err(UNCLEAR.into());
        }
    }
    Ok(bytes)
}

// ---------------------------------------------------------------------------------------------
// Links

fn link(id: u64) -> String {
    format!("{HOST}/game/{id}")
}

/// The link of the OGS game a record says it is.
pub(crate) fn ogs_source(info: &GameInfo) -> Option<String> {
    info.extra.get("SO").into_iter().chain([&info.place]).find_map(|text| game_link(text))
}

/// The link of the OGS game named somewhere in a text, in one fixed form.
fn game_link(text: &str) -> Option<String> {
    let (_, rest) = text.split_once("online-go.com/game/")?;
    let digits: String = rest.trim_start_matches("view/").chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().map(link)
}

/// The number of the game a person typed or pasted.
fn game_id(reference: &str) -> Result<u64> {
    let text = reference.trim().trim_start_matches('#');
    if let Ok(id) = text.parse() {
        return Ok(id);
    }
    let help = || "Paste a link such as online-go.com/game/12345, or the number of the game.".to_string();
    let full = if text.contains("://") { text.to_string() } else { format!("https://{text}") };
    let url = Url::parse(&full).map_err(|_| help())?;
    if !matches!(url.host_str(), Some("online-go.com" | "www.online-go.com")) {
        return Err(help());
    }
    let parts: Vec<&str> = url.path_segments().into_iter().flatten().filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        ["game", id, ..] | ["game", "view", id, ..] | ["api", "v1", "games", id, ..] if id.parse::<u64>().is_ok() => id.parse().map_err(|_| help()),
        ["review" | "demo", ..] => Err("This is a review board, not a game. Paste the link of the game itself.".into()),
        _ => Err(help()),
    }
}

// ---------------------------------------------------------------------------------------------
// From their JSON to a record

fn listed(g: &Value) -> Option<OgsGame> {
    let size = g["width"].as_u64().filter(|w| (2..=19).contains(w) && g["height"].as_u64() == Some(*w))?;
    if !g["ended"].is_string() || g["rengo"] == true || g["private"] == true || g["annulled"] == true {
        return None;
    }
    // The ranks of that day when they are given, not today's.
    let player = |side: &str| {
        let then = &g["historical_ratings"][side];
        let now = &g["players"][side];
        let ranking = if then["ranking"].is_number() { &then["ranking"] } else { &now["ranking"] };
        (name(&now["username"]), rank(ranking, now["professional"] == true))
    };
    let ((black, black_rank), (white, white_rank)) = (player("black"), player("white"));
    let winner = match (g["black_lost"].as_bool(), g["white_lost"].as_bool()) {
        (Some(false), Some(true)) => Some(Color::Black),
        (Some(true), Some(false)) => Some(Color::White),
        _ => None,
    };
    Some(OgsGame {
        id: g["id"].as_u64()?,
        black,
        white,
        black_rank,
        white_rank,
        date: g["ended"].as_str()?.chars().take(10).collect(),
        size: size as u8,
        handicap: g["handicap"].as_u64().unwrap_or(0) as u32,
        result: result(winner, g["outcome"].as_str().unwrap_or("")),
        in_library: false,
    })
}

/// Checks a game's JSON and turns it into a record. Whatever is not plainly a finished, public
/// game between two players is refused.
fn record(id: u64, game: &Value) -> Result<Tree> {
    if game["phase"] != "finished" {
        return Err(STILL_PLAYING.into());
    }
    if game["game_id"].as_u64() != Some(id) {
        return Err(UNCLEAR.into());
    }
    if game["private"] == true {
        return Err(PRIVATE.into());
    }
    if game["rengo"] == true {
        return Err("This is a team game (rengo). Sidestone can only open games between two players.".into());
    }
    let (width, height) = (game["width"].as_u64().ok_or(UNCLEAR)?, game["height"].as_u64().ok_or(UNCLEAR)?);
    if width != height || !(2..=19).contains(&width) {
        return Err(SgfError::BoardSize(format!("{width}×{height}")).to_string());
    }
    let size = width as u8;
    let handicap = game["handicap"].as_u64().filter(|&h| h <= 361).unwrap_or(0) as usize;

    let mut moves = read_moves(&game["moves"], size)?;
    let mut start = vec![];
    for (side, color) in [("black", Color::Black), ("white", Color::White)] {
        let points = game["initial_state"][side].as_str().unwrap_or("");
        for pair in points.as_bytes().chunks(2) {
            let at = letters(pair, size).flatten().ok_or(UNCLEAR)?;
            start.push(Play { color, point: at.gtp(size) });
        }
    }
    let mut first = if game["initial_player"] == "white" { Color::White } else { Color::Black };
    // With free placement Black's first moves are the handicap stones; then White plays.
    if game["free_handicap_placement"] == true && handicap >= 2 && start.is_empty() {
        let placed: Vec<Play> = moves.iter().take(handicap).flatten().map(|p| Play { color: Color::Black, point: p.gtp(size) }).collect();
        if placed.len() < handicap {
            return Err("This game ended before the handicap stones were placed.".into());
        }
        moves.drain(..handicap);
        start = placed;
        first = Color::White;
    }

    let side = |side: &str| {
        let player = &game["players"][side];
        (name(&player["username"]), rank(&player["rank"], player["professional"] == true), game[format!("{side}_player_id")].as_u64())
    };
    let ((black, black_rank, black_id), (white, white_rank, white_id)) = (side("black"), side("white"));
    let winner = match game["winner"].as_u64() {
        None => None,
        won if won == black_id => Some(Color::Black),
        won if won == white_id => Some(Color::White),
        _ => None,
    };
    let mut info = GameInfo {
        black,
        white,
        black_rank,
        white_rank,
        date: game["start_time"].as_i64().filter(|&t| t > 0).map(iso_date).unwrap_or_default(),
        event: "Online Go Server".into(),
        result: result(winner, game["outcome"].as_str().unwrap_or("")),
        komi: number(&game["komi"]).unwrap_or(0.0),
        size,
        handicap: handicap as u32,
        ..GameInfo::default()
    };
    info.extra.insert("SO".into(), link(id));
    if game["komi"].is_null() {
        info.assumed.push("komi".into());
    }
    match game["rules"].as_str().unwrap_or("") {
        "japanese" => info.rules = Rules::Japanese,
        "korean" => info.rules = Rules::Korean,
        "chinese" => info.rules = Rules::Chinese,
        "aga" => info.rules = Rules::Aga,
        "nz" => info.rules = Rules::NewZealand,
        // Ing counts the board as the Chinese rules do; its other differences hardly ever matter.
        "ing" => {
            info.rules = Rules::Chinese;
            info.assumed.push("rules".into());
        }
        _ => info.assumed.push("rules".into()),
    }

    let mut tree = Tree::new(&info).map_err(|e| e.to_string())?;
    tree.set_start(&start).map_err(|e| e.to_string())?;
    let (mut at, mut color) = (tree.root(), first);
    for point in moves {
        let point = point.map_or("pass".into(), |p| p.gtp(size));
        at = tree.add_move(at, &Play { color, point }).map_err(|e| e.to_string())?;
        color = color.other();
    }
    Ok(tree)
}

/// Their moves are [x, y, time, ...] from the top left, and a pass is [-1, -1]. Text such as
/// "pddp.." is an older form of the same.
fn read_moves(moves: &Value, size: u8) -> Result<Vec<Option<Point>>> {
    let one = |m: &Value| -> Option<Option<Point>> {
        // A colour here means a stone put on the board by hand, out of turn.
        if m.get(3).is_some_and(|color| !color.is_null()) {
            return None;
        }
        match (m.get(0)?.as_i64()?, m.get(1)?.as_i64()?) {
            (-1, _) => Some(None),
            (x, y) => {
                let on = |v: i64| u8::try_from(v).ok().filter(|&v| v < size);
                Some(Some(Point::new(on(x)?, on(y)?)))
            }
        }
    };
    let read = match moves {
        Value::Array(list) => list.iter().map(one).collect(),
        Value::String(text) => text.as_bytes().chunks(2).map(|pair| letters(pair, size)).collect(),
        _ => None,
    };
    read.ok_or_else(|| "This game holds moves Sidestone cannot read, so it was not added.".into())
}

fn letters(pair: &[u8], size: u8) -> Option<Option<Point>> {
    match pair {
        b".." => Some(None),
        [x, y] => {
            let (x, y) = (x.checked_sub(b'a')?, y.checked_sub(b'a')?);
            (x < size && y < size).then(|| Some(Point::new(x, y)))
        }
        _ => None,
    }
}

/// 30 is 1 dan and 29 is 1 kyu; a professional's 37 is 1 dan professional.
fn rank(value: &Value, professional: bool) -> String {
    let Some(r) = number(value).filter(|r| r.is_finite() && *r > -100.0 && *r < 100.0) else { return String::new() };
    let r = r.floor() as i64;
    match r {
        37.. if professional => format!("{}p", r - 36),
        30.. => format!("{}d", (r - 29).min(9)),
        _ => format!("{}k", (30 - r).min(30)),
    }
}

/// The winner comes from the players' ids and the outcome is an open set of words, so only what
/// is sure is written.
fn result(winner: Option<Color>, outcome: &str) -> String {
    let word = outcome.to_lowercase();
    if word.starts_with("cancel") || word.starts_with("abandon") {
        return "Void".into();
    }
    let points: Option<f64> = word.split(' ').next().and_then(|w| w.parse().ok());
    let Some(winner) = winner else {
        return if points == Some(0.0) || word == "tie" || word == "jigo" { "0".into() } else { String::new() };
    };
    let how = match word.as_str() {
        "resignation" => "R".into(),
        // OGS counts a lost connection as time running out.
        "timeout" | "stone removal timeout" | "disconnection" => "T".into(),
        "disqualification" => "F".into(),
        _ => points.map(|p| p.to_string()).unwrap_or_default(),
    };
    format!("{}+{how}", if winner == Color::Black { "B" } else { "W" })
}

/// Komi is a number in one place and text in another.
fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str()?.trim().parse().ok())
}

/// A user name fit to show.
fn name(value: &Value) -> String {
    value.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(60).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, serve};
    use serde_json::json;
    use sidestone_core::sgf::Tree;

    const GAP: Duration = Duration::from_millis(20);

    /// Shaped like the real answer; the people are made up.
    fn finished() -> Value {
        json!({
            "game_id": 5, "phase": "finished", "private": false, "rengo": false, "width": 9, "height": 9,
            "handicap": 0, "komi": 5.5, "rules": "japanese", "black_player_id": 11, "white_player_id": 12, "initial_player": "black", "free_handicap_placement": false,
            "initial_state": {"black": "", "white": ""}, "start_time": 1_744_502_497, "outcome": "3.5 points", "winner": 12,
            "players": {"black": {"username": "tea_pot", "rank": 20.29}, "white": {"username": "lamp]shade", "rank": 30.4}},
            "moves": [[2, 2, 5656, null], [6, 2, 1262, null, {"blur": 1}], [-1, -1, 10], [-1, -1, 10]]
        })
    }

    fn with(changes: Value) -> Value {
        let mut game = finished();
        game.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
        game
    }

    #[test]
    fn a_finished_game_becomes_a_record() {
        let tree = Tree::parse(record(5, &finished()).unwrap().to_sgf().as_bytes()).unwrap();
        let info = tree.info();
        assert_eq!((info.black.as_str(), info.black_rank.as_str()), ("tea_pot", "10k"));
        assert_eq!((info.white.as_str(), info.white_rank.as_str()), ("lamp]shade", "1d"));
        assert_eq!((info.result.as_str(), info.date.as_str(), info.komi), ("W+3.5", "2025-04-13", 5.5));
        assert!(info.assumed.is_empty());
        let points: Vec<_> = tree.main_line().into_iter().filter_map(|n| tree.play(n)).map(|p| p.point).collect();
        assert_eq!(points, ["C7", "G7", "pass", "pass"]);
    }

    #[test]
    fn handicap_stones_are_placed_before_white_begins() {
        let fixed = with(json!({"handicap": 2, "initial_player": "white", "initial_state": {"black": "gccg", "white": ""}}));
        let free = with(json!({"handicap": 3, "free_handicap_placement": true, "moves": [[2, 2], [6, 2], [4, 4], [4, 2], [3, 3]]}));
        for (game, stones, next) in [(fixed, 2, "C7"), (free, 3, "E7")] {
            let tree = record(5, &game).unwrap();
            let start = tree.line(0).unwrap();
            assert_eq!((start.setup.len(), start.to_play), (stones, Color::White));
            assert!(start.setup.iter().all(|s| s.color == Color::Black));
            assert_eq!(tree.play(1).unwrap(), Play { color: Color::White, point: next.into() });
        }
        // Real games have had 36 stones on a small board.
        let many: Vec<_> = (0..37).map(|i| json!([i % 9, i / 9])).collect();
        let tree = record(5, &with(json!({"handicap": 36, "free_handicap_placement": true, "moves": many}))).unwrap();
        assert_eq!((tree.info().handicap, tree.setup(0).stones.len(), tree.main_line().len()), (36, 36, 2));
    }

    #[test]
    fn anything_but_a_finished_public_game_of_two_is_refused() {
        for phase in [json!("play"), json!("stone removal"), json!(null), json!(true), json!("Finished ")] {
            assert_eq!(record(5, &with(json!({"phase": phase}))).unwrap_err(), STILL_PLAYING);
        }
        assert_eq!(record(5, &json!({"gamedata": finished()})).unwrap_err(), STILL_PLAYING);
        assert_eq!(record(6, &finished()).unwrap_err(), UNCLEAR);
        assert_eq!(record(5, &with(json!({"private": true}))).unwrap_err(), PRIVATE);
        assert!(record(5, &with(json!({"rengo": true}))).unwrap_err().contains("team"));
        assert!(record(5, &with(json!({"height": 13}))).unwrap_err().contains("9×13"));
        for moves in [json!([[9, 0]]), json!([[0, 0, 1, 2]]), json!("zz"), json!(null), json!([["a", "b"]])] {
            assert!(record(5, &with(json!({"moves": moves}))).is_err(), "{moves}");
        }
    }

    #[test]
    fn results_and_ranks_are_only_as_sure_as_the_server() {
        let (b, w) = (Some(Color::Black), Some(Color::White));
        for (winner, outcome, text) in [
            (b, "Resignation", "B+R"),
            (w, "Timeout", "W+T"),
            (b, "1 point", "B+1"),
            (w, "Server Decision", "W+"),
            (b, "Cancellation", "Void"),
            (None, "0 points", "0"),
            (None, "Something new", ""),
        ] {
            assert_eq!(result(winner, outcome), text);
        }
        let ranks = [(29.05, "1k"), (30.0, "1d"), (0.4, "30k"), (-36.0, "30k"), (38.9, "9d")];
        ranks.iter().for_each(|(r, text)| assert_eq!(rank(&json!(r), false), *text));
        assert_eq!((rank(&json!(38.9), true), rank(&json!(null), false)), ("2p".into(), String::new()));
    }

    #[test]
    fn links_and_numbers_are_understood() {
        for good in ["77", " #77 ", "https://online-go.com/game/77", "online-go.com/game/view/77?x=1", "https://www.online-go.com/game/77#move-3"] {
            assert_eq!(game_id(good), Ok(77), "{good}");
        }
        assert!(game_id("https://online-go.com/review/77").unwrap_err().contains("review"));
        for bad in ["", "tea_pot", "https://online-go.com.evil.example/game/77", "https://evil.example/online-go.com/game/77", "https://online-go.com/player/77"] {
            assert!(game_id(bad).is_err(), "{bad}");
        }
        assert_eq!(game_link("OGS: https://online-go.com/game/77").as_deref(), Some("https://online-go.com/game/77"));
    }

    #[tokio::test]
    async fn an_unfinished_game_is_never_kept_and_a_finished_one_is_asked_for_once() {
        let (host, seen) = serve(|r| {
            let game = if r.contains("/termination-api/game/5 ") { finished() } else { with(json!({"game_id": 6, "phase": "play"})) };
            (200, "", game.to_string().into_bytes())
        })
        .await;
        let dir = Folder::new("ogs");
        let library = Library::open(&dir).unwrap();
        let ogs = Ogs::at(&host, GAP).unwrap();
        for reference in ["6", "https://online-go.com/game/6", "6"] {
            assert_eq!(ogs.import(&library, reference).await.unwrap_err(), STILL_PLAYING);
        }
        assert_eq!(library.list(&Default::default()).unwrap().total, 0);
        assert_eq!(seen.lock().unwrap().len(), 3, "it may finish at any moment, so ask each time");
        let id = ogs.import(&library, "online-go.com/game/5").await.unwrap();
        assert_eq!(ogs.import(&library, "5").await.unwrap(), id);
        assert_eq!(seen.lock().unwrap().len(), 4);
        assert_eq!(library.get(&id).unwrap().collection.as_deref(), Some("Online Go Server"));
    }

    #[tokio::test]
    async fn the_server_is_treated_gently() {
        let (host, seen) = serve(|r| match r.split(' ').nth(1).unwrap() {
            p if p.contains("=busy") => (429, "Retry-After: 0\r\n", vec![]),
            p if p.contains("=later") => (429, "Retry-After: 3600\r\n", vec![]),
            p if p.contains("=no") => (403, "", b"<html>".to_vec()),
            p if p.contains("=web") => (200, "", b"<html>".to_vec()),
            _ => (200, "", json!({"results": [{"id": 1, "username": "tea_pot", "ranking": 29.05, "professional": false}]}).to_string().into_bytes()),
        })
        .await;
        let ogs = Ogs::at(&host, GAP).unwrap();
        let asked = || std::mem::take(&mut *seen.lock().unwrap()).len();
        assert!(ogs.players("busy").await.unwrap_err().contains("busy"));
        assert_eq!(asked(), TRIES as usize);
        assert!(ogs.players("later").await.unwrap_err().contains("busy"));
        assert!(ogs.players("no").await.is_err());
        assert_eq!(ogs.players("web").await.unwrap_err(), UNCLEAR);
        assert_eq!(asked(), 3, "none of these is asked again");
        // Three at once still go one after the other, and the same question is asked once.
        let start = Instant::now();
        let (a, b, c) = tokio::join!(ogs.players("tea"), ogs.players("tea"), ogs.players("pot"));
        assert_eq!(a.unwrap(), [OgsPlayer { id: 1, name: "tea_pot".into(), rank: "1k".into(), professional: false }]);
        assert!(b.is_ok() && c.is_ok());
        assert_eq!(asked(), 2);
        assert!(start.elapsed() >= GAP * 2);
    }

    #[tokio::test]
    async fn the_list_shows_only_games_that_can_be_opened() {
        let game = |id: u64, change: Value| {
            let side = |name: &str| json!({"username": name, "ranking": 25.0, "professional": false});
            let mut game = json!({
                "id": id, "width": 9, "height": 9, "handicap": 0, "ended": "2026-12-01T10:00:00Z", "outcome": "Resignation",
                "black_lost": true, "white_lost": false, "annulled": false, "rengo": false,
                "players": {"black": side("tea_pot"), "white": side("lamp")},
                "historical_ratings": {"black": {"ranking": 20.7}, "white": {}}
            });
            game.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            game
        };
        let results = [game(5, json!({})), game(6, json!({"ended": null})), game(7, json!({"rengo": true})), game(8, json!({"width": 25, "height": 25}))];
        let page = json!({"next": "https://online-go.com/x", "results": results}).to_string();
        let (host, seen) = serve(move |r| (200, "", if r.contains("/players/") { page.clone() } else { finished().to_string() }.into_bytes())).await;
        let dir = Folder::new("ogs-list");
        let library = Library::open(&dir).unwrap();
        let ogs = Ogs::at(&host, GAP).unwrap();
        ogs.import(&library, "5").await.unwrap();
        let page = ogs.games(&library, 11, 1).await.unwrap();
        assert!(page.more && seen.lock().unwrap()[1].contains("ended__isnull=false&annulled=false"));
        let [only] = page.games.as_slice() else { panic!("{page:?}") };
        assert_eq!((only.id, only.result.as_str(), only.in_library), (5, "W+R", true));
        assert_eq!((only.black_rank.as_str(), only.white_rank.as_str()), ("10k", "5k"));
    }
}
