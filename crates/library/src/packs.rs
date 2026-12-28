//! Collections of professional games from Andries Brouwer's database at CWI Amsterdam.
//!
//! They are downloaded when the person asks, straight from his page, and never bundled.
use crate::store::{CollectionFile, Library, Placed, Row, Shelf, id_of};
use crate::{CANCELLED, Result, USER_AGENT};
use flate2::read::GzDecoder;
use futures_util::StreamExt;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use serde::Serialize;
use sidestone_core::sgf::Tree;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const BASE: &str = "https://homepages.cwi.nl/~aeb/go/games/";
const SOURCE: &str = "Andries Brouwer's Go database, CWI Amsterdam (homepages.cwi.nl/~aeb/go/games)";
const TERMS: &str = "The collector claims no rights to these games. That is his statement, not a licence.";

/// Limits for an archive, far above what the real ones need.
const MAX_ARCHIVE: u64 = 200 * 1024 * 1024;
const MAX_UNPACKED: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 400_000;
const MAX_GAME: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pack {
    pub id: String,
    pub name: String,
    pub text: String,
    /// Size of the download, roughly: the collections still grow.
    pub bytes: u64,
    /// Games in the library when installed, otherwise about how many there are.
    pub games: Option<u32>,
    pub installed: bool,
    pub source: String,
    pub terms: String,
}

struct Entry {
    id: &'static str,
    name: &'static str,
    text: &'static str,
    bytes: u64,
    games: u32,
}

const fn entry(id: &'static str, name: &'static str, text: &'static str, bytes: u64, games: u32) -> Entry {
    Entry { id, name, text, bytes, games }
}

/// Sizes, counts and years as they were in December 2026.
static CATALOGUE: [Entry; 21] = [
    entry("shusaku", "Honinbo Shusaku", "Japan's most admired player of the 19th century, 1839 to 1862", 231_723, 470),
    entry("go_seigen", "Go Seigen", "The strongest player of the 20th century to many, 1926 to 1989", 433_768, 891),
    entry("alphago", "AlphaGo", "Against Lee Sedol, Ke Jie and itself, 2015 to 2017", 392_186, 221),
    entry("dosaku", "Honinbo Dosaku", "The 17th century, when modern opening play began", 65_377, 156),
    entry("9x9", "9×9 professional games", "Short games, good for tactics", 80_715, 517),
    entry("jowa", "Honinbo Jowa", "A famous fighter, 1802 to 1847", 125_323, 297),
    entry("shusai", "Honinbo Shusai", "The last hereditary Honinbo, 1887 to 1938", 341_421, 794),
    entry("takagawa", "Takagawa Kaku", "Calm play that won nine Honinbo titles in a row", 540_368, 1186),
    entry("nakamura_sumire", "Nakamura Sumire", "The youngest professional in Japan when she began, 2018 to 2026", 459_172, 1011),
    entry("honinbo", "Honinbo title", "The oldest title in Japan, 1939 to 2026", 3_022_008, 6404),
    entry("meijin", "Meijin title", "Preliminaries, league and title matches, 1974 to 2026", 1_972_603, 4222),
    entry("kisei", "Kisei title", "Preliminaries, league and title matches, 1976 to 2026", 2_287_241, 4910),
    entry("oza", "Oza title", "1953 to 2026", 2_058_006, 4494),
    entry("tengen", "Tengen title", "1974 to 2026", 1_704_019, 3582),
    entry("gosei", "Gosei title", "1975 to 2026", 1_420_036, 3073),
    entry("judan", "Judan title", "1961 to 2026", 2_404_638, 5263),
    entry("ryusei", "Ryusei tournament", "Fast games, 1990 to 2024", 1_590_495, 3274),
    entry("nhk", "NHK Cup", "Fast games shown on television, up to 2025", 1_159_364, 2315),
    entry("ing", "Ing Cup", "The international cup held every four years, 1988 to 2024", 246_211, 441),
    entry("fhoninbo", "Women's Honinbo title", "1981 to 2024", 573_437, 1201),
    entry(crate::store::WHOLE_KEY, "Whole database", "Everything above and much more, 17th century to today", 48_423_003, 95_000),
];

