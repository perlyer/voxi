use std::sync::PoisonError;

use rusqlite::params;

use super::{types::*, *};
use crate::{
    ai::{self},
    llama::{self},
};

impl AppBackend {
    pub fn sync_external_settings_and_emit(&self) -> bool {
        if lock_or_recover(&self.active_recording).is_some() {
            return false;
        }
        if self.sync_external_settings_if_changed() {
            self.emit_current();
            true
        } else {
            false
        }
    }

    pub(super) fn sync_external_settings_if_changed(&self) -> bool {
        let path = self.data_root.join(SETTINGS_FILE);
        let disk_fp = read_file_fingerprint(&path);
        let reloaded_opt = {
            let mut tracked = lock_or_recover(&self.settings_fingerprint);
            if disk_fp.is_some() && *tracked != disk_fp {
                let reloaded = load_settings(&path);
                self.universal_manager
                    .set_unload_timeout_secs(reloaded.model_unload_timeout_secs);
                *lock_or_recover(&self.settings) = reloaded.clone();
                *tracked = disk_fp;
                Some(reloaded)
            } else {
                None
            }
        };
        if let Some(reloaded) = reloaded_opt {
            let preflight = self.assets.run_preflight(
                reloaded.asr_engine,
                reloaded.backend,
                reloaded.custom_binary_path.as_deref(),
                reloaded.custom_sherpa_path.as_deref(),
            );
            *lock_or_recover(&self.cached_preflight) = preflight;
            *lock_or_recover(&self.cached_llama_bin) =
                llama::find_llama_server_binary(&self.data_root);
            true
        } else {
            false
        }
    }

    pub(super) fn commit_settings_locked(
        &self,
        mut new_settings: AppSettings,
    ) -> Result<(), String> {
        let prev_lang = lock_or_recover(&self.settings).ui_language.clone();
        if (!prev_lang.eq_ignore_ascii_case(&new_settings.ui_language)
            && ai::is_untouched_default_templates(&new_settings.ai.templates))
            || new_settings.ai.templates.is_empty()
        {
            new_settings.ai.templates =
                ai::default_ai_templates_for_lang(&new_settings.ui_language);
        }
        crate::settings_store::sync_diarization_legacy_fields(&mut new_settings);

        let path = self.data_root.join(SETTINGS_FILE);
        save_settings_atomic(&self.data_root, &new_settings)?;
        *lock_or_recover(&self.settings_fingerprint) = read_file_fingerprint(&path);
        let preflight = self.assets.run_preflight(
            new_settings.asr_engine,
            new_settings.backend,
            new_settings.custom_binary_path.as_deref(),
            new_settings.custom_sherpa_path.as_deref(),
        );
        *lock_or_recover(&self.cached_llama_bin) = llama::find_llama_server_binary(&self.data_root);
        self.universal_manager
            .set_unload_timeout_secs(new_settings.model_unload_timeout_secs);
        *lock_or_recover(&self.settings) = new_settings;
        *lock_or_recover(&self.cached_preflight) = preflight;
        Ok(())
    }

    pub(super) fn mutate_settings<F>(&self, mutate: F) -> Result<DesktopViewState, String>
    where
        F: FnOnce(&mut AppSettings),
    {
        {
            let _write_guard = lock_or_recover(&self.settings_write_lock);
            let _file_lock = crate::storage_io::acquire_settings_file_lock(&self.data_root)?;
            self.sync_external_settings_if_changed();
            let mut next = lock_or_recover(&self.settings).clone();
            mutate(&mut next);
            self.commit_settings_locked(next)?;
        }
        Ok(self.emit_current())
    }

    pub fn update_settings(&self, new_settings: AppSettings) -> Result<DesktopViewState, String> {
        {
            let _write_guard = lock_or_recover(&self.settings_write_lock);
            let _file_lock = crate::storage_io::acquire_settings_file_lock(&self.data_root)?;
            self.commit_settings_locked(new_settings)?;
        }
        Ok(self.emit_current())
    }

    /// Applies `settings.retention_days` by deleting recordings older than the configured cutoff.
    pub fn apply_retention_policy(&self) {
        let Some(days) = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retention_days
        else {
            return;
        };
        if days == 0 {
            return;
        }
        let cutoff_ms = now_unix_ms().saturating_sub(i64::from(days) * 86_400_000);
        let expired: Vec<String> = {
            let conn = self.db.lock().unwrap_or_else(PoisonError::into_inner);
            let Ok(mut stmt) = conn.prepare("SELECT id FROM recordings WHERE created_at_ms < ?1")
            else {
                return;
            };
            let Ok(rows) = stmt.query_map(params![cutoff_ms], |row| row.get::<_, String>(0)) else {
                return;
            };
            rows.filter_map(Result::ok).collect()
        };
        for id in expired {
            let _ = self.delete_recording(id);
        }
    }
}
