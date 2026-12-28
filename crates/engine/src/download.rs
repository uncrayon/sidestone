//! Fetches pinned files: checked against their size and hash before they get their real name, and
//! carried on from where an interrupted download stopped.
use crate::{Error, Result};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::Notify;

const MAX_ENTRIES: usize = 500;

/// One file at a fixed address.
#[derive(Debug, Clone)]
pub struct Remote {
    pub file: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// Stops a download, also while it waits for the server. Keep a clone and call [`Cancel::cancel`].
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<(AtomicBool, Notify)>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.0.store(true, Ordering::SeqCst);
        self.0.1.notify_waiters();
    }
    pub fn is_cancelled(&self) -> bool { self.0.0.load(Ordering::SeqCst) }
    async fn cancelled(&self) {
        loop {
            let mut told = std::pin::pin!(self.0.1.notified());
            told.as_mut().enable();
            if self.is_cancelled() { return; }
            told.await;
        }
    }
}

/// Downloads into `dir` and returns the file's path. A cancelled or broken download leaves a
/// ".part" file, and the next call carries on from it.
pub async fn fetch(remote: &Remote, dir: &Path, cancel: &Cancel, progress: impl Fn(u64) + Send + Sync) -> Result<PathBuf> {
    fetch_with(&client(true)?, remote, dir, cancel, progress).await
}

fn client(https_only: bool) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("Sidestone/", env!("CARGO_PKG_VERSION")))
        .https_only(https_only)
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| Error::Other(e.to_string()))
}

async fn fetch_with(client: &reqwest::Client, remote: &Remote, dir: &Path, cancel: &Cancel, progress: impl Fn(u64) + Send + Sync) -> Result<PathBuf> {
    let saving = |e: std::io::Error| Error::Other(format!("Couldn't save the download: {e}"));
    std::fs::create_dir_all(dir).map_err(saving)?;
    let (path, part) = (dir.join(remote.file), part(dir, remote));
    if std::fs::metadata(&path).is_ok_and(|m| m.len() == remote.size) && hash(&path).await? == remote.sha256 {
        progress(remote.size);
        return Ok(path);
    }
    let mut have = std::fs::metadata(&part).map_or(0, |m| m.len());
    if have > remote.size {
        std::fs::remove_file(&part).map_err(saving)?;
        have = 0;
    }
    if have < remote.size {
        tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(Error::Cancelled),
            done = stream(client, remote, &part, have, &progress) => done?,
        }
    }
    if hash(&part).await? != remote.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(Error::Other("The download arrived damaged and was deleted. Try again.".into()));
    }
    std::fs::rename(&part, &path).map_err(saving)?;
    progress(remote.size);
    Ok(path)
}

async fn stream(client: &reqwest::Client, remote: &Remote, part: &Path, mut have: u64, progress: &(impl Fn(u64) + Send + Sync)) -> Result<()> {
    let failed = |e: reqwest::Error| Error::Other(format!("The download stopped. Check the internet connection and try again to carry on. ({})", e.without_url()));
    let saving = |e: std::io::Error| Error::Other(format!("Couldn't save the download: {e}"));
    let mut request = client.get(remote.url);
    if have > 0 { request = request.header(reqwest::header::RANGE, format!("bytes={have}-")); }
    let response = request.send().await.map_err(failed)?;
    let resumes = response.headers().get(reqwest::header::CONTENT_RANGE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with(&format!("bytes {have}-")));
    match response.status().as_u16() {
        206 if resumes => {}
        200 => have = 0,
        status => return Err(Error::Other(format!("The download isn't available right now (the server said {status}). Try again later."))),
    }
    let mut file = std::fs::OpenOptions::new().create(true).write(true).append(have > 0).truncate(have == 0).open(part).map_err(saving)?;
    let mut body = response.bytes_stream();
    let mut shown = have;
    progress(have);
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(failed)?;
        have += chunk.len() as u64;
        if have > remote.size { break; }
        file.write_all(&chunk).map_err(saving)?;
        if have - shown >= 1 << 18 {
            shown = have;
            progress(have);
        }
    }
    file.flush().map_err(saving)?;
    drop(file);
    match have {
        n if n == remote.size => Ok(()),
        n if n < remote.size => Err(Error::Other("The download stopped before the end. Try again to carry on from there.".into())),
        _ => {
            let _ = std::fs::remove_file(part);
            Err(Error::Other("The server sent a different file than expected. Nothing was installed.".into()))
        }
    }
}