fn find(id: &str) -> Result<&'static Entry> {
    CATALOGUE.iter().find(|e| e.id == id).ok_or_else(|| "There is no such collection.".into())
}

pub fn list(library: &Library) -> Result<Vec<Pack>> {
    let pack = |e: &Entry| {
        let here = library.collection_size(e.id)?;
        Ok(Pack {
            id: e.id.into(),
            name: e.name.into(),
            text: e.text.into(),
            bytes: e.bytes,
            games: here.or(Some(e.games)),
            installed: here.is_some(),
            source: SOURCE.into(),
            terms: TERMS.into(),
        })
    };
    CATALOGUE.iter().map(pack).collect()
}

/// Removes a collection and its games, except those the person changed.
pub fn remove(library: &Library, id: &str) -> Result<()> {
    library.uninstall(find(id)?.id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Installed { games: u32, skipped: u32 },
    /// The server has nothing newer than what is here.
    UpToDate,
}

/// Downloads a collection and puts its games on the downloaded shelf, or brings one up to date.
/// `progress` gets the bytes so far and the total. The error is [`CANCELLED`] once `cancel` is set.
pub async fn download(library: Arc<Library>, id: &str, cancel: Arc<AtomicBool>, progress: impl Fn(u64, Option<u64>)) -> Result<Outcome> {
    download_from(BASE, library, find(id)?, cancel, progress).await
}

async fn download_from(base: &str, library: Arc<Library>, entry: &'static Entry, cancel: Arc<AtomicBool>, progress: impl Fn(u64, Option<u64>)) -> Result<Outcome> {
    let part = library.collection_path(entry.id, "tgz.part");
    let result = fetch(base, &library, entry, &part, &cancel, progress).await;
    let outcome = match result {
        Ok(None) => Ok(Outcome::UpToDate),
        Ok(Some(etag)) => {
            let part = part.clone();
            tokio::task::spawn_blocking(move || unpack(&library, entry, &part, etag, &cancel)).await.map_err(|e| e.to_string())?
        }
        Err(e) => Err(e),
    };
    let _ = fs::remove_file(&part);
    outcome
}

/// Saves the archive in `part`. Returns its version, or None when we have the newest.
async fn fetch(base: &str, library: &Library, entry: &Entry, part: &Path, cancel: &AtomicBool, progress: impl Fn(u64, Option<u64>)) -> Result<Option<Option<String>>> {
    let failed = |e: reqwest::Error| format!("The games could not be downloaded. Check the internet connection and try again. ({})", e.without_url());
    let saving = |e: std::io::Error| format!("Could not save the download: {e}");
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        // Not even after a redirect. The tests ask a server on this computer.
        .https_only(base.starts_with("https:"))
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(failed)?;
    let mut request = client.get(format!("{base}{}.tgz", entry.id));
    if library.collection_size(entry.id)?.is_some() && let Some(etag) = library.collection_file(entry.id)?.and_then(|c| c.etag) {
        request = request.header(IF_NONE_MATCH, etag);
    }
    let response = request.send().await.map_err(failed)?;
    match response.status().as_u16() {
        200 => {}
        304 => return Ok(None),
        status => return Err(format!("The games could not be downloaded: the server answered {status}. Try again later.")),
    }
    let etag = response.headers().get(ETAG).and_then(|v| v.to_str().ok()).map(str::to_string);
    let total = response.content_length();
    let too_large = "The download is much larger than expected and was stopped.";
    if total.is_some_and(|t| t > MAX_ARCHIVE) {
        return Err(too_large.into());
    }
    let mut file = File::create(part).map_err(saving)?;
    let mut stream = response.bytes_stream();
    let (mut done, mut shown) = (0u64, 0);
    progress(0, total);
    loop {
        // Look at `cancel` even while the server is silent.
        let next = tokio::time::timeout(Duration::from_millis(250), stream.next()).await;
        if cancel.load(Ordering::SeqCst) {
            return Err(CANCELLED.into());
        }
        let Ok(next) = next else { continue };
        let Some(chunk) = next else { break };
        let chunk = chunk.map_err(failed)?;
        file.write_all(&chunk).map_err(saving)?;
        done += chunk.len() as u64;
        if done > MAX_ARCHIVE {
            return Err(too_large.into());
        }
        if done - shown >= 1 << 16 {
            shown = done;
            progress(done, total);
        }
    }
    file.flush().map_err(saving)?;
    if total.is_some_and(|t| done < t) {
        return Err("The download stopped before the end. Try again.".into());
    }
    progress(done, total);
    Ok(Some(etag))
}

/// Reads the archive and writes one SGF file with all its games. Nothing is ever written under a
/// name from the archive.
fn unpack(library: &Library, entry: &Entry, archive: &Path, etag: Option<String>, cancel: &AtomicBool) -> Result<Outcome> {
    let new = library.collection_path(entry.id, "sgf.part");
    let result = (|| {
        let removed = library.collection_file(entry.id)?.map(|c| c.removed).unwrap_or_default();
        let (games, skipped) = collect_games(archive, &new, &removed, cancel)?;
        if games.is_empty() {
            return Err("There were no games in the download. Try again later.".into());
        }
        let about = CollectionFile { name: entry.name.into(), etag, removed };
        library.install(entry.id, &new, &about, &games)?;
        Ok(Outcome::Installed { games: games.len() as u32, skipped })
    })();
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

fn collect_games(archive: &Path, new: &Path, removed: &HashSet<String>, cancel: &AtomicBool) -> Result<(Vec<Placed>, u32)> {
    let damaged = |e: std::io::Error| format!("The download is damaged. Try again. ({e})");
    let saving = |e: std::io::Error| format!("Could not save the games: {e}");
    let packed = BufReader::new(File::open(archive).map_err(damaged)?);
    let mut archive = tar::Archive::new(GzDecoder::new(packed).take(MAX_UNPACKED));
    let mut out = BufWriter::new(File::create(new).map_err(saving)?);
    let (mut games, mut seen) = (vec![], HashSet::new());
    let (mut at, mut skipped) = (0i64, 0);
    for (count, entry) in archive.entries().map_err(damaged)?.enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Err(CANCELLED.into());
        }
        if count == MAX_ENTRIES {
            return Err("The download has far more files than expected and was not used.".into());
        }
        let entry = entry.map_err(damaged)?;
        if !is_game_file(&entry) {
            continue;
        }
        let mut bytes = vec![];
        entry.take(MAX_GAME + 1).read_to_end(&mut bytes).map_err(damaged)?;
        let Some(tree) = (bytes.len() as u64 <= MAX_GAME).then(|| Tree::parse(&bytes).ok()).flatten() else {
            skipped += 1;
            continue;
        };
        let row = Row::of(&tree);
        let id = id_of(Shelf::Downloaded, &row.hash);
        if removed.contains(&id) || !seen.insert(id) {
            continue;
        }
        let text = tree.to_sgf();
        out.write_all(text.as_bytes()).map_err(saving)?;
        games.push(Placed { row, start: at, length: text.len() as i64 });
        at += text.len() as i64;
    }
    out.into_inner().map_err(|e| saving(e.into_error()))?.sync_all().map_err(saving)?;
    Ok((games, skipped))
}

