//! What the interface may ask for: one function per command in docs/ARCHITECTURE.md. All of them
//! run away from the window's own thread.
use crate::game::GameView;
use crate::session::{App, NewGame, blocking};
use crate::settings::Settings;
use crate::update::{DOWNLOAD, UpdateStatus, http};
use serde::Serialize;
use serde_json::{Value, json};
use sidestone_ai::AiProvider;
use sidestone_core::coach::{Hint, HintStep, Review};
use sidestone_core::sgf::NodeId;
use sidestone_core::types::Color;
use sidestone_engine::{DownloadProgress, DownloadState, EngineStatus};
use sidestone_library::import::{Imported, import};
use sidestone_library::ogs::{OgsGame, OgsPlayer};
use sidestone_library::packs::{self, Pack};
use sidestone_library::{CANCELLED, LibraryPage, LibraryQuery};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};

type Running<'a> = State<'a, Arc<App>>;
type Answer<T> = Result<T, String>;

#[tauri::command]
pub async fn game_current(app: Running<'_>) -> Answer<Option<GameView>> { Ok(app.current()) }

#[tauri::command]
pub async fn game_resume(app: Running<'_>) -> Answer<Option<GameView>> { Ok(app.resume().await) }

#[tauri::command]
pub async fn game_new(app: Running<'_>, options: NewGame) -> Answer<GameView> { app.new_game(options).await }

#[tauri::command]
pub async fn game_prepare(app: Running<'_>, size: Option<u8>) -> Answer<()> {
    app.prepare_opponent(size);
    Ok(())
}

#[tauri::command]
pub async fn game_open(app: Running<'_>, id: String) -> Answer<GameView> { app.open_game(id).await }

#[tauri::command]
pub async fn game_play(app: Running<'_>, point: String, last: Option<NodeId>) -> Answer<GameView> { app.play_after(&point, last) }

#[tauri::command]
pub async fn game_undo(app: Running<'_>, node: Option<NodeId>, last: Option<NodeId>) -> Answer<GameView> { app.undo(node.zip(last)) }

#[tauri::command]
pub async fn game_resign(app: Running<'_>) -> Answer<GameView> { app.resign() }

#[tauri::command]
pub async fn game_goto(app: Running<'_>, node: usize) -> Answer<GameView> { app.goto(node) }

#[tauri::command]
pub async fn game_step(app: Running<'_>, by: i64) -> Answer<GameView> { app.step(by) }

#[tauri::command]
pub async fn game_main_line(app: Running<'_>) -> Answer<GameView> { app.main_line() }

#[tauri::command]
pub async fn game_hint(app: Running<'_>, step: HintStep) -> Answer<Hint> { app.hint(step).await }

#[tauri::command]
pub async fn game_show_better(app: Running<'_>, move_number: u32) -> Answer<Hint> { app.show_better(move_number) }

#[tauri::command]
pub async fn game_save(app: Running<'_>) -> Answer<String> { app.save(true).await?.ok_or_else(|| "There is no open game to save.".into()) }

#[tauri::command]
pub async fn game_review(app: Running<'_>, side: Option<Color>) -> Answer<Review> { app.review(side).await }

#[tauri::command]
pub async fn game_sgf(app: Running<'_>) -> Answer<String> { app.sgf() }

/// Writes only game files, so that nothing in the window can use this to write anything else.
/// Returns the file it wrote.
#[tauri::command]
pub async fn game_export(app: Running<'_>, path: PathBuf) -> Answer<PathBuf> {
    let sgf = app.sgf()?;
    blocking(move || write_game(path, &sgf)).await
}

fn write_game(path: PathBuf, sgf: &str) -> Answer<PathBuf> {
    let failed = |e: std::io::Error| format!("Could not save the file: {e}");
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sgf")) {
        return std::fs::write(&path, sgf).map_err(failed).map(|()| path);
    }
    let mut name = path.into_os_string();
    name.push(".sgf");
    // The person was asked about the name they typed, not about this one.
    match std::fs::File::create_new(&name).and_then(|mut f| f.write_all(sgf.as_bytes())) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(format!("There is already a file called {}. Choose another name.", PathBuf::from(name).file_name().unwrap_or_default().display())),
        done => done.map_err(failed).map(|()| name.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::write_game;

    #[test]
    fn an_exported_game_ends_in_sgf_and_writes_over_nothing_unasked() {
        let dir = std::env::temp_dir().join(format!("sidestone export {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A dot in a name is not an ending.
        assert_eq!(write_game(dir.join("Black 3.5 kyu"), "a").unwrap(), dir.join("Black 3.5 kyu.sgf"));
        assert!(write_game(dir.join("Black 3.5 kyu"), "b").unwrap_err().contains("Black 3.5 kyu.sgf"));
        assert_eq!(std::fs::read_to_string(dir.join("Black 3.5 kyu.sgf")).unwrap(), "a");
        // Here the file window has asked already.
        write_game(dir.join("Black 3.5 kyu.sgf"), "c").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("Black 3.5 kyu.sgf")).unwrap(), "c");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[tauri::command]
pub async fn chat_ask(app: Running<'_>, text: String) -> Answer<String> { app.ask(text) }

#[tauri::command]
pub async fn chat_stop(app: Running<'_>) -> Answer<()> {
    app.stop_answer();
    Ok(())
}

#[tauri::command]
pub async fn library_list(app: Running<'_>, query: LibraryQuery) -> Answer<LibraryPage> {
    let library = app.library().await?;
    blocking(move || library.list(&query)).await
}

#[tauri::command]
pub async fn library_import(app: Running<'_>, paths: Vec<PathBuf>) -> Answer<Imported> {
    let library = app.library().await?;
    let done = blocking(move || import(&library, &paths)).await?;
    if done.added > 0 { app.tell("library://changed", Value::Null) }
    Ok(done)
}

#[tauri::command]
pub async fn library_delete(app: Running<'_>, ids: Vec<String>) -> Answer<()> { app.delete_games(ids).await }

#[tauri::command]
pub async fn packs_list(app: Running<'_>) -> Answer<Vec<Pack>> {
    let library = app.library().await?;
    blocking(move || packs::list(&library)).await
}

#[tauri::command]
pub async fn pack_download(app: Running<'_>, id: String) -> Answer<()> {
    let library = app.library().await?;
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut running = app.downloads.lock().unwrap();
        if running.contains_key(&id) { return Err("This is already being downloaded.".into()) }
        running.insert(id.clone(), stop.clone());
    }
    let say = |done, total, state, error| app.tell("download://progress", json!(DownloadProgress { id: id.clone(), done, total, state, error }));
    // The last count and when it was told: a fast download would flood the window with events.
    let last = Mutex::new((0, None::<u64>, None::<Instant>));
    let result = packs::download(library, &id, stop, |done, total| {
        let mut last = last.lock().unwrap();
        (last.0, last.1) = (done, total);
        if last.2.is_none_or(|t| t.elapsed() > Duration::from_millis(100)) {
            last.2 = Some(Instant::now());
            say(done, total, DownloadState::Running, None);
        }
    }).await;
    app.downloads.lock().unwrap().remove(&id);
    let (done, total, _) = *last.lock().unwrap();
    match &result {
        Ok(_) => {
            say(done, total, DownloadState::Done, None);
            app.tell("library://changed", Value::Null);
        }
        Err(e) if e == CANCELLED => say(done, total, DownloadState::Cancelled, None),
        Err(e) => say(done, total, DownloadState::Failed, Some(e.clone())),
    }
    result.map(|_| ())
}

#[tauri::command]
pub async fn pack_remove(app: Running<'_>, id: String) -> Answer<()> {
    let library = app.library().await?;
    blocking(move || packs::remove(&library, &id)).await?;
    app.tell("library://changed", Value::Null);
    Ok(())
}

#[tauri::command]
pub async fn ogs_players(app: Running<'_>, query: String) -> Answer<Vec<OgsPlayer>> { app.ogs().await?.players(&query).await }

#[derive(Serialize)]
pub struct OgsList { games: Vec<OgsGame>, more: bool }

#[tauri::command]
pub async fn ogs_games(app: Running<'_>, player: u64, page: u32) -> Answer<OgsList> {
    let library = app.library().await?;
    let page = app.ogs().await?.games(&library, player, page).await?;
    Ok(OgsList { games: page.games, more: page.more })
}

#[tauri::command]
pub async fn ogs_import(app: Running<'_>, r#ref: String) -> Answer<String> {
    let library = app.library().await?;
    let id = app.ogs().await?.import(&library, &r#ref).await?;
    app.tell("library://changed", Value::Null);
    Ok(id)
}

#[tauri::command]
pub async fn settings_get(app: Running<'_>) -> Answer<Settings> { Ok(app.settings.get()) }

#[tauri::command]
pub async fn settings_set(app: Running<'_>, settings: Settings) -> Answer<Settings> { app.change_settings(settings).await }

#[tauri::command]
pub async fn engine_status(app: Running<'_>) -> Answer<EngineStatus> { Ok(app.engine.status().await) }

#[tauri::command]
pub async fn engine_install(app: Running<'_>, id: String) -> Answer<()> {
    let teller = app.inner().clone();
    let result = app.engine.install(&id, move |p| teller.tell("download://progress", json!(p))).await;
    result.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn asset_remove(app: Running<'_>, id: String) -> Answer<()> { app.engine.remove(&id).await.map_err(|e| e.to_string()) }

#[tauri::command]
pub async fn download_cancel(app: Running<'_>, id: String) -> Answer<()> {
    if let Some(stop) = app.downloads.lock().unwrap().get(&id) { stop.store(true, Ordering::SeqCst) }
    app.engine.cancel_install(&id);
    Ok(())
}

#[tauri::command]
pub async fn engine_restart(app: Running<'_>) -> Answer<()> {
    app.engine.restart().await;
    app.revive();
    Ok(())
}

#[tauri::command]
pub async fn ai_providers(app: Running<'_>) -> Answer<Vec<AiProvider>> {
    let settings = app.settings.get();
    Ok(app.ai.providers(settings.ai.local_url.as_deref()).await)
}

#[tauri::command]
pub async fn ai_set_key(app: Running<'_>, provider: String, key: String) -> Answer<()> { app.ai.set_key(&provider, &key).await }

#[tauri::command]
pub async fn ai_clear_key(app: Running<'_>, provider: String) -> Answer<()> { app.ai.clear_key(&provider).await }

// --- A newer version ---------------------------------------------------------------------------

#[tauri::command]
pub async fn update_status(app: Running<'_>) -> Answer<UpdateStatus> { Ok(app.updates.status()) }

/// Asks now, because the person pressed the button.
#[tauri::command]
pub async fn update_look(app: Running<'_>) -> Answer<UpdateStatus> { app.updates.look().await }

/// What Tauri's updater makes of the news that was kept. Restored news must be signed for its version.
fn found_update(app: &App, handle: &AppHandle) -> Answer<Update> {
    let failed = "This version can't be installed from here. Get it from the download page.";
    if !app.updates.status().found.is_some_and(|f| f.by_itself) { return Err(failed.into()) }
    // Tauri would hide the window before the Windows installer starts. When that fails, the person must see why.
    let updater = handle.updater_builder().configure_client(http).on_before_exit(|| {}).build().map_err(|_| failed)?;
    app.updates.latest().and_then(|latest| updater.restore_update(latest).ok().flatten()).ok_or_else(|| failed.into())
}

/// Fetches the package and checks who signed it. Nothing is installed yet.
#[tauri::command]
pub async fn update_download(app: Running<'_>, handle: AppHandle) -> Answer<()> {
    let update = found_update(&app, &handle)?;
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut running = app.downloads.lock().unwrap();
        if running.contains_key(DOWNLOAD) { return Err("This is already being downloaded.".into()) }
        running.insert(DOWNLOAD.into(), stop.clone());
    }
    let say = |done, total, state, error| app.tell("download://progress", json!(DownloadProgress { id: DOWNLOAD.into(), done, total, state, error }));
    let (mut done, mut told) = (0u64, None::<Instant>);
    let fetched = tokio::select! {
        fetched = update.download(|chunk, total| {
            done += chunk as u64;
            if told.is_none_or(|t| t.elapsed() > Duration::from_millis(100)) {
                told = Some(Instant::now());
                say(done, total, DownloadState::Running, None);
            }
        }, || {}) => fetched.map_err(|e| Some(why(&e))),
        () = stopped(&stop) => Err(None),
    };
    let result = match fetched {
        Ok(bytes) => app.updates.keep(&update.version, bytes).await.map_err(Some),
        Err(e) => Err(e),
    };
    app.downloads.lock().unwrap().remove(DOWNLOAD);
    match result {
        Ok(()) => {
            app.tell_update();
            say(done, None, DownloadState::Done, None);
            Ok(())
        }
        Err(None) => {
            say(done, None, DownloadState::Cancelled, None);
            Err(CANCELLED.into())
        }
        Err(Some(e)) => {
            say(done, None, DownloadState::Failed, Some(e.clone()));
            Err(e)
        }
    }
}

async fn stopped(stop: &AtomicBool) {
    while !stop.load(Ordering::SeqCst) { tokio::time::sleep(Duration::from_millis(100)).await }
}

/// Puts the package in place and starts the new version. On Windows the installer does the second part,
/// and this never returns.
#[tauri::command]
pub async fn update_install(app: Running<'_>, handle: AppHandle) -> Answer<()> {
    let update = found_update(&app, &handle)?;
    let bytes = app.updates.kept_package(&update.version).await?;
    app.before_update().await?;
    // A password that was not given says nothing against the package, so it stays for the next try.
    let installed = blocking(move || Ok(update.install(bytes).map_err(|e| (why(&e), matches!(e, tauri_plugin_updater::Error::Io(_)))))).await?;
    if !matches!(installed, Err((_, true))) { app.updates.forget_package() }
    if let Err((e, _)) = installed {
        app.updates.remember(None);
        app.tell_update();
        return Err(e);
    }
    handle.request_restart();
    Ok(())
}

fn why(e: &tauri_plugin_updater::Error) -> String {
    use tauri_plugin_updater::Error::*;
    match e {
        Minisign(_) | Base64(_) | SignatureUtf8(_) | MissingSignedVersion | SignedVersionMismatch { .. } => "The download is not signed by Sidestone's maker, so it was thrown away. Nothing was installed.".into(),
        Reqwest(_) | Network(_) => "The download stopped. Check the internet connection and try again.".into(),
        other => format!("The new version could not be put in place, so you still have the old one. ({other})"),
    }
}
