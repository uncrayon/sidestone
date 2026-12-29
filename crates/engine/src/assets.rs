//! What Sidestone can install: official KataGo builds and networks, at fixed addresses with known
//! sizes and hashes. Also finds the KataGo that came inside the app, and one that is already on the
//! computer.
use crate::download::{self, Cancel, Remote};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// The largest official build unpacks to about 45 MB.
const MAX_ENGINE_BYTES: u64 = 400 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind { Engine, Network }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Role { Engine, Quick, Strong, Human }

/// One thing to install. `remote` is None where no official download exists.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: &'static str,
    pub kind: Kind,
    pub role: Role,
    pub name: &'static str,
    pub text: &'static str,
    /// Who made it and under which terms.
    pub terms: &'static str,
    pub remote: Option<Remote>,
    /// Why there is nothing to download.
    pub reason: Option<&'static str>,
}

/// What the interface lists. `recommended`, `included` and `terms` are extra to `EngineAsset` in types.ts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineAsset {
    pub id: String,
    pub kind: Kind,
    pub role: Role,
    pub name: String,
    pub text: String,
    pub bytes: u64,
    pub installed: bool,
    pub available: bool,
    /// It came inside the app: there is nothing to download and nothing to remove.
    pub included: bool,
    pub reason: Option<String>,
    pub recommended: bool,
    pub terms: String,
}

const KATAGO_TERMS: &str = "KataGo by David J Wu and contributors, MIT licence";
const NETWORK_TERMS: &str = "KataGo network by David J Wu, KataGo Neural Network License (MIT terms)";
/// Releases for these computers have KataGo inside. Only a development build gets here.
const MAC_REASON: &str = "This copy of Sidestone came without KataGo, which has no official download for macOS. Install it with Homebrew: run \"brew install katago\" in Terminal, then come back here.";
/// Our engine for Intel Macs needs AVX2. Every Intel Mac with macOS 13 has it, but Rosetta on Apple silicon has it only since macOS 15.
const NO_AVX2_REASON: &str = "This is the Sidestone for Intel Macs, and the KataGo inside it can't run on this Mac. With Apple silicon (M1 and later), download the Sidestone whose name has \"aarch64\" in it. Or install KataGo with Homebrew: run \"brew install katago\" in Terminal, then come back here.";

macro_rules! engine {
    ($id:literal, $name:literal, $text:literal, $file:literal, $size:literal, $sha:literal) => {
        Item {
            id: $id, kind: Kind::Engine, role: Role::Engine, name: $name, text: $text, terms: KATAGO_TERMS, reason: None,
            remote: Some(Remote {
                file: $file,
                url: concat!("https://github.com/lightvector/KataGo/releases/download/v1.19.0/", $file),
                size: $size,
                sha256: $sha,
            }),
        }
    };
}

fn engines(os: &str, arch: &str) -> Vec<Item> {
    match (os, arch) {
        ("linux", "x86_64") => vec![
            engine!("engine-opencl", "KataGo for graphics cards", "Fastest. Needs a graphics card with an OpenCL driver. The first start tunes the card and can take several minutes.",
                "katago-v1.19.0-opencl-linux-x64.zip", 43_872_420, "e11a71aaee09fe9ed7064b848bca567dd4ff4d5891046fb5e14f6e7f12cba158"),
            engine!("engine-cpu-avx2", "KataGo for recent processors", "Runs without a graphics card. Works on most computers made since 2014.",
                "katago-v1.19.0-eigenavx2-linux-x64.zip", 43_073_282, "26cd577b80600e07de45a691104fcdedd9e26b8709e2fb7af860ec90e5f18bac"),
            engine!("engine-cpu", "KataGo for older processors", "Runs on any 64-bit computer. The slowest choice.",
                "katago-v1.19.0-eigen-linux-x64.zip", 43_020_098, "1331e745240542a830fedcb41e84380c3cbb62a777baac7cae18c3f1e3ebf3e9"),
        ],
        ("windows", "x86_64") => vec![
            engine!("engine-opencl", "KataGo for graphics cards", "Fastest. Needs a graphics card with an OpenCL driver. The first start tunes the card and can take several minutes.",
                "katago-v1.19.0-opencl-windows-x64.zip", 6_175_265, "8feaa326687b3e77e0f41be187c722ba4e71c38d492f8bd40ebaf6679d6d13eb"),
            engine!("engine-cpu-avx2", "KataGo for recent processors", "Runs without a graphics card. Works on most computers made since 2014.",
                "katago-v1.19.0-eigenavx2-windows-x64.zip", 6_051_263, "7588bd946392f8d7f6dc84bbf4420bcd03c6176bb31a2ca38e69db63a23a89ed"),
            engine!("engine-cpu", "KataGo for older processors", "Runs on any 64-bit computer. The slowest choice.",
                "katago-v1.19.0-eigen-windows-x64.zip", 6_060_278, "8569413978595f8d5f4fa9be9a87fc279e9dd41a498d382dca6b38535a04d7d8"),
        ],
        _ => vec![Item {
            id: "engine-own", kind: Kind::Engine, role: Role::Engine, name: "KataGo", terms: KATAGO_TERMS, remote: None,
            text: "The Go engine that judges every move.",
            reason: Some(if os == "macos" { MAC_REASON } else {
                "This copy of Sidestone came without KataGo, which has no official download for this kind of computer. Install or build it yourself, then choose the program in the settings."
            }),
        }],
    }
}

