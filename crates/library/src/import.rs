//! Games from the person's own files and folders.
use crate::store::{Added, Library, Shelf, read_bounded};
use crate::Result;
use crate::ogs::ogs_source;
use serde::Serialize;
use sidestone_core::sgf::{self, Tree};
use std::path::{Path, PathBuf};

const STILL_PLAYING: &str = "This OGS game has no result, so it may still be going on. Import it again when it is over.";
const MAX_FILES: usize = 100_000;
/// Games are written in groups, so that a large folder is not all in memory at once.
const GROUP: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub file: String,
    pub why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Imported {
    pub added: u32,
    pub skipped: Vec<Skipped>,
    /// The library ids of all the games found, those that were already there included, so that
    /// the app can open what the person picked.
    pub ids: Vec<String>,
}

/// Copies the games into the local shelf. A folder is searched for .sgf files, folders in it too.
/// A file with many games adds each of them. What cannot be read is reported, not fatal.
pub fn import(library: &Library, paths: &[PathBuf]) -> Result<Imported> {
    let mut done = Imported::default();
    let mut waiting: Vec<(String, Tree)> = vec![];
    for (name, path) in find_files(paths, &mut done.skipped) {
        let mut skip = |why: String| done.skipped.push(Skipped { file: name.clone(), why });
        match read_bounded(&path).map_err(|e| format!("Could not read the file: {e}")).and_then(|b| sgf::parse_all(&b).map_err(|e| e.to_string())) {
            Err(why) => skip(why),
            Ok(games) => {
                let many = games.len() > 1;
                for (i, game) in games.into_iter().enumerate() {
                    let name = if many { format!("{name}, game {}", i + 1) } else { name.clone() };
                    match game {
                        // OGS gives out the record of a running game too, and that one may not be analysed.
                        Ok(tree) if unfinished_on_ogs(&tree) => done.skipped.push(Skipped { file: name, why: STILL_PLAYING.into() }),
                        Ok(tree) => waiting.push((name, tree)),
                        Err(e) => done.skipped.push(Skipped { file: name, why: e.to_string() }),
                    }
                }
            }
        }
        if waiting.len() >= GROUP {
            store(library, &mut waiting, &mut done)?;
        }
    }
    store(library, &mut waiting, &mut done)?;
    Ok(done)
}

fn store(library: &Library, waiting: &mut Vec<(String, Tree)>, done: &mut Imported) -> Result<()> {
    let (names, trees): (Vec<_>, Vec<_>) = std::mem::take(waiting).into_iter().unzip();
    for (file, added) in names.into_iter().zip(library.add(Shelf::Local, &trees)?) {
        match added {
            Added::New(id) => {
                done.added += 1;
                done.ids.push(id);
            }
            Added::Already(id) => {
                done.ids.push(id);
                done.skipped.push(Skipped { file, why: "This game is already in your library.".into() });
            }
        }
    }
    Ok(())
}

/// Whether a record names an OGS game and no result.
fn unfinished_on_ogs(tree: &Tree) -> bool {
    let info = tree.info();
    matches!(info.result.trim(), "" | "?") && ogs_source(&info).is_some()
}

