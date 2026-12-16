#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|arg| arg == "--mcp") {
        if let Err(err) = voxi_desktop::run_mcp_stdio() {
            eprintln!("voxi mcp failed: {err}");
            std::process::exit(1);
        }
        return;
    }

    if let Err(err) = voxi_desktop::run() {
        eprintln!("voxi startup failed: {err}");
        std::process::exit(1);
    }
}
