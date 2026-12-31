//! News of a newer version: one small file beside the newest release says which it is, what it brings
//! and which package suits which computer. The file comes from the network and is not signed, so only
//! numbers, plain text and names of files are taken from it. The addresses are put together here.
//! What gets installed is checked against the key in tauri.conf.json, with the version it was signed for.
use crate::session::blocking;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sidestone_core::sgf::NodeId;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::utils::config::BundleType;

const RELEASES: &str = "https://github.com/uncrayon/sidestone/releases";
const DAY: u64 = 24 * 60 * 60;
const MAX_FILE: usize = 256 * 1024;
const MAX_NOTES: usize = 8000;
/// The id of this download in `download://progress`.
pub const DOWNLOAD: &str = "update";

/// `UpdateStatus` in src/lib/types.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    /// When a server last answered, in seconds since 1970.
    pub looked_at: Option<u64>,
    /// Only a version that is newer than this one.
    pub found: Option<Found>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub version: String,
    /// The text of the release, to be shown as plain text only.
    pub notes: String,
    /// Where a person can read about it and get every package.
    pub page: String,
    /// The package for this computer, when this app came from one.
    pub file: Option<Package>,
    /// Sidestone can put it in place by itself.
    pub by_itself: bool,
    /// It is on the disk and only waits for a restart.
    pub ready: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Package { pub name: String, pub url: String, pub bytes: u64 }

/// The file `latest.json`, written by scripts/latest-json.mjs. `platforms` is what Tauri's updater reads.
#[derive(Debug, Deserialize)]
struct Latest {
    version: Version,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    platforms: HashMap<String, Signed>,
    #[serde(default)]
    files: HashMap<String, File>,
}
#[derive(Debug, Deserialize)]
struct Signed { url: String }
#[derive(Debug, Deserialize)]
struct File { name: String, bytes: u64 }

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Kept {
    looked_at: Option<u64>,
    /// The first start. Nothing was asked then.
    since: Option<u64>,
    latest: Option<Value>,
}

/// The game to open again after an update, and the move it was at, as the file numbers it. Without one it opens at its usual place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resume { pub id: String, pub node: Option<NodeId> }

pub struct Updates {
    path: PathBuf,
    resume: PathBuf,
    folder: PathBuf,
    releases: String,
    kept: Mutex<Kept>,
    looking: tokio::sync::Mutex<()>,
    /// This build has a key and lies where it can be replaced.
    can_install: AtomicBool,
    /// The version whose package is on the disk.
    ready: Mutex<Option<Version>>,
}

impl Updates {
    pub fn open(config_dir: &Path, data_dir: &Path) -> Updates {
        // For a trial with a server of one's own. The finished app only ever asks GitHub.
        let own = std::env::var("SIDESTONE_RELEASES").ok().filter(|_| cfg!(debug_assertions));
        Self::at(config_dir, data_dir, own.unwrap_or_else(|| RELEASES.into()))
    }

    fn at(config_dir: &Path, data_dir: &Path, releases: String) -> Updates {
        let (path, folder) = (config_dir.join("updates.json"), data_dir.join("update"));
        // A download waits here until the person wants it. What was put in place, or came to nothing, goes.
        let waiting = std::fs::read_dir(&folder).into_iter().flatten().flatten().find_map(|f| f.file_name().to_str()?.parse::<Version>().ok()).filter(|v| *v > this_version());
        if waiting.is_none() { let _ = std::fs::remove_dir_all(&folder); }
        let kept = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Updates {
            path, folder, releases, resume: config_dir.join("resume.json"), kept: Mutex::new(kept), looking: Default::default(),
            can_install: AtomicBool::new(false), ready: Mutex::new(waiting),
        }
    }

    pub fn allow_install(&self, yes: bool) { self.can_install.store(yes, Ordering::SeqCst) }

    pub fn status(&self) -> UpdateStatus {
        let kept = self.kept.lock().unwrap().clone();
        let found = kept.latest.and_then(|latest| self.found(latest, here().as_deref()));
        UpdateStatus { looked_at: kept.looked_at, found }
    }

