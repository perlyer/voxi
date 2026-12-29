use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc, PoisonError},
    time::Duration,
};

use sha2::{Digest, Sha256};
use voxi_whisper::{BackendMode, DownloadProgress, ModelId, WindowsEngineKind};

use super::{types::*, *};
use crate::{
    ai::{AiProvider, AiSettings},
    llama::{self},
    platform,
};

impl AppBackend {
    pub(super) fn ensure_managed_llama_running(
        &self,
        ai_cfg: &mut AiSettings,
        backend: BackendMode,
    ) -> Result<(), String> {
        if ai_cfg.provider != AiProvider::Local {
            return Ok(());
        }
        let Some(raw_gguf) = ai_cfg
            .managed_gguf_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(());
        };
        let gguf_path = Path::new(raw_gguf);
        if let Some(live_url) = self.llama_manager.running_base_url_for(gguf_path) {
            ai_cfg.base_url = live_url;
            return Ok(());
        }
        let bin = llama::find_llama_server_binary(&self.data_root).ok_or_else(|| {
            "llama-server binary not found (install via Homebrew or configure Ollama/LM Studio)"
                .to_owned()
        })?;
        *self
            .cached_llama_bin
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(bin.clone());
        let url =
            self.llama_manager
                .start_with_data_root(&self.data_root, &bin, gguf_path, backend)?;
        ai_cfg.base_url = url;
        Ok(())
    }

    pub fn start_llama_server(&self, model_path: String) -> Result<DesktopViewState, String> {
        let trimmed = model_path.trim().to_owned();
        if trimmed.is_empty() {
            return Err("Choose a .gguf model file first".to_owned());
        }
        let server_path = llama::find_llama_server_binary(&self.data_root).ok_or_else(|| {
            "llama-server binary not found (install via Homebrew: brew install llama.cpp)"
                .to_owned()
        })?;
        *self
            .cached_llama_bin
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(server_path.clone());
        let backend_mode = self
            .settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .backend;
        let base_url = self.llama_manager.start_with_data_root(
            &self.data_root,
            &server_path,
            Path::new(&trimmed),
            backend_mode,
        )?;
        let model_name = Path::new(&trimmed)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("local-gguf")
            .to_owned();

        self.mutate_settings(|s| {
            s.ai.provider = AiProvider::Local;
            s.ai.base_url = base_url.clone();
            s.ai.model = model_name.clone();
            s.ai.managed_gguf_path = Some(trimmed.clone());
        })
    }

    pub fn stop_llama_server(&self) -> DesktopViewState {
        self.llama_manager.stop();
        self.emit_current()
    }

    pub fn download_llama_model(self: &Arc<Self>, model_id: String) -> Result<(), String> {
        let spec = llama::LLAMA_CATALOG
            .iter()
            .find(|m| m.id == model_id)
            .ok_or_else(|| format!("Unknown GGUF model id: {model_id}"))?;

        let _slot = self.claim_download_slot(spec.name.to_owned(), spec.size_mb * 1024 * 1024)?;
        self.emit_current();

        let data_root = self.data_root.clone();
        let cancel = Arc::clone(&self.download_cancel);
        let this = Arc::clone(self);
        let res = llama::download_gguf_model(&data_root, &model_id, &cancel, |rx, total| {
            *lock_or_recover(&this.download_progress) = Some(DownloadProgress {
                item: spec.name.to_owned(),
                received_bytes: rx,
                total_bytes: total,
            });
            this.emit_current();
        });
        drop(_slot);
        match res {
            Ok(path) => {
                let path_str = path.to_string_lossy().into_owned();
                let _ = self.mutate_settings(|s| {
                    s.ai.managed_gguf_path = Some(path_str.clone());
                });
                Ok(())
            }
            Err(err) => {
                self.emit_current();
                Err(err)
            }
        }
    }

    pub(super) fn claim_download_slot(
        &self,
        item: String,
        total_bytes: u64,
    ) -> Result<DownloadSlotGuard<'_>, String> {
        let mut slot = lock_or_recover(&self.download_progress);
        if slot.is_some() {
            return Err("A download is already in progress".to_owned());
        }
        self.download_cancel.store(false, Ordering::Release);
        *slot = Some(DownloadProgress {
            item,
            received_bytes: 0,
            total_bytes,
        });
        Ok(DownloadSlotGuard(self))
    }

    pub async fn download_model(
        self: &Arc<Self>,
        model_id: ModelId,
    ) -> Result<DesktopViewState, String> {
        let _slot = self.claim_download_slot(
            model_id.spec().display_name.to_owned(),
            model_id.spec().size_mb * 1024 * 1024,
        )?;
        self.emit_current();

        let this = Arc::clone(self);
        let res = self
            .assets
            .download_model(model_id, Arc::clone(&self.download_cancel), move |prog| {
                *lock_or_recover(&this.download_progress) = Some(prog);
                this.emit_current();
            })
            .await;

        drop(_slot);
        if let Err(err) = res {
            self.emit_current();
            return Err(err.to_string());
        }

        // Automatically switch active engine & model to the newly downloaded one.
        self.mutate_settings(|s| {
            s.asr_engine = model_id.engine();
            s.model_id = model_id;
        })
    }

    pub async fn download_engine(
        self: &Arc<Self>,
        kind: WindowsEngineKind,
    ) -> Result<DesktopViewState, String> {
        let (label, _, size_mb) = kind.asset_info();
        let _slot = self.claim_download_slot(label.to_owned(), size_mb * 1024 * 1024)?;
        self.emit_current();

        let this = Arc::clone(self);
        let res = self
            .assets
            .download_windows_engine(kind, Arc::clone(&self.download_cancel), move |prog| {
                *lock_or_recover(&this.download_progress) = Some(prog);
                this.emit_current();
            })
            .await;

        drop(_slot);
        res.map_err(|e| {
            self.emit_current();
            e.to_string()
        })?;
        Ok(self.refresh_preflight())
    }

    pub async fn download_sherpa_engine(self: &Arc<Self>) -> Result<DesktopViewState, String> {
        let asset = voxi_whisper::assets::sherpa_engine_asset()
            .ok_or_else(|| "sherpa-onnx prebuilt archive is unavailable for this OS".to_owned())?;
        let _slot = self.claim_download_slot(
            "sherpa-onnx (GigaAM)".to_owned(),
            asset.size_mb * 1024 * 1024,
        )?;
        self.emit_current();

        let this = Arc::clone(self);
        let res = self
            .assets
            .download_sherpa_engine(Arc::clone(&self.download_cancel), move |prog| {
                *lock_or_recover(&this.download_progress) = Some(prog);
                this.emit_current();
            })
            .await;

        drop(_slot);
        res.map_err(|e| {
            self.emit_current();
            e.to_string()
        })?;
        Ok(self.refresh_preflight())
    }

    pub async fn download_diarization_model(
        self: &Arc<Self>,
        model_id: String,
    ) -> Result<DesktopViewState, String> {
        let spec = voxi_whisper::find_diarization_model(&model_id)
            .ok_or_else(|| format!("Unknown diarization model: {model_id}"))?;
        let _slot =
            self.claim_download_slot(spec.display_name.to_owned(), spec.size_mb * 1024 * 1024)?;
        self.emit_current();

        let this = Arc::clone(self);
        let res = self
            .assets
            .download_diarization_model(&model_id, Arc::clone(&self.download_cancel), move |prog| {
                *lock_or_recover(&this.download_progress) = Some(prog);
                this.emit_current();
            })
            .await;

        drop(_slot);
        res.map_err(|e| {
            self.emit_current();
            e.to_string()
        })?;
        self.mutate_settings(|s| match spec.kind {
            voxi_whisper::DiarizationModelKind::Segmentation => {
                s.diarization.segmentation_model_id = spec.id.to_owned();
                s.diarization.custom_segmentation_path = None;
            }
            voxi_whisper::DiarizationModelKind::Embedding => {
                s.diarization.embedding_model_id = spec.id.to_owned();
                s.diarization.custom_embedding_path = None;
            }
        })
    }

    pub fn cancel_download(&self) {
        self.download_cancel.store(true, Ordering::Release);
    }

    pub fn download_and_stage_update(
        &self,
        download_url: String,
        asset_name: String,
        sha256_url: Option<String>,
    ) -> Result<PathBuf, String> {
        if lock_or_recover(&self.active_recording).is_some() {
            return Err("Stop recording before updating Voxi".to_owned());
        }
        if lock_or_recover(&self.processing).is_some() {
            return Err("Wait for transcription to finish before updating".to_owned());
        }
        if !platform::is_allowed_release_url(&download_url) {
            return Err("Refusing update download from untrusted host".to_owned());
        }
        let sha256_url = match sha256_url {
            Some(url) if platform::is_allowed_release_url(&url) => url,
            Some(_) => return Err("Refusing checksum download from untrusted host".to_owned()),
            None => {
                return Err("Missing SHA-256 checksum URL for automatic update install".to_owned())
            }
        };
        let safe_file_name = asset_name.trim().to_owned();
        if !platform::is_safe_asset_name(&safe_file_name) {
            return Err("Invalid update asset file name".to_owned());
        }

        let _slot = self.claim_download_slot(format!("Voxi ({safe_file_name})"), 0)?;
        self.emit_current();

        let updates_dir = self.data_root.join("updates");
        let staged_path = updates_dir.join(&safe_file_name);
        let part_path = updates_dir.join(format!("{safe_file_name}.part"));

        let res: Result<PathBuf, String> = (|| {
            fs::create_dir_all(&updates_dir).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(&part_path);
            let _ = fs::remove_file(&staged_path);

            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(600))
                .redirect(platform::release_download_redirect_policy())
                .user_agent(format!("voxi-desktop/{}", env!("CARGO_PKG_VERSION")))
                .build()
                .map_err(|e| format!("Update HTTP client failed: {e}"))?;

            let mut resp = client
                .get(&download_url)
                .send()
                .map_err(|e| format!("Failed to download update: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Update download returned HTTP {}", resp.status()));
            }
            let total_bytes = resp.content_length().unwrap_or(0);
            *self
                .download_progress
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(DownloadProgress {
                item: format!("Voxi ({safe_file_name})"),
                received_bytes: 0,
                total_bytes,
            });
            self.emit_current();

            let mut out = File::create(&part_path).map_err(|e| e.to_string())?;
            let mut hasher = Sha256::new();
            let mut buf = [0_u8; 64 * 1024];
            let mut received: u64 = 0;
            let mut last_emitted: u64 = 0;

            loop {
                if self.download_cancel.load(Ordering::Acquire) {
                    return Err("Update download canceled".to_owned());
                }
                let n = resp
                    .read(&mut buf)
                    .map_err(|e| format!("Failed reading update stream: {e}"))?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                hasher.update(&buf[..n]);
                received += n as u64;
                if received.saturating_sub(last_emitted) >= 256 * 1024 {
                    last_emitted = received;
                    *self
                        .download_progress
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(DownloadProgress {
                        item: format!("Voxi ({safe_file_name})"),
                        received_bytes: received,
                        total_bytes,
                    });
                    self.emit_current();
                }
            }
            out.flush().map_err(|e| e.to_string())?;
            drop(out);

            let sha_resp = client
                .get(&sha256_url)
                .send()
                .map_err(|e| format!("Failed to download SHA-256 checksum: {e}"))?;
            if !sha_resp.status().is_success() {
                return Err(format!(
                    "Checksum download returned HTTP {}",
                    sha_resp.status()
                ));
            }
            let sha_text = sha_resp.text().unwrap_or_default();
            let expected = platform::parse_sha256_text(&sha_text)
                .ok_or_else(|| "Invalid SHA-256 checksum file format".to_owned())?;
            let actual = format!("{:x}", hasher.finalize());
            if actual != expected {
                return Err("SHA-256 verification failed".to_owned());
            }

            fs::rename(&part_path, &staged_path).map_err(|e| e.to_string())?;
            Ok(staged_path)
        })();

        if res.is_err() {
            let _ = fs::remove_file(&part_path);
        }
        drop(_slot);
        self.emit_current();
        res
    }
}
