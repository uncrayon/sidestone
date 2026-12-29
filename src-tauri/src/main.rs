#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The command-line models start this same program again as their tool server.
    if let Some(code) = sidestone_lib::tool_server_main() {
        std::process::exit(code);
    }
    if let Some(code) = sidestone_lib::check_engine_main() {
        std::process::exit(code);
    }
    sidestone_lib::run()
}