pub fn remove(remote: &Remote, dir: &Path) -> std::io::Result<()> {
    for path in [dir.join(remote.file), part(dir, remote)] {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

fn part(dir: &Path, remote: &Remote) -> PathBuf { dir.join(format!("{}.part", remote.file)) }

async fn hash(path: &Path) -> Result<String> {
    let path = path.to_path_buf();
    let sum = move || -> std::io::Result<String> {
        let mut file = std::fs::File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            match file.read(&mut buf)? {
                0 => break,
                n => hasher.update(&buf[..n]),
            }
        }
        Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
    };
    tokio::task::spawn_blocking(sum).await.map_err(|e| Error::Other(e.to_string()))?.map_err(|e| Error::Other(format!("Couldn't check the download: {e}")))
}

/// Unpacks into a new folder. Anything that could land outside it, any link, and anything over
/// `max_bytes` in all is refused. `programs` get the executable bit; nothing else does.
pub fn unzip(zip: &Path, dir: &Path, programs: &[&str], max_bytes: u64) -> Result<()> {
    let bad = |why: &str| Error::Other(format!("The download can't be unpacked safely: {why}. Nothing was installed."));
    let saving = |e: std::io::Error| Error::Other(format!("Couldn't unpack the download: {e}"));
    let file = std::fs::File::open(zip).map_err(saving)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| bad(&e.to_string()))?;
    if archive.len() > MAX_ENTRIES { return Err(bad("too many files")); }
    std::fs::create_dir_all(dir).map_err(saving)?;
    let mut left = max_bytes;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| bad(&e.to_string()))?;
        let name = entry.name().to_string();
        let plain = Path::new(&name).components().all(|c| matches!(c, Component::Normal(_)));
        if !plain || name.is_empty() || name.contains(['\\', ':', '\0']) { return Err(bad("a file has an unsafe name")); }
        if entry.is_symlink() { return Err(bad("it holds a link")); }
        let to = dir.join(&name);
        if entry.is_dir() {
            std::fs::create_dir_all(&to).map_err(saving)?;
            continue;
        }
        if let Some(parent) = to.parent() { std::fs::create_dir_all(parent).map_err(saving)?; }
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&to).map_err(saving)?;
        // The stated size can lie: count what really comes out.
        let written = std::io::copy(&mut entry.by_ref().take(left + 1), &mut out).map_err(saving)?;
        if written > left { return Err(bad("it is too big")); }
        left -= written;
        #[cfg(unix)]
        if programs.contains(&name.as_str()) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755)).map_err(saving)?;
        }
        #[cfg(not(unix))]
        let _ = programs;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use zip::write::SimpleFileOptions;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sidestone-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sum(bytes: &[u8]) -> &'static str { Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>().leak() }

    /// Serves `body`, honouring Range when `ranges`. The first answer breaks off after `cut` bytes.
    /// Records the requests it got.
    async fn serve(body: Vec<u8>, ranges: bool, cut: usize) -> (&'static str, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url: &'static str = format!("http://{}/file", listener.local_addr().unwrap()).leak();
        let seen = Arc::new(Mutex::new(vec![]));
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buf = vec![0; 4096];
                let n = s.read(&mut buf).await.unwrap();
                let request = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                let first = log.lock().unwrap().is_empty();
                log.lock().unwrap().push(request.clone());
                let from = request.split("range: bytes=").nth(1).filter(|_| ranges).and_then(|r| r.split('-').next()?.parse::<usize>().ok()).unwrap_or(0);
                let head = if from > 0 {
                    format!("HTTP/1.1 206 Partial Content\r\ncontent-range: bytes {from}-{}/{}\r\ncontent-length: {}\r\n\r\n", body.len() - 1, body.len(), body.len() - from)
                } else {
                    format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", body.len())
                };
                let to = if first { cut } else { body.len() };
                let _ = s.write_all(head.as_bytes()).await;
                let _ = s.write_all(&body[from..to]).await;
                let _ = s.shutdown().await;
            }
        });
        (url, seen)
    }

    #[tokio::test]
    async fn carries_on_after_a_break_and_checks_the_whole() {
        let body: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        for ranges in [true, false] {
            let dir = temp(if ranges { "resume" } else { "restart" });
            let (url, seen) = serve(body.clone(), ranges, 100_000).await;
            let remote = Remote { file: "net", url, size: body.len() as u64, sha256: sum(&body) };
            let client = client(false).unwrap();
            assert!(fetch_with(&client, &remote, &dir, &Cancel::default(), |_| {}).await.is_err());
            assert!(!dir.join("net").exists(), "a broken download must not look installed");
            assert_eq!(std::fs::metadata(dir.join("net.part")).unwrap().len(), 100_000);
            let path = fetch_with(&client, &remote, &dir, &Cancel::default(), |_| {}).await.unwrap();
            assert_eq!(std::fs::read(path).unwrap(), body);
            assert!(!dir.join("net.part").exists());
            let seen = seen.lock().unwrap();
            assert!(seen[1].contains("range: bytes=100000-"));
            assert!(seen[0].contains(concat!("user-agent: sidestone/", env!("CARGO_PKG_VERSION"), "\r\n")));
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[tokio::test]
    async fn refuses_a_changed_file_and_stops_when_told() {
        let dir = temp("changed");
        let (url, _) = serve(b"not the network".to_vec(), true, 15).await;
        let client = client(false).unwrap();
        let remote = Remote { file: "net", url, size: 15, sha256: sum(b"the real thing!") };
        let e = fetch_with(&client, &remote, &dir, &Cancel::default(), |_| {}).await.unwrap_err();
        assert!(e.to_string().contains("damaged"), "{e}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);

        // A server that never answers.
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url: &'static str = format!("http://{}/", silent.local_addr().unwrap()).leak();
        let cancel = Cancel::default();
        let stop = cancel.clone();
        tokio::spawn(async move { tokio::time::sleep(Duration::from_millis(100)).await; stop.cancel() });
        let remote = Remote { url, ..remote };
        let r = tokio::time::timeout(Duration::from_secs(5), fetch_with(&client, &remote, &dir, &cancel, |_| {})).await.expect("cancel must not wait for the server");
        assert!(matches!(r, Err(Error::Cancelled)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn pack(at: &Path, build: impl FnOnce(&mut zip::ZipWriter<std::fs::File>)) {
        let mut w = zip::ZipWriter::new(std::fs::File::create(at).unwrap());
        build(&mut w);
        w.finish().unwrap();
    }

    #[test]
    fn unzip_keeps_everything_inside_its_folder() {
        let dir = temp("unzip");
        let zip = dir.join("a.zip");
        let o = SimpleFileOptions::default();
        for name in ["../out", "/etc/out", "a/../../out", "..\\out", "C:out"] {
            pack(&zip, |w| { w.start_file(name, o).unwrap(); w.write_all(b"x").unwrap(); });
            assert!(unzip(&zip, &dir.join("to"), &[], 100).is_err(), "{name}");
        }
        pack(&zip, |w| w.add_symlink("katago", "/bin/sh", o).unwrap());
        assert!(unzip(&zip, &dir.join("to"), &[], 100).is_err());
        pack(&zip, |w| { w.start_file("big", o).unwrap(); w.write_all(&[0; 1000]).unwrap(); });
        assert!(unzip(&zip, &dir.join("big"), &[], 999).is_err());
        assert!(!dir.join("out").exists());

        pack(&zip, |w| { for n in ["katago", "sub/README"] { w.start_file(n, o).unwrap(); w.write_all(n.as_bytes()).unwrap(); } });
        unzip(&zip, &dir.join("good"), &["katago"], 100).unwrap();
        assert_eq!(std::fs::read(dir.join("good/sub/README")).unwrap(), b"sub/README");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &str| std::fs::metadata(dir.join(p)).unwrap().permissions().mode() & 0o111;
            assert_eq!((mode("good/katago"), mode("good/sub/README")), (0o111, 0));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
