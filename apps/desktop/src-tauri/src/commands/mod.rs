mod ai;
mod library;
mod recording;
mod screenshots;
mod system;

use std::sync::Arc;

use tauri::{AppHandle, State};

use crate::{platform, state::AppBackend};

pub use self::{ai::*, library::*, recording::*, screenshots::*, system::*};

pub(super) type Backend<'a> = State<'a, Arc<AppBackend>>;

async fn copy_on_main_if_macos(app: &AppHandle, text: String) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let _ = tx.send(platform::copy_to_clipboard(&text));
        })
        .map_err(|e| e.to_string())?;
        rx.await.map_err(|e| e.to_string())?
    } else {
        tokio::task::spawn_blocking(move || platform::copy_to_clipboard(&text))
            .await
            .map_err(|e| e.to_string())?
    }
}