    fn found(&self, latest: Value, here: Option<&str>) -> Option<Found> {
        let latest: Latest = serde_json::from_value(latest).ok()?;
        if latest.version <= this_version() { return None }
        let from = format!("{}/download/v{}/", self.releases, latest.version);
        let file = here.and_then(|h| latest.files.get(h)).filter(|f| plain_name(&f.name));
        let signed = here.and_then(|h| latest.platforms.get(h)).is_some_and(|s| here.and_then(|h| updater_file(h, &latest.version)).is_some_and(|name| s.url == from.clone() + &name));
        let by_itself = signed && self.can_install.load(Ordering::SeqCst);
        Some(Found {
            page: format!("{}/tag/v{}", self.releases, latest.version),
            file: file.map(|f| Package { name: f.name.clone(), url: format!("{from}{}", f.name), bytes: f.bytes }),
            by_itself,
            ready: by_itself && self.ready.lock().unwrap().as_ref() == Some(&latest.version),
            notes: latest.notes.chars().take(MAX_NOTES).collect(),
            version: latest.version.to_string(),
        })
    }

    /// What was found, as it came, for the part that installs it.
    pub fn latest(&self) -> Option<Value> { self.kept.lock().unwrap().latest.clone() }

    /// Whether a day has gone by. The first day after the installation counts too: a new app is not old
    /// yet, and nothing goes out before the person could see the switch.
    pub fn due(&self) -> bool {
        let now = now();
        let mut kept = self.kept.lock().unwrap();
        let Some(at) = kept.looked_at.or(kept.since) else {
            kept.since = Some(now);
            let first = kept.clone();
            drop(kept);
            self.write(&first);
            return false;
        };
        // A clock that was set back must not stop this for years.
        at > now || now - at >= DAY
    }

    /// Asks which version is the newest.
    pub async fn look(&self) -> Result<UpdateStatus, String> {
        let _turn = self.looking.lock().await;
        let answer = ask(&format!("{}/latest/download/latest.json", self.releases)).await;
        let kept = {
            let mut kept = self.kept.lock().unwrap();
            match &answer {
                Ok(latest) => (kept.looked_at, kept.latest) = (Some(now()), Some(latest.clone())),
                // A server that answers, but not with this, is not asked again before tomorrow.
                Err(e) if e.answered => kept.looked_at = Some(now()),
                Err(_) => {}
            }
            kept.clone()
        };
        self.write(&kept);
        answer.map(|_| self.status()).map_err(|e| e.text.into())
    }

    /// When this can't be written, it is only asked for again.
    fn write(&self, kept: &Kept) {
        let _ = write(&self.path, kept);
    }

    /// Keeps a package that was checked until the person wants it in place.
    pub async fn keep(&self, version: &str, bytes: Vec<u8>) -> Result<(), String> {
        let version: Version = version.parse().map_err(|_| "This update has no proper version.")?;
        let (folder, path) = (self.folder.clone(), self.package(&version));
        let part = folder.join("part");
        blocking(move || {
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&part, bytes)).and_then(|()| std::fs::rename(part, path)).map_err(|e| format!("Couldn't save the download: {e}"))
        }).await?;
        *self.ready.lock().unwrap() = Some(version);
        Ok(())
    }

    /// The package on the disk. Whoever installs it checks it once more.
    pub async fn kept_package(&self, version: &str) -> Result<Vec<u8>, String> {
        let ready = self.ready.lock().unwrap().clone().filter(|v| v.to_string() == version);
        let path = self.package(&ready.ok_or("This version is not downloaded yet.")?);
        let read = blocking(move || std::fs::read(path).map_err(|e| format!("Couldn't read the download: {e}"))).await;
        if read.is_err() { self.forget_package() }
        read
    }

    pub fn forget_package(&self) {
        *self.ready.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(&self.folder);
    }

    fn package(&self, version: &Version) -> PathBuf { self.folder.join(version.to_string()) }

    // --- The game that was open ----------------------------------------------------------------

    pub fn remember(&self, game: Option<Resume>) {
        match game {
            Some(game) => { let _ = write(&self.resume, &game); }
            None => { let _ = std::fs::remove_file(&self.resume); }
        }
    }

    /// Only once: a game that can't be opened must not stand in the way at every start.
    pub fn take_resume(&self) -> Option<Resume> {
        let bytes = std::fs::read(&self.resume).ok()?;
        let _ = std::fs::remove_file(&self.resume);
        serde_json::from_slice(&bytes).ok()
    }
}

