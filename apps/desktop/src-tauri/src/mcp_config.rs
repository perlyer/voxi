use std::path::PathBuf;

pub const APP_IDENTIFIER: &str = "io.github.perlyer.voxi";

/// Resolves Voxi's runtime data directory matching Tauri's `app_data_dir()`.
/// Can be overridden via `VOXI_DATA_DIR` (useful for tests or portable setups).
pub fn resolve_default_data_root() -> Result<PathBuf, String> {
    if let Ok(explicit) = std::env::var("VOXI_DATA_DIR") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }

    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").map_err(|_| "HOME environment variable is not set")?;
        Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join(APP_IDENTIFIER))
    }

    #[cfg(target_os = "windows")]
    {
        let appdata =
            std::env::var("APPDATA").map_err(|_| "APPDATA environment variable is not set")?;
        Ok(PathBuf::from(appdata).join(APP_IDENTIFIER))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                return Ok(PathBuf::from(trimmed).join(APP_IDENTIFIER));
            }
        }
        let home = std::env::var("HOME").map_err(|_| "HOME environment variable is not set")?;
        Ok(PathBuf::from(home)
            .join(".local")
            .join("share")
            .join(APP_IDENTIFIER))
    }
}

/// Returns the current executable path, falling back to the platform default binary name.
pub fn voxi_executable_path() -> String {
    std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "/Applications/Voxi.app/Contents/MacOS/Voxi".to_owned()
            } else if cfg!(target_os = "windows") {
                "Voxi.exe".to_owned()
            } else {
                "voxi".to_owned()
            }
        })
}

/// Builds a ready-to-paste MCP client configuration JSON snippet referencing `Voxi --mcp`.
pub fn build_mcp_client_config_json() -> String {
    let exe = voxi_executable_path();
    let payload = serde_json::json!({
        "mcpServers": {
            "voxi": {
                "command": exe,
                "args": ["--mcp"]
            }
        }
    });
    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_owned())
}