fn networks() -> Vec<Item> {
    let item = |id, role, name, text, remote| Item { id, kind: Kind::Network, role, name, text, terms: NETWORK_TERMS, remote: Some(remote), reason: None };
    vec![
        item("network-quick", Role::Quick, "Quick network", "Draws the score graph and the territory at once. Small and rough: it never blames a move.", Remote {
            file: "kata1-b6c96-s175395328-d26788732.txt.gz",
            url: "https://media.katagotraining.org/uploaded/networks/models/kata1/kata1-b6c96-s175395328-d26788732.txt.gz",
            size: 4_967_720,
            sha256: "48d6754de3c4754f95bf6a5ca40957a49e5e915aaaeede133a17b9ccf8fa5fcb",
        }),
        item("network-strong", Role::Strong, "Strong network", "Judges your moves. Needed for mistakes, hints and reviews. Without a graphics card it takes a few seconds a move, and a whole game takes many minutes.", Remote {
            file: "kata1-b18c384nbt-s9996604416-d4316597426.bin.gz",
            url: "https://media.katagotraining.org/uploaded/networks/models/kata1/kata1-b18c384nbt-s9996604416-d4316597426.bin.gz",
            size: 97_898_094,
            sha256: "9d7a6afed8ff5b74894727e156f04f0cd36060a24824892008fbb6e0cba51f1d",
        }),
        item("network-human", Role::Human, "Human network", "Plays like a person of the rank you choose, from 20 kyu to 9 dan. Needed to play against a rank.", Remote {
            file: "b18c384nbt-humanv0.bin.gz",
            url: "https://github.com/lightvector/KataGo/releases/download/v1.15.0/b18c384nbt-humanv0.bin.gz",
            size: 99_066_230,
            sha256: "637746e44f0efe00ad1245a50aa9bbf0716efe364c43965ead97bd6835d84ab5",
        }),
    ]
}

/// Everything on offer for a kind of computer, named as `std::env::consts` names it.
pub fn catalogue(os: &str, arch: &str) -> Vec<Item> {
    let mut all = engines(os, arch);
    all.extend(networks());
    all
}

/// What this computer can run, as far as can be seen without starting anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Machine { pub gpu: bool, pub avx2: bool }

impl Machine {
    pub fn detect() -> Self {
        #[cfg(target_arch = "x86_64")]
        let avx2 = std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma");
        #[cfg(not(target_arch = "x86_64"))]
        let avx2 = false;
        Machine { gpu: gpu_driver(), avx2 }
    }

    fn best_engine(self) -> &'static str {
        if self.gpu { "engine-opencl" } else if self.avx2 { "engine-cpu-avx2" } else { "engine-cpu" }
    }
}

#[cfg(target_os = "windows")]
fn gpu_driver() -> bool {
    std::env::var_os("SystemRoot").is_some_and(|root| Path::new(&root).join("System32").join("OpenCL.dll").exists())
}