struct Failed { answered: bool, text: &'static str }

async fn ask(url: &str) -> Result<Value, Failed> {
    let offline = |_| Failed { answered: false, text: "GitHub could not be reached. Check the internet connection and try again." };
    let odd = || Failed { answered: true, text: "GitHub did not say which version is the newest. Try again later." };
    let client = http(reqwest::Client::builder()).timeout(Duration::from_secs(60)).build().map_err(offline)?;
    let mut response = client.get(url).send().await.map_err(offline)?;
    if !response.status().is_success() { return Err(odd()) }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(offline)? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_FILE { return Err(odd()) }
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| odd())?;
    // It must also be understood, or it would hide what was found before.
    Latest::deserialize(&value).map_err(|_| odd())?;
    Ok(value)
}

/// Nothing about the person or the computer goes along, only the app's name and version.
pub fn http(client: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    client
        .user_agent(concat!("Sidestone/", env!("CARGO_PKG_VERSION")))
        .https_only(!cfg!(debug_assertions))
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
}

pub fn this_version() -> Version { env!("CARGO_PKG_VERSION").parse().expect("Cargo only takes proper versions") }

/// "darwin-aarch64-app" or "linux-x86_64-deb": which package this app came from. None in a build that never was in one.
fn here() -> Option<String> {
    let kind = match tauri::utils::platform::bundle_type()? {
        BundleType::Deb => "deb",
        BundleType::Rpm => "rpm",
        BundleType::AppImage => "appimage",
        BundleType::Msi => "msi",
        BundleType::Nsis => "nsis",
        BundleType::App | BundleType::Dmg => "app",
        _ => return None,
    };
    let os = if cfg!(target_os = "macos") { "darwin" } else { std::env::consts::OS };
    Some(format!("{os}-{}-{kind}", std::env::consts::ARCH))
}

/// What the updater takes for this computer, as scripts/latest-json.mjs names it. None for what the person installs.
fn updater_file(here: &str, version: &Version) -> Option<String> {
    let end = match here {
        "darwin-aarch64-app" => "aarch64.app.tar.gz",
        "darwin-x86_64-app" => "x64.app.tar.gz",
        "windows-x86_64-nsis" => "x64-setup.exe",
        "windows-x86_64-msi" => "x64_en-US.msi",
        "linux-x86_64-appimage" => "amd64.AppImage",
        "linux-aarch64-appimage" => "aarch64.AppImage",
        _ => return None,
    };
    Some(format!("Sidestone_{version}_{end}"))
}

/// Whether this program lies where Tauri's updater can put another in its place: a Mac app, an
/// AppImage that runs as one, or a Windows installation. A .deb and a .rpm belong to the system's own
/// package manager, and a build from source to nobody.
pub fn replaceable(appimage: Option<&Path>) -> bool {
    match tauri::utils::platform::bundle_type() {
        Some(BundleType::AppImage) => appimage.is_some_and(Path::is_file),
        Some(BundleType::Msi | BundleType::Nsis) => true,
        Some(BundleType::App | BundleType::Dmg) => std::env::current_exe().is_ok_and(|exe| in_an_app(&exe)),
        _ => false,
    }
}

/// Not one that macOS runs from a hidden copy, nor from the disk image.
fn in_an_app(exe: &Path) -> bool {
    let path = exe.to_string_lossy();
    path.contains(".app/Contents/MacOS/") && !path.contains("/AppTranslocation/") && !path.starts_with("/Volumes/")
}

