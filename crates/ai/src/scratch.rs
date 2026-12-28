//! A private folder for one question, removed when dropped. The command-line app runs in
//! `work`, which is empty; what we hand it sits beside that folder, not inside it.

use std::io::Write;
use std::path::PathBuf;

pub struct Scratch {
    base: PathBuf,
    pub work: PathBuf,
}

/// 256 random bits as hex.
pub fn random_hex() -> Result<String, String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| format!("This computer gave no random numbers: {e}"))?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

impl Scratch {
    pub fn new() -> Result<Scratch, String> {
        // The temp folder can be shared with other users: a name they can't guess, created by
        // us and closed to them, so nobody can prepare it or look inside.
        let base = std::env::temp_dir().join(format!("sidestone-{}", &random_hex()?[..32]));
        #[cfg_attr(windows, expect(unused_mut))]
        let mut make = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        let work = base.join("work");
        make.create(&base).and_then(|_| make.create(&work)).map_err(|e| format!("Could not create a temporary folder: {e}"))?;
        Ok(Scratch { base, work })
    }

    /// Writes a file only this user can read.
    pub fn file(&self, name: &str, contents: &str) -> Result<PathBuf, String> {
        let path = self.base.join(name);
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        open.open(&path).and_then(|mut f| f.write_all(contents.as_bytes())).map_err(|e| format!("Could not write a temporary file: {e}"))?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}
