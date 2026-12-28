mod commands;
mod game;
mod host;
pub mod session;
pub mod settings;

pub use game::{AnswerStatus, GameView, ThreadEntry};
pub use sidestone_ai::tool_server_main;

use session::App;
use std::time::Duration;
use tauri::{Emitter, Manager, RunEvent};

pub fn run() {
    use commands::*;
    tauri::Builder::default()
        // Two programs on one library would write over each other's games. This plugin comes
        // first, so that a second one ends before it opens anything.
        .plugin(tauri_plugin_single_instance::init(|handle, _, _| {
            if let Some(window) = handle.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|handle| {
            let window = handle.handle().clone();
            let emit = Box::new(move |event: &str, payload| {
                let _ = window.emit(event, payload);
            });
            let app = App::new(&handle.path().app_config_dir()?, &handle.path().app_data_dir()?, emit);
            handle.manage(app.clone());
            tauri::async_runtime::spawn(app.run());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            game_current, game_new, game_open, game_play, game_undo, game_resign, game_goto, game_step, game_main_line, game_hint,
            game_show_better, game_save, game_review, game_sgf, game_export, chat_ask, chat_stop, library_list, library_import,
            library_delete, packs_list, pack_download, pack_remove, ogs_players, ogs_games, ogs_import, settings_get, settings_set,
            engine_status, engine_install, asset_remove, download_cancel, engine_restart, ai_providers, ai_set_key, ai_clear_key,
        ])
        .build(tauri::generate_context!())
        .expect("Sidestone could not start")
        .run(|handle, event| {
            if let RunEvent::Exit = event {
                let app = handle.state::<std::sync::Arc<App>>().inner().clone();
                // The window is gone already; a disk that hangs must not keep the program alive.
                let _ = tauri::async_runtime::block_on(async { tokio::time::timeout(Duration::from_secs(5), app.close()).await });
            }
        });
}