#[cfg(target_os = "linux")]
fn gpu_driver() -> bool {
    let loader = ["/usr/lib/x86_64-linux-gnu", "/lib/x86_64-linux-gnu", "/usr/lib64", "/usr/lib"].iter().any(|d| Path::new(d).join("libOpenCL.so.1").exists());
    // PoCL runs on the processor, and Mesa's rusticl shows no device unless the user turns it on.
    let driver = std::fs::read_dir("/etc/OpenCL/vendors").is_ok_and(|dir| {
        dir.flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).any(|n| n.ends_with(".icd") && !n.contains("pocl") && !n.contains("rusticl"))
    });
    loader && driver
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn gpu_driver() -> bool { false }

/// The program to start and what it needs around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub exe: PathBuf,
    /// Libraries that came with it.
    pub libs: Option<PathBuf>,
}

/// What came inside the app itself: KataGo and the quick network. A release has them where KataGo
/// has no official download; a development build has neither.
#[derive(Debug, Clone, Default)]
pub struct Included { program: Option<PathBuf>, networks: Option<PathBuf> }

/// Not "katago": on Linux it lies in /usr/bin, where that name belongs to KataGo's own package.
const INCLUDED_EXE: &str = if cfg!(windows) { "sidestone-katago.exe" } else { "sidestone-katago" };

impl Included {
    /// `programs` is the folder with Sidestone's own program, `resources` the one with its files.
    pub fn find(programs: &Path, resources: &Path) -> Self {
        let program = programs.join(INCLUDED_EXE);
        Included { program: program.is_file().then_some(program), networks: Some(resources.join("engine")) }
    }
}

/// Installed things live under one folder of the app's data.
#[derive(Debug, Clone)]
pub struct Assets { dir: PathBuf, items: Vec<Item>, machine: Machine, included: Included }

impl Assets {
    pub fn new(app_data: &Path, included: Included) -> Self {
        Self::for_computer(std::env::consts::OS, std::env::consts::ARCH, Machine::detect(), app_data, included)
    }

    fn for_computer(os: &str, arch: &str, machine: Machine, app_data: &Path, mut included: Included) -> Self {
        let mut items = catalogue(os, arch);
        // Left out rather than tried: it would hide a KataGo on this computer that does work.
        if (os, arch) == ("macos", "x86_64") && !machine.avx2 && included.program.take().is_some() {
            for i in items.iter_mut().filter(|i| i.id == "engine-own") { i.reason = Some(NO_AVX2_REASON); }
        }
        if included.program.is_some() {
            items.retain(|i| i.id != "engine-own");
            items.insert(0, Item {
                id: "engine-included", kind: Kind::Engine, role: Role::Engine, name: "KataGo", terms: KATAGO_TERMS, remote: None, reason: None,
                text: "The Go engine that judges every move. It came with Sidestone.",
            });
        }
        Assets { dir: app_data.join("engine"), items, machine, included }
    }

    /// Deletes a downloaded network that now also comes inside the app: an update leaves it behind,
    /// and nothing would use it or show it again.
    pub fn tidy(&self) {
        for item in self.items.iter().filter(|i| i.kind == Kind::Network && self.included(i).is_some()) {
            // A file that can't be deleted does no harm, and the next start tries again.
            if let Some(remote) = &item.remote { let _ = download::remove(remote, &self.networks()); }
        }
    }

    fn item(&self, id: &str) -> Result<&Item> {
        self.items.iter().find(|i| i.id == id).ok_or_else(|| Error::Other(format!("There is nothing called \"{id}\" to install.")))
    }

    fn networks(&self) -> PathBuf { self.dir.join("networks") }
    fn programs(&self) -> PathBuf { self.dir.join("programs") }

    pub fn list(&self) -> Vec<EngineAsset> {
        let own = self.items.iter().any(|i| i.id == "engine-own") && on_this_computer().is_some();
        self.items
            .iter()
            .map(|i| EngineAsset {
                id: i.id.into(), kind: i.kind, role: i.role, name: i.name.into(), text: i.text.into(), terms: i.terms.into(),
                bytes: i.remote.as_ref().map(|r| r.size).or_else(|| std::fs::metadata(self.included(i)?).ok().map(|m| m.len())).unwrap_or(0),
                installed: if i.id == "engine-own" { own } else { self.installed(i) },
                available: i.remote.is_some() && self.included(i).is_none(),
                included: self.included(i).is_some(),
                reason: i.reason.map(String::from).filter(|_| !own),
                recommended: i.kind == Kind::Network || i.id == self.machine.best_engine() || i.remote.is_none(),
            })
            .collect()
    }

