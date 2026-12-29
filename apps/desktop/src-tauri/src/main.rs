#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--mcp") {
        if let Err(err) = voxi_desktop::run_mcp_stdio() {
            eprintln!("voxi mcp failed: {err}");
            std::process::exit(1);
        }
        return;
    }

    if let Some(first) = args.get(1) {
        if voxi_desktop::is_cli_subcommand(first) {
            if let Err(err) = voxi_desktop::run_cli(&args[1..]) {
                eprintln!("voxi cli failed: {err}");
                std::process::exit(1);
            }
            return;
        }
    }

    if let Err(err) = voxi_desktop::run() {
        eprintln!("voxi startup failed: {err}");
        std::process::exit(1);
    }
}
