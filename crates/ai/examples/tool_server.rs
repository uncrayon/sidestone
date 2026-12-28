//! The tool server alone, without the app around it. The tests start it as the model's app would.
fn main() {
    std::process::exit(sidestone_ai::tool_server_main().unwrap_or(2));
}