    /// The file of an item that came inside the app.
    fn included(&self, item: &Item) -> Option<PathBuf> {
        match (&item.remote, item.kind) {
            (Some(r), Kind::Network) => Some(self.included.networks.as_ref()?.join(r.file)).filter(|f| std::fs::metadata(f).is_ok_and(|m| m.len() == r.size)),
            (None, Kind::Engine) if item.id == "engine-included" => self.included.program.clone(),
            _ => None,
        }
    }

    fn installed(&self, item: &Item) -> bool {
        if self.included(item).is_some() { return true; }
        match (&item.remote, item.kind) {
            (Some(r), Kind::Network) => std::fs::metadata(self.networks().join(r.file)).is_ok_and(|m| m.len() == r.size),
            (Some(_), Kind::Engine) => program_in(&self.programs().join(item.id)).is_some(),
            (None, _) => false,
        }
    }

    /// The network for a role: the one inside the app, else the downloaded one.
    pub fn network(&self, role: Role) -> Option<PathBuf> {
        let item = self.items.iter().find(|i| i.role == role && i.kind == Kind::Network)?;
        self.included(item).or_else(|| self.installed(item).then(|| self.networks().join(item.remote.as_ref().unwrap().file)))
    }

    /// The program to use: the user's own choice, else the one installed last, else the one inside
    /// the app, else one already on the computer.
    pub fn program(&self, chosen: Option<&Path>) -> Result<Program> {
        if let Some(path) = chosen {
            return if path.is_file() { Ok(Program { exe: path.into(), libs: None }) }
            else { Err(Error::Missing(format!("There is no program at {}. Choose KataGo again in the settings.", path.display()))) };
        }
        let newest = self.items.iter().filter(|i| i.kind == Kind::Engine)
            .filter_map(|i| {
                let dir = self.programs().join(i.id);
                Some((std::fs::metadata(&dir).ok()?.modified().ok()?, program_in(&dir)?))
            })
            .max_by_key(|(when, _)| *when);
        if let Some((_, program)) = newest { return Ok(program); }
        if let Some(exe) = &self.included.program { return Ok(Program { exe: exe.clone(), libs: None }); }
        if let Some(exe) = on_this_computer() { return Ok(Program { exe, libs: None }); }
        let reason = self.items.iter().find_map(|i| i.reason).unwrap_or("The Go engine isn't installed yet. Install it in the settings.");
        Err(Error::Missing(reason.into()))
    }

    /// Downloads, checks and unpacks one item. `progress` gets the bytes so far.
    pub async fn install(&self, id: &str, cancel: &Cancel, progress: impl Fn(u64) + Send + Sync) -> Result<()> {
        let item = self.item(id)?;
        if self.installed(item) { return Ok(()); }
        let Some(remote) = &item.remote else { return Err(Error::Missing(item.reason.unwrap_or("There is no download for this.").into())) };
        match item.kind {
            Kind::Network => download::fetch(remote, &self.networks(), cancel, progress).await.map(drop),
            Kind::Engine => {
                let zip = download::fetch(remote, &self.dir.join("downloads"), cancel, progress).await?;
                let fresh = self.programs().join(format!("{id}.new"));
                let _ = std::fs::remove_dir_all(&fresh);
                let unpacked = unpack_program(&zip, &fresh).await;
                if let Err(e) = unpacked {
                    let _ = std::fs::remove_dir_all(&fresh);
                    return Err(e);
                }
                put_in_place(&fresh, &self.programs().join(id)).map_err(|e| Error::Other(format!("Couldn't save the engine: {e}")))?;
                let _ = std::fs::remove_file(zip);
                Ok(())
            }
        }
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        let item = self.item(id)?;
        if self.included(item).is_some() { return Err(Error::Other("This is a part of Sidestone, so it can't be removed by itself.".into())); }
        let Some(remote) = &item.remote else { return Err(Error::Other("Sidestone didn't install this, so it can't remove it.".into())) };
        let gone = match item.kind {
            Kind::Network => download::remove(remote, &self.networks()),
            Kind::Engine => download::remove(remote, &self.dir.join("downloads")).and_then(|()| match std::fs::remove_dir_all(self.programs().join(id)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }),
        };
        gone.map_err(|e| Error::Other(format!("{} couldn't be removed: {e}", item.name)))
    }
}

