mod check;
mod commands;
#[cfg(target_os = "linux")]
mod drawing;
mod game;
mod host;
pub mod session;
pub mod settings;
mod update;

pub use check::check_engine_main;
pub use game::{AnswerStatus, GameView, ThreadEntry};
pub use sidestone_ai::tool_server_main;

use session::App;
use sidestone_engine::Included;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{Emitter, Manager, RunEvent};

/// The macro writes the whole interface into the program at each place it stands, so it stands here only.
fn context() -> tauri::Context {
    tauri::generate_context!()
}

/// The engine that came inside the app, if this build has one. It lies beside this program, and its
/// network with the app's other files. The app also starts without either folder: a development
/// build on a Mac can have no Resources, and Tauri doesn't say where a program is that was started
/// through a symbolic link.
fn included(resources: tauri::Result<PathBuf>) -> Included {
    let exe = tauri::utils::platform::current_exe().ok();
    match (exe.as_deref().and_then(Path::parent), resources) {
        (Some(programs), Ok(resources)) => Included::find(programs, &resources),
        _ => Included::default(),
    }
}

/// The file this app was started from, when it is an AppImage.
fn appimage(handle: &tauri::AppHandle) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    return handle.env().appimage.map(PathBuf::from);
    #[cfg(not(target_os = "linux"))]
    { let _ = handle; None }
}

pub fn run() {
    // First of all: it may not run beside another thread.
    #[cfg(target_os = "linux")]
    drawing::choose();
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
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|handle| {
            let window = handle.handle().clone();
            let emit = Box::new(move |event: &str, payload| {
                let _ = window.emit(event, payload);
            });
            let app = App::new(&handle.path().app_config_dir()?, &handle.path().app_data_dir()?, included(handle.path().resource_dir()), emit);
            // Without a key nothing could be checked, so nothing is installed.
            let key = handle.config().plugins.0.get("updater").and_then(|u| u["pubkey"].as_str()).is_some_and(|key| !key.is_empty());
            app.updates.allow_install(key && update::replaceable(appimage(handle.handle()).as_deref()));
            handle.manage(app.clone());
            tauri::async_runtime::spawn(app.run());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            game_current, game_resume, game_new, game_prepare, game_open, game_play, game_undo, game_resign, game_goto, game_step, game_main_line, game_hint,
            game_show_better, game_save, game_review, game_sgf, game_export, chat_ask, chat_stop, library_list, library_import,
            library_delete, packs_list, pack_download, pack_remove, ogs_players, ogs_games, ogs_import, settings_get, settings_set,
            engine_status, engine_install, asset_remove, download_cancel, engine_restart, ai_providers, ai_set_key, ai_clear_key,
            update_status, update_look, update_download, update_install,
        ])
        .build(context())
        .expect("Sidestone could not start")
        .run(|handle, event| {
            if let RunEvent::Exit = event {
                let app = handle.state::<std::sync::Arc<App>>().inner().clone();
                // The window is gone already; a disk that hangs must not keep the program alive.
                let _ = tauri::async_runtime::block_on(async { tokio::time::timeout(Duration::from_secs(5), app.close()).await });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_resource_folder_only_means_that_no_engine_is_inside() {
        let none = included(Err(tauri::Error::UnknownPath));
        assert_eq!(format!("{none:?}"), format!("{:?}", Included::default()));
    }
}