/// A name of ours, without anything that could lead elsewhere.
fn plain_name(name: &str) -> bool {
    name.starts_with("Sidestone") && name.len() < 100 && !name.contains("..") && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

fn write(path: &Path, what: &impl Serialize) -> std::io::Result<()> {
    if let Some(folder) = path.parent() { std::fs::create_dir_all(folder)? }
    let part = path.with_extension("part");
    std::fs::write(&part, serde_json::to_vec(what)?)?;
    std::fs::rename(part, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const HERE: Option<&str> = Some("linux-x86_64-appimage");

    fn updates(name: &str, releases: &str) -> (Updates, PathBuf) {
        let dir = std::env::temp_dir().join(format!("sidestone-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let u = Updates::at(&dir, &dir.join("data"), releases.into());
        u.allow_install(true);
        (u, dir)
    }

    fn latest(version: &str) -> Value {
        let name = format!("Sidestone_{version}_amd64.AppImage");
        json!({
            "version": version, "notes": "## New\n\n- **Dots.** They show.", "pub_date": "2027-01-05T10:00:00Z",
            "platforms": { "linux-x86_64-appimage": { "url": format!("{RELEASES}/download/v{version}/{name}"), "signature": "abc" } },
            "files": { "linux-x86_64-appimage": { "name": name, "bytes": 85948920 }, "linux-x86_64-deb": { "name": format!("Sidestone_{version}_amd64.deb"), "bytes": 8037286 } },
        })
    }

    #[test]
    fn the_app_and_the_interface_have_one_version() {
        let package: Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
        assert_eq!(package["version"], this_version().to_string(), "Tauri takes the version of package.json");
    }

    /// The scripts and workflows of the project name the same files, and the updater has an address: it refuses to work without.
    #[test]
    fn the_updater_is_set_up() {
        let conf: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let updater = &conf["plugins"]["updater"];
        assert_eq!(updater["endpoints"], json!([format!("{RELEASES}/latest/download/latest.json")]));
        assert_eq!(updater["requireSignedVersion"], true);
        let script = include_str!("../../scripts/latest-json.mjs");
        let version = Version::new(1, 2, 3);
        for here in ["darwin-aarch64-app", "darwin-x86_64-app", "windows-x86_64-nsis", "windows-x86_64-msi", "linux-x86_64-appimage", "linux-aarch64-appimage"] {
            let name = updater_file(here, &version).unwrap().replace("1.2.3", "${version}");
            let row = script.lines().find(|l| l.contains(here)).unwrap();
            assert!(row.trim_end().ends_with(&format!("`{name}`],")), "{here}: {name}");
        }
        assert_eq!(updater_file("linux-x86_64-deb", &version), None);
    }

    #[test]
    fn only_a_newer_version_is_news_and_addresses_are_our_own() {
        let (u, dir) = updates("found", RELEASES);
        assert_eq!(u.found(latest(&this_version().to_string()), HERE), None);
        assert_eq!(u.found(latest("0.0.9"), HERE), None);
        // By number, not by letter: 0.10 comes after 0.9.
        let new = u.found(latest("99.10.0"), HERE).unwrap();
        assert_eq!(new.page, format!("{RELEASES}/tag/v99.10.0"));
        assert_eq!(new.file.unwrap(), Package { name: "Sidestone_99.10.0_amd64.AppImage".into(), url: format!("{RELEASES}/download/v99.10.0/Sidestone_99.10.0_amd64.AppImage"), bytes: 85948920 });
        assert!(new.by_itself && !new.ready);
        // A .deb is fetched by hand, and a build of one's own gets the page alone.
        let deb = u.found(latest("99.10.0"), Some("linux-x86_64-deb")).unwrap();
        assert!(!deb.by_itself && deb.file.unwrap().name.ends_with(".deb"));
        let own = u.found(latest("99.10.0"), None).unwrap();
        assert!(!own.by_itself && own.file.is_none());
        u.allow_install(false);
        assert!(!u.found(latest("99.10.0"), HERE).unwrap().by_itself);
        u.allow_install(true);

        for url in ["https://example.com/Sidestone.AppImage", &format!("{RELEASES}/download/v0.1.0/Sidestone_0.1.0.AppImage"), &format!("{RELEASES}/download/v99.0.0/Sidestone/../../x"), &format!("{RELEASES}/download/v99.0.0/Sidestone_99.0.0_aarch64.AppImage")] {
            let mut bad = latest("99.0.0");
            bad["platforms"]["linux-x86_64-appimage"]["url"] = json!(url);
            assert!(!u.found(bad, HERE).unwrap().by_itself, "{url}");
        }
        for name in ["../x", "Sidestone/../../x", "Sidestone?x=1", "Sidestone x", "evil.sh", ""] {
            let mut bad = latest("99.0.0");
            bad["files"]["linux-x86_64-appimage"]["name"] = json!(name);
            assert_eq!(u.found(bad, HERE).unwrap().file, None, "{name}");
        }
        for version in ["", "new", "1.0", "../1.0.0"] {
            assert_eq!(u.found(latest(version), HERE), None, "{version}");
        }
        let mut long = latest("99.0.0");
        long["notes"] = json!("ä".repeat(50_000));
        assert_eq!(u.found(long, HERE).unwrap().notes.chars().count(), MAX_NOTES);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_first_look_comes_a_day_after_the_first_start() {
        let (u, dir) = updates("due", RELEASES);
        assert!(!u.due() && !u.due());
        let at = |t: u64| {
            u.kept.lock().unwrap().looked_at = Some(t);
            u.due()
        };
        assert!(!at(now() - DAY + 100) && at(now() - DAY) && at(now() + 1000));
        // It is on the disk, so the next start does not begin again. But nobody was asked yet.
        let next = Updates::at(&dir, &dir.join("data"), RELEASES.into());
        assert!(next.kept.lock().unwrap().since.is_some() && next.status().looked_at.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    async fn server(answer: String) -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = vec![0; 4096];
            let n = s.read(&mut buf).await.unwrap();
            let _ = s.write_all(answer.as_bytes()).await;
            let _ = s.shutdown().await;
            String::from_utf8_lossy(&buf[..n]).to_lowercase()
        });
        (url, seen)
    }
    fn ok(body: &str) -> String { format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}", body.len()) }

    #[tokio::test]
    async fn asks_for_one_file_says_nothing_about_the_person_and_keeps_the_answer() {
        let (url, seen) = server(ok(&latest("99.0.0").to_string())).await;
        let (u, dir) = updates("look", &url);
        assert_eq!(u.look().await.unwrap().found.unwrap().version, "99.0.0");
        let seen = seen.await.unwrap();
        assert!(seen.starts_with("get /latest/download/latest.json http"), "{seen}");
        let names: Vec<_> = seen.lines().skip(1).filter_map(|l| l.split_once(':')).map(|(n, _)| n).collect();
        assert!(names.iter().all(|n| ["accept", "user-agent", "host"].contains(n)), "{names:?}");
        assert!(seen.contains(concat!("user-agent: sidestone/", env!("CARGO_PKG_VERSION"), "\r\n")));

        let later = Updates::at(&dir, &dir.join("data"), url.clone());
        assert_eq!(later.status().found.unwrap().version, "99.0.0", "known without asking again");
        // Nobody answers there now: what was found stays, and the next try need not wait a day.
        later.kept.lock().unwrap().looked_at = Some(5);
        assert!(later.look().await.unwrap_err().contains("internet"));
        assert_eq!((later.status().looked_at, later.status().found.unwrap().version.as_str()), (Some(5), "99.0.0"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn an_odd_answer_changes_nothing_and_is_not_asked_for_again_today() {
        for (i, answer) in ["HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n".into(), ok("<html>"), ok("{}"), ok(&format!("\"{}\"", "x".repeat(MAX_FILE)))].into_iter().enumerate() {
            let (url, _seen) = server(answer).await;
            let (u, dir) = updates(&format!("odd{i}"), &url);
            *u.kept.lock().unwrap() = Kept { looked_at: Some(5), since: Some(1), latest: Some(latest("99.0.0")) };
            assert!(u.look().await.unwrap_err().contains("newest"), "{i}");
            assert!(!u.due() && u.status().found.is_some(), "{i}");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[tokio::test]
    async fn a_package_and_the_open_game_are_kept_until_they_are_used() {
        let (u, dir) = updates("keep", RELEASES);
        u.kept.lock().unwrap().latest = Some(latest("99.0.0"));
        assert!(u.kept_package("99.0.0").await.is_err());
        u.keep("99.0.0", vec![1, 2]).await.unwrap();
        assert!(u.found(latest("99.0.0"), HERE).unwrap().ready && !u.found(latest("99.0.1"), HERE).unwrap().ready);
        assert_eq!(u.kept_package("99.0.0").await.unwrap(), [1, 2]);
        assert!(u.kept_package("99.0.1").await.is_err());
        let game = Resume { id: "g1".into(), node: Some(7) };
        u.remember(Some(game.clone()));
        let next = Updates::at(&dir, &dir.join("data"), RELEASES.into());
        assert_eq!(next.kept_package("99.0.0").await.unwrap(), [1, 2], "it waits for the next start too");
        std::fs::write(dir.join("data/update/0.0.1"), []).unwrap();
        std::fs::remove_file(dir.join("data/update/99.0.0")).unwrap();
        Updates::at(&dir, &dir.join("data"), RELEASES.into());
        assert!(!dir.join("data/update").exists(), "nothing old is left lying about");
        assert_eq!((next.take_resume(), next.take_resume()), (Some(game), None));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_mac_app_is_replaced_only_where_it_was_installed() {
        assert!(in_an_app(Path::new("/Applications/Sidestone.app/Contents/MacOS/sidestone")));
        for path in ["/Users/me/sidestone/target/debug/sidestone", "/Volumes/Sidestone/Sidestone.app/Contents/MacOS/sidestone", "/private/var/folders/x/T/AppTranslocation/1/d/Sidestone.app/Contents/MacOS/sidestone"] {
            assert!(!in_an_app(Path::new(path)), "{path}");
        }
    }
}