/// The files to read, each with the name to show. Links inside folders are not followed: they
/// may lead in circles or out of what the person picked.
fn find_files(paths: &[PathBuf], skipped: &mut Vec<Skipped>) -> Vec<(String, PathBuf)> {
    let mut found = vec![];
    let mut skip = |path: &Path, why: String| skipped.push(Skipped { file: path.display().to_string(), why });
    for picked in paths {
        if !picked.is_dir() {
            found.push((name_of(picked), picked.clone()));
            continue;
        }
        let mut folders = vec![picked.clone()];
        while let Some(folder) = folders.pop() {
            let mut entries: Vec<_> = match std::fs::read_dir(&folder) {
                Ok(entries) => entries.flatten().collect(),
                Err(e) => {
                    skip(&folder, format!("Could not open the folder: {e}"));
                    continue;
                }
            };
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let path = entry.path();
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_dir() {
                    folders.push(path);
                } else if kind.is_file() && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("sgf")) {
                    if found.len() == MAX_FILES {
                        skip(picked, format!("Only the first {MAX_FILES} files were read."));
                        return found;
                    }
                    let name = path.strip_prefix(picked).unwrap_or(&path).display().to_string();
                    found.push((name, path));
                }
            }
        }
    }
    found
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::LibraryQuery;
    use crate::testing::{Folder, SHUSAKU};
    use std::fs;

    #[tokio::test]
    async fn a_running_ogs_game_does_not_get_in_by_file() {
        let dir = Folder::new("running");
        let library = Library::open(&dir.join("library")).unwrap();
        let game = |extra: &str| format!("(;GM[1]SZ[9]PB[a]PW[b]PC[OGS: https://online-go.com/game/77]{extra};B[ee];W[cc])");
        let (running, over) = (dir.join("running.sgf"), dir.join("over.sgf"));
        fs::write(&running, game("")).unwrap();
        fs::write(&over, game("RE[B+R]")).unwrap();
        let done = import(&library, &[running, over]).unwrap();
        assert_eq!((done.added, done.skipped.len()), (1, 1));
        assert!(done.skipped[0].why.contains("may still be going on"));
        // Nor does what a file says about itself stand in for asking the server.
        assert_eq!(library.from_source("https://online-go.com/game/77").unwrap(), None);
    }

    #[test]
    fn a_file_that_sets_up_the_whole_board_again_and_again_is_refused_fast() {
        let dir = Folder::new("set-up");
        let library = Library::open(&dir.join("library")).unwrap();
        // One game, and the same in many small ones.
        let (one, many) = (dir.join("one.sgf"), dir.join("many.sgf"));
        fs::write(&one, format!("(;SZ[19]{})", ";AB[aa:ss]".repeat(100_000))).unwrap();
        fs::write(&many, format!("(;SZ[19]{})", ";AB[aa:ss]".repeat(1000)).repeat(100)).unwrap();
        let from = std::time::Instant::now();
        let done = import(&library, &[one, many]).unwrap();
        assert!(done.added <= 3 && done.skipped.len() >= 98, "{done:?}");
        assert!(from.elapsed().as_secs() < 5, "{:?}", from.elapsed());
    }

    #[test]
    fn a_folder_is_imported_and_every_refusal_has_a_reason() {
        let dir = Folder::new("import");
        let files = dir.join("files");
        fs::create_dir_all(files.join("old/deep")).unwrap();
        fs::write(files.join("old/deep/a.SGF"), SHUSAKU).unwrap();
        fs::write(files.join("b copy.sgf"), SHUSAKU).unwrap();
        fs::write(files.join("chess.sgf"), "(;GM[3];W[e4])").unwrap();
        fs::write(files.join("letter.txt"), "not looked at").unwrap();
        fs::write(files.join("two.sgf"), "(;SZ[9]PB[x];B[aa])(;SZ[25];B[aa])").unwrap();
        fs::write(files.join("huge.sgf"), vec![b' '; sgf::MAX_BYTES + 1]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&files, files.join("old/round")).unwrap();
        let library = Library::open(&dir.join("library")).unwrap();
        let picked = dir.join("notes.txt");
        fs::write(&picked, "hello").unwrap();

        let done = import(&library, &[files.clone(), picked, dir.join("missing.sgf")]).unwrap();
        assert_eq!((done.added, done.ids.len()), (2, 3));
        assert_eq!(library.list(&LibraryQuery::default()).unwrap().total, 2);
        let why = |file: &str| {
            let name = file.replace('/', std::path::MAIN_SEPARATOR_STR);
            done.skipped.iter().find(|s| s.file == name).unwrap_or_else(|| panic!("{file} is not in {:?}", done.skipped)).why.clone()
        };
        assert_eq!(done.skipped.len(), 6);
        assert!(why("old/deep/a.SGF").contains("already"));
        assert!(why("chess.sgf").contains("another game"));
        assert!(why("two.sgf, game 2").contains("25×25"));
        assert!(why("huge.sgf").contains("larger than 4 MB"));
        assert!(why("notes.txt").contains("not an SGF"));
        assert!(why("missing.sgf").contains("Could not read"));
    }
}
