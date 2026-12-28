//! The person's games on disk, and the ways games get there: files, collections, OGS.
//!
//! Errors are sentences for the person. Everything here except the two downloaders blocks:
//! call it from a blocking task.
pub mod import;
pub mod ogs;
pub mod packs;
pub mod store;

pub use store::{Library, LibraryGame, LibraryPage, LibraryQuery, Shelf, Sidecar};

pub type Result<T> = std::result::Result<T, String>;

/// The error of a download the person stopped.
pub const CANCELLED: &str = "cancelled";

/// All that a server learns about us.
const USER_AGENT: &str = concat!("Sidestone/", env!("CARGO_PKG_VERSION"));

/// Seconds since 1970 as year, month and day (Howard Hinnant's civil_from_days).
fn civil(seconds: i64) -> (i64, i64, i64) {
    let days = seconds.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

fn iso_date(seconds: i64) -> String {
    let (y, m, d) = civil(seconds);
    format!("{y:04}-{m:02}-{d:02}")
}

fn iso_time(seconds: i64) -> String {
    let s = seconds.rem_euclid(86_400);
    format!("{}T{:02}:{:02}:{:02}Z", iso_date(seconds), s / 3600, s / 60 % 60, s % 60)
}

/// Today's date in UTC, as game files write it.
pub fn today() -> String {
    iso_date(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64))
}

#[cfg(test)]
mod testing {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Move 127 of this game is the ear-reddening move.
    pub const SHUSAKU: &str = include_str!("../fixtures/shusaku-gennan-1846-09-11.sgf");
    pub const SHUSAKU_2: &str = include_str!("../fixtures/shusaku-gennan-1846-09.sgf");

    /// A folder of its own for one test, gone afterwards.
    pub struct Folder(PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("sidestone-library-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
    }

    impl std::ops::Deref for Folder {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Status, extra header lines and body.
    pub type Answer = (u16, &'static str, Vec<u8>);

    /// A web server on this computer. It answers each request with `answer`, which gets the
    /// request's text, and keeps the requests it got.
    pub async fn serve(answer: impl Fn(&str) -> Answer + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(vec![]));
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = vec![];
                while !request.ends_with(b"\r\n\r\n") {
                    let mut buffer = [0; 1024];
                    match socket.read(&mut buffer).await {
                        Ok(n) if n > 0 => request.extend_from_slice(&buffer[..n]),
                        _ => break,
                    }
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                let (status, headers, body) = answer(&request);
                log.lock().unwrap().push(request);
                let head = format!("HTTP/1.1 {status} x\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n", body.len());
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.shutdown().await;
            }
        });
        (host, seen)
    }

    #[test]
    fn dates_are_right_around_leap_days() {
        assert_eq!(super::iso_time(951_782_399), "2000-02-28T23:59:59Z");
        assert_eq!(super::iso_date(951_782_400), "2000-02-29");
        assert_eq!(super::iso_date(-1), "1969-12-31");
    }
}