/// Ordinary .sgf files at ordinary places. The database holds a few symbolic links, and one of
/// them points out of its folder.
fn is_game_file<R: Read>(entry: &tar::Entry<R>) -> bool {
    let Ok(path) = entry.path() else { return false };
    entry.header().entry_type().is_file()
        && path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("sgf"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::LibraryQuery;
    use crate::testing::{Folder, SHUSAKU, SHUSAKU_2, serve};
    use std::sync::Mutex;

    /// An archive with these files, names written as given: the usual tools refuse the bad ones.
    fn archive(files: &[(&str, tar::EntryType, &[u8])]) -> Vec<u8> {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(vec![], flate2::Compression::fast()));
        for (name, kind, body) in files {
            let mut header = tar::Header::new_ustar();
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_entry_type(*kind);
            header.set_size(body.len() as u64);
            if kind.is_symlink() {
                header.set_link_name("../../outside.sgf").unwrap();
            }
            header.set_cksum();
            tar.append(&header, *body).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    fn total(library: &Library) -> u32 {
        library.list(&LibraryQuery::default()).unwrap().total
    }

    #[tokio::test]
    async fn a_collection_is_downloaded_kept_up_to_date_and_removed() {
        use tar::EntryType::{Directory, Regular, Symlink};
        let huge = [b"(;C[".as_slice(), &vec![b'x'; MAX_GAME as usize], b"])"].concat();
        let body = archive(&[
            ("Shusaku/", Directory, b""),
            ("Shusaku/126.sgf", Regular, SHUSAKU.as_bytes()),
            ("Shusaku/126b.sgf", Regular, SHUSAKU.as_bytes()),
            ("Shusaku/link.sgf", Symlink, b""),
            ("../up.sgf", Regular, SHUSAKU_2.as_bytes()),
            ("/tmp/root.sgf", Regular, SHUSAKU_2.as_bytes()),
            ("Shusaku/index.html", Regular, b"<html>"),
            ("Shusaku/broken.sgf", Regular, b"<html>"),
            ("Shusaku/huge.sgf", Regular, &huge),
        ]);
        let size = body.len() as u64;
        let (host, seen) = serve(move |request| {
            assert!(request.starts_with("GET /shusaku.tgz "));
            if request.contains("if-none-match: \"v1\"") { (304, "", vec![]) } else { (200, "ETag: \"v1\"\r\n", body.clone()) }
        })
        .await;
        let base = format!("{host}/");
        let dir = Folder::new("packs");
        let library = Arc::new(Library::open(&dir).unwrap());
        let entry = find("shusaku").unwrap();
        let steps = Mutex::new(vec![]);
        let get = || download_from(&base, library.clone(), entry, Arc::default(), |done, total| steps.lock().unwrap().push((done, total)));

        assert_eq!(get().await.unwrap(), Outcome::Installed { games: 1, skipped: 2 });
        assert_eq!(steps.lock().unwrap().last(), Some(&(size, Some(size))));
        let agent = format!("user-agent: Sidestone/{}\r\n", env!("CARGO_PKG_VERSION"));
        assert!(seen.lock().unwrap()[0].contains(&agent));
        let game = library.list(&LibraryQuery { limit: 5, ..Default::default() }).unwrap().games.remove(0);
        assert_eq!((game.collection.as_deref(), game.moves), (Some("Honinbo Shusaku"), 325));
        assert_eq!(library.load(&game.id).unwrap().info().event, game.info.event);
        let pack = |id: &str| list(&library).unwrap().into_iter().find(|p| p.id == id).unwrap();
        assert_eq!((pack("shusaku").installed, pack("shusaku").games, pack("dosaku").installed), (true, Some(1), false));

        assert_eq!(get().await.unwrap(), Outcome::UpToDate);
        remove(&library, "shusaku").unwrap();
        assert_eq!((total(&library), pack("shusaku").installed), (0, false));
        // Nothing half-done is left in the folder.
        assert_eq!(fs::read_dir(dir.join("collections")).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn a_stopped_or_damaged_download_changes_nothing() {
        let good = archive(&[("a.sgf", tar::EntryType::Regular, SHUSAKU.as_bytes())]);
        let cut = good[..good.len() / 2].to_vec();
        let (host, _) = serve(move |r| if r.contains("/dosaku") { (200, "", good.clone()) } else if r.contains("/jowa") { (503, "", vec![]) } else { (200, "", cut.clone()) }).await;
        let base = format!("{host}/");
        let dir = Folder::new("stopped");
        let library = Arc::new(Library::open(&dir).unwrap());
        let get = |id: &str, stop: bool| download_from(&base, library.clone(), find(id).unwrap(), Arc::new(AtomicBool::new(stop)), |_, _| {});
        assert_eq!(get("dosaku", true).await.unwrap_err(), CANCELLED);
        assert!(get("shusaku", false).await.unwrap_err().contains("damaged"));
        assert!(get("jowa", false).await.unwrap_err().contains("503"));
        assert_eq!(total(&library), 0);
        assert_eq!(fs::read_dir(dir.join("collections")).unwrap().count(), 0);
    }
}
