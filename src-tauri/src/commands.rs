//! What the interface may ask for: one function per command in docs/ARCHITECTURE.md. All of them
//! run away from the window's own thread.
use crate::game::GameView;
use crate::session::{App, NewGame, blocking};
use crate::settings::Settings;
use serde::Serialize;
use serde_json::{Value, json};
use sidestone_ai::AiProvider;
use sidestone_core::coach::{Hint, HintStep, Review};
use sidestone_engine::{DownloadProgress, DownloadState, EngineStatus};
use sidestone_library::import::{Imported, import};
use sidestone_library::ogs::{OgsGame, OgsPlayer};
use sidestone_library::packs::{self, Pack};
use sidestone_library::{CANCELLED, LibraryPage, LibraryQuery};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::State;

type Running<'a> = State<'a, Arc<App>>;
type Answer<T> = Result<T, String>;

#[tauri::command]
pub async fn game_current(app: Running<'_>) -> Answer<Option<GameView>> { Ok(app.current()) }

#[tauri::command]
pub async fn game_new(app: Running<'_>, options: NewGame) -> Answer<GameView> { app.new_game(options).await }

#[tauri::command]
pub async fn game_open(app: Running<'_>, id: String) -> Answer<GameView> { app.open_game(id).await }

#[tauri::command]
pub async fn game_play(app: Running<'_>, point: String) -> Answer<GameView> { app.play(&point) }

#[tauri::command]
pub async fn game_undo(app: Running<'_>) -> Answer<GameView> { app.undo() }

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
pub async fn game_review(app: Running<'_>) -> Answer<Review> { app.review().await }

#[tauri::command]
pub async fn game_sgf(app: Running<'_>) -> Answer<String> { app.sgf() }

/// Writes only game files, so that nothing in the window can use this to write anything else.
#[tauri::command]
pub async fn game_export(app: Running<'_>, path: PathBuf) -> Answer<()> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sgf")) {
        return Err("Give the file a name that ends in .sgf.".into());
    }
    let sgf = app.sgf()?;
    blocking(move || std::fs::write(&path, sgf).map_err(|e| format!("Could not save the file: {e}"))).await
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