/// Moves a folder to where another may still be: what is left of an engine that no longer works.
fn put_in_place(fresh: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(to) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => std::fs::rename(fresh, to),
    }
}

const EXE: &str = if cfg!(windows) { "katago.exe" } else { "katago" };

fn program_in(dir: &Path) -> Option<Program> {
    // Official Linux builds are AppImages. We keep them unpacked: that needs no FUSE, and the
    // process we start is KataGo itself, so stopping it stops everything.
    let inside = dir.join("squashfs-root/usr");
    if inside.join("bin/katago").is_file() { return Some(Program { exe: inside.join("bin/katago"), libs: Some(inside.join("lib")) }); }
    let plain = dir.join(EXE);
    plain.is_file().then_some(Program { exe: plain, libs: None })
}

async fn unpack_program(zip: &Path, dir: &Path) -> Result<()> {
    let (from, to) = (zip.to_path_buf(), dir.to_path_buf());
    tokio::task::spawn_blocking(move || download::unzip(&from, &to, &[EXE], MAX_ENGINE_BYTES)).await.map_err(|e| Error::Other(e.to_string()))??;
    if cfg!(target_os = "linux") {
        let image = dir.join(EXE);
        if is_appimage(&image) {
            let out = tokio::process::Command::new(&image).arg("--appimage-extract").current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true).output().await;
            match out {
                Ok(o) if o.status.success() => { let _ = std::fs::remove_file(&image); }
                Ok(o) => return Err(Error::Other(format!("The engine couldn't be unpacked: {}", last_line(&String::from_utf8_lossy(&o.stderr))))),
                Err(e) => return Err(Error::Other(format!("The engine couldn't be unpacked: {e}"))),
            }
        }
    }
    let program = program_in(dir).ok_or_else(|| Error::Other("The download didn't hold the engine. Try again later.".into()))?;
    probe(&program).await.map(drop)
}

fn is_appimage(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 11];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head[8..] == b"AI\x02"
}

/// Homebrew's folders are looked at by name: an app started from the Finder doesn't get the shell's PATH.
fn on_this_computer() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(if cfg!(windows) { vec![] } else { ["/opt/homebrew/bin", "/usr/local/bin", "/home/linuxbrew/.linuxbrew/bin"].map(PathBuf::from).to_vec() })
        .filter(|d| d.is_absolute())
        .map(|d| d.join(EXE))
        .find(|p| p.is_file())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About { pub version: String, pub backend: String }

impl About {
    /// The processor does the work, so batches gain nothing and visits are slow.
    pub fn on_cpu(&self) -> bool { self.backend.starts_with("Eigen") }

    fn parse(text: &str) -> Option<Self> {
        let version = text.lines().find_map(|l| l.trim().strip_prefix("KataGo v"))?.trim().to_string();
        let backend = text.lines().find_map(|l| l.trim().strip_prefix("Using ")?.strip_suffix(" backend")).unwrap_or("unknown").to_string();
        Some(About { version, backend })
    }
}

