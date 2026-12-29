//! `sidestone --check-engine`: does the app find the engine that came inside it, and does that one
//! work? No window and no internet. The release runs this in every finished package.
use sidestone_core::types::{Color, Depth, Line, Rules};
use sidestone_engine::{Engine, EngineSettings, Kind, Priority};
use tauri::utils::{Env, platform::resource_dir};

const FLAG: &str = "--check-engine";

/// The exit code when the program was started for this, else None.
pub fn check_engine_main() -> Option<i32> {
    if std::env::args_os().nth(1)? != FLAG {
        return None;
    }
    Some(match tauri::async_runtime::block_on(check()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    })
}

async fn check() -> Result<(), String> {
    let resources = resource_dir(crate::context().package_info(), &Env::default()).map_err(|e| e.to_string())?;
    // A folder of its own: what the person installed or chose must not stand in for what is inside.
    let data = std::env::temp_dir().join(format!("sidestone check {}", std::process::id()));
    let engine = Engine::new(&data, crate::included(Ok(resources)), EngineSettings::default());
    let result = look(&engine).await;
    engine.restart().await;
    let _ = std::fs::remove_dir_all(data);
    result
}

async fn look(engine: &Engine) -> Result<(), String> {
    let status = engine.status().await;
    println!("{:?}, KataGo {}, {}", status.state, status.version.as_deref().unwrap_or("?"), status.backend.as_deref().unwrap_or("?"));
    for a in &status.assets {
        println!("{}: included {}, installed {}, to download {}, {} bytes", a.id, a.included, a.installed, a.available, a.bytes);
    }
    for kind in [Kind::Engine, Kind::Network] {
        if !status.assets.iter().any(|a| a.kind == kind && a.included) {
            return Err(format!("There is no {} inside this app. {}", if kind == Kind::Engine { "engine" } else { "network" }, status.message.unwrap_or_default()));
        }
    }
    let empty = Line { size: 19, rules: Rules::Japanese, komi: 6.5, setup: vec![], moves: vec![], to_play: Color::Black };
    let quick = engine.analyse(&empty, Depth::Quick, Priority::Current).await.map_err(|e| e.to_string())?;
    println!("The empty board: {:.1} points for Black, {} points of territory read, by {}", quick.score, quick.ownership.len(), quick.network);
    if quick.ownership.len() != 361 || quick.score.abs() > 3.0 {
        return Err("That is not what KataGo says about an empty board.".into());
    }
    // It must not pass off the quick network's word as a verdict.
    match engine.analyse(&empty, Depth::Checked, Priority::Current).await {
        Ok(_) => Err("A move was judged without the strong network.".into()),
        Err(e) => {
            println!("Judging a move: {e}");
            Ok(())
        }
    }
}