/// Starts the program once to see that it runs at all, and what it is.
pub async fn probe(program: &Program) -> Result<About> {
    let mut cmd = crate::process::command(program);
    cmd.arg("version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let out = tokio::time::timeout(Duration::from_secs(30), cmd.output()).await
        .map_err(|_| Error::Failed("The engine didn't answer. Install another version in the settings.".into()))?
        .map_err(|e| Error::Failed(format!("The engine doesn't start on this computer: {e}")))?;
    let text = String::from_utf8_lossy(&out.stdout);
    About::parse(&text).ok_or_else(|| {
        let mut why = String::from_utf8_lossy(&out.stderr).into_owned();
        // A shell writes this line, but we start the program without one.
        #[cfg(unix)]
        if std::os::unix::process::ExitStatusExt::signal(&out.status) == Some(4) { why.push_str("\nIllegal instruction"); }
        Error::Failed(format!("This KataGo doesn't start on this computer. {}", crate::process::explain(&why)))
    })
}

fn last_line(s: &str) -> &str { s.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no reason given").trim() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mac_gets_the_brew_command_and_no_invented_download() {
        for arch in ["aarch64", "x86_64"] {
            let engines: Vec<_> = catalogue("macos", arch).into_iter().filter(|i| i.kind == Kind::Engine).collect();
            assert!(engines.iter().all(|i| i.remote.is_none() && i.reason.unwrap().contains("brew install katago")));
        }
        assert!(catalogue("linux", "aarch64")[0].remote.is_none());
    }

    const QUICK: &str = "kata1-b6c96-s175395328-d26788732.txt.gz";

    /// Folders as a Mac app has them, with an engine and a quick network of the right size.
    struct Mac(PathBuf);
    impl Drop for Mac { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    impl Mac {
        fn new(name: &str) -> Self {
            let mac = Mac(std::env::temp_dir().join(format!("sidestone inside {name} {}", std::process::id())));
            std::fs::create_dir_all(mac.0.join("MacOS")).unwrap();
            std::fs::create_dir_all(mac.0.join("Resources/engine")).unwrap();
            std::fs::write(mac.0.join("MacOS").join(INCLUDED_EXE), "program").unwrap();
            std::fs::File::create(mac.network()).unwrap().set_len(4_967_720).unwrap();
            mac
        }
        fn network(&self) -> PathBuf { self.0.join("Resources/engine").join(QUICK) }
        fn assets(&self, os: &str, arch: &str) -> Assets {
            self.assets_on(os, arch, true)
        }
        fn assets_on(&self, os: &str, arch: &str, avx2: bool) -> Assets {
            Assets::for_computer(os, arch, Machine { gpu: false, avx2 }, &self.0.join("data"), Included::find(&self.0.join("MacOS"), &self.0.join("Resources")))
        }
    }

    #[tokio::test]
    async fn what_came_with_the_app_is_there_and_cannot_be_downloaded_or_removed() {
        let mac = Mac::new("list");
        for (os, arch) in [("macos", "aarch64"), ("macos", "x86_64"), ("linux", "aarch64")] {
            let assets = mac.assets(os, arch);
            let list = assets.list();
            assert_eq!(list.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["engine-included", "network-quick", "network-strong", "network-human"]);
            for (a, bytes) in list.iter().zip([7, 4_967_720]) {
                assert_eq!((a.included, a.installed, a.available, a.reason.as_deref(), a.bytes), (true, true, false, None, bytes), "{}", a.id);
                assets.install(&a.id, &Cancel::default(), |_| panic!("nothing to download")).await.unwrap();
                assert!(assets.remove(&a.id).is_err());
            }
            for a in &list[2..] { assert_eq!((a.included, a.installed, a.available), (false, false, true), "{}", a.id); }
            assert!(mac.network().is_file());
            assert_eq!(assets.network(Role::Quick), Some(mac.network()));
            assert_eq!(assets.network(Role::Strong), None);
        }
        // A network that is not whole is as good as none, and can be downloaded.
        std::fs::write(mac.network(), "cut off").unwrap();
        let quick = mac.assets("macos", "aarch64").list().remove(1);
        assert_eq!((quick.included, quick.installed, quick.available), (false, false, true));
    }

    #[test]
    fn a_choice_and_a_download_come_before_the_engine_in_the_app() {
        let mac = Mac::new("order");
        let inside = mac.0.join("MacOS").join(INCLUDED_EXE);
        // Before anything found on the computer: the PATH of this test may well have a katago.
        let assets = mac.assets("linux", "x86_64");
        assert_eq!(assets.program(None).unwrap().exe, inside);
        let own = mac.0.join("own");
        std::fs::write(&own, "").unwrap();
        assert_eq!(assets.program(Some(&own)).unwrap().exe, own);
        let downloaded = mac.0.join("data/engine/programs/engine-cpu");
        std::fs::create_dir_all(&downloaded).unwrap();
        std::fs::write(downloaded.join(EXE), "").unwrap();
        assert_eq!(assets.program(None).unwrap().exe, downloaded.join(EXE));
        assets.remove("engine-cpu").unwrap();
        assert_eq!(assets.program(None).unwrap().exe, inside);
        // Where there are downloads they stay on offer.
        assert!(assets.list().iter().any(|a| a.id == "engine-opencl" && a.available && !a.included));
    }

    /// The Intel app on Apple silicon with macOS 13 or 14, where Rosetta has no AVX2.
    #[test]
    fn an_intel_engine_that_cannot_run_does_not_stand_in_the_way() {
        let mac = Mac::new("rosetta");
        let inside = mac.0.join("MacOS").join(INCLUDED_EXE);
        let assets = mac.assets_on("macos", "x86_64", false);
        let list = assets.list();
        assert_eq!((list[0].id.as_str(), list[0].included), ("engine-own", false));
        assert!(list[1].included, "the network runs with any KataGo");
        // The computer of this test may have a KataGo of its own, and then that one is taken.
        match assets.program(None) {
            Ok(p) => assert_ne!(p.exe, inside),
            Err(e) => assert!(e.to_string().contains("aarch64"), "{e}"),
        }
        assert!(assets.items[0].reason.unwrap().contains("aarch64"));
        for (os, arch) in [("macos", "aarch64"), ("linux", "x86_64"), ("linux", "aarch64")] {
            assert_eq!(mac.assets_on(os, arch, false).program(None).unwrap().exe, inside, "{os} {arch}");
        }
    }

    #[test]
    fn a_network_from_before_the_update_is_cleared_away() {
        let mac = Mac::new("tidy");
        let assets = mac.assets("macos", "aarch64");
        let networks = mac.0.join("data/engine/networks");
        let strong = networks.join(assets.item("network-strong").unwrap().remote.as_ref().unwrap().file);
        std::fs::create_dir_all(&networks).unwrap();
        for file in [&networks.join(QUICK), &strong] { std::fs::write(file, "").unwrap(); }
        assets.tidy();
        assert!(!networks.join(QUICK).exists() && strong.exists() && mac.network().exists());
        // The only copy stays.
        std::fs::remove_file(mac.network()).unwrap();
        std::fs::write(networks.join(QUICK), "").unwrap();
        assets.tidy();
        assert!(networks.join(QUICK).exists());
    }

    #[test]
    fn a_development_build_includes_nothing_and_says_what_to_do() {
        let dir = std::env::temp_dir().join("sidestone with nothing inside");
        for included in [Included::default(), Included::find(&dir, &dir)] {
            let list = Assets::for_computer("macos", "aarch64", Machine::detect(), &dir, included).list();
            assert_eq!(list[0].id, "engine-own");
            assert!(list.iter().all(|a| !a.included));
        }
    }

    /// The build script, the packaging and this file have to name the same things.
    #[test]
    fn the_packaging_puts_things_where_they_are_looked_for() {
        let quick = networks().remove(0).remote.unwrap();
        assert_eq!(quick.file, QUICK);
        let script = include_str!("../../../scripts/build-katago.sh");
        assert!(script.contains(&format!("NETWORK=\"{} {}\"", quick.url, quick.sha256)));
        assert!(script.contains("$out/sidestone-katago-$target"));
        let config: serde_json::Value = serde_json::from_str(include_str!("../../../src-tauri/tauri.engine.conf.json")).unwrap();
        assert_eq!(config["bundle"]["externalBin"][0], "engine/sidestone-katago");
        assert_eq!(config["bundle"]["resources"][format!("engine/{QUICK}")], format!("engine/{QUICK}"));
    }

    #[test]
    fn picks_an_engine_the_machine_can_run() {
        for (gpu, avx2, id) in [(true, true, "engine-opencl"), (false, true, "engine-cpu-avx2"), (false, false, "engine-cpu")] {
            let id_ = Machine { gpu, avx2 }.best_engine();
            assert_eq!(id_, id);
            for os in ["linux", "windows"] { assert!(catalogue(os, "x86_64").iter().any(|i| i.id == id_)); }
        }
    }

    #[test]
    fn a_new_engine_takes_the_place_of_a_broken_one() {
        let dir = std::env::temp_dir().join(format!("sidestone place {}", std::process::id()));
        let (fresh, to) = (dir.join("a.new"), dir.join("a"));
        std::fs::create_dir_all(&fresh).unwrap();
        std::fs::write(fresh.join(EXE), "new").unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("left over"), "old").unwrap();
        put_in_place(&fresh, &to).unwrap();
        assert!(program_in(&to).is_some() && !to.join("left over").exists() && !fresh.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_the_version_text() {
        let a = About::parse("KataGo v1.19.0\nGit revision: c2469\nUsing Eigen(CPU) backend\nCompiled with AVX2 and FMA instructions\n").unwrap();
        assert_eq!((a.version.as_str(), a.on_cpu()), ("1.19.0", true));
        assert!(!About::parse("KataGo v1.19.0\nUsing OpenCL backend").unwrap().on_cpu());
        assert!(About::parse("something else").is_none());
    }
}
