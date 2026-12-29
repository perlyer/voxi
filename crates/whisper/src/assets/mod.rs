mod catalog;
mod diarization_catalog;
mod discovery;
mod download;
#[cfg(test)]
mod tests;

use std::{
    env, fs, io,
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

pub use crate::types::{
    AsrEngine, AssetError, BackendMode, DiarizationModelKind, DiarizationModelSpec,
    DiarizationProvider, DiarizationScope, DownloadProgress, ModelFileSpec, ModelId, ModelSpec,
    PreflightIssue, PreflightReport, SherpaEngineAsset, WindowsEngineKind,
};
pub use catalog::sherpa_engine_asset;
pub use diarization_catalog::{find_diarization_model, DIARIZATION_MODELS};
pub use discovery::path_size_bytes;
pub use download::{extract_tar_bz2_safely, extract_zip_safely};

use self::{
    discovery::{
        collect_part_files, find_file_recursive, find_in_path_or_standard_dirs, is_executable,
        missing_server_hint, missing_sherpa_hint, probe_server_help, probe_sherpa_help,
        server_binary_name, sherpa_binary_name,
    },
    download::{download_file_with_optional_sha256, download_verified_file},
};

#[derive(Clone, Debug)]
pub struct WhisperAssets {
    root: PathBuf,
}

impl WhisperAssets {
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn models_dir(&self) -> PathBuf {
        self.root.join("models")
    }

    pub fn managed_whisper_engine_dir(&self) -> PathBuf {
        self.root.join("engine")
    }

    pub fn managed_sherpa_engine_dir(&self) -> PathBuf {
        self.root.join("sherpa")
    }

    pub fn diarization_dir(&self) -> PathBuf {
        self.root.join("diarization")
    }

    pub fn diarization_model_path(&self, model_id: &str) -> Option<PathBuf> {
        let spec = find_diarization_model(model_id)?;
        let slot = self.diarization_dir().join(spec.id);
        if spec.is_archive {
            find_file_recursive(&slot, "model.onnx")
                .or_else(|| find_file_recursive(&slot, "model.int8.onnx"))
                .or(Some(slot))
        } else {
            Some(slot.join(spec.file_name))
        }
    }

    pub fn has_diarization_model(&self, model_id: &str) -> bool {
        let Some(spec) = find_diarization_model(model_id) else {
            return false;
        };
        let slot = self.diarization_dir().join(spec.id);
        if spec.is_archive {
            find_file_recursive(&slot, "model.onnx").is_some()
                || find_file_recursive(&slot, "model.int8.onnx").is_some()
        } else {
            fs::metadata(slot.join(spec.file_name)).is_ok_and(|m| m.is_file() && m.len() > 0)
        }
    }

    pub fn installed_diarization_models(&self) -> Vec<String> {
        DIARIZATION_MODELS
            .iter()
            .filter(|m| self.has_diarization_model(m.id))
            .map(|m| m.id.to_owned())
            .collect()
    }

    pub fn diarization_model_size_bytes(&self, model_id: &str) -> u64 {
        let Some(spec) = find_diarization_model(model_id) else {
            return 0;
        };
        let slot = self.diarization_dir().join(spec.id);
        if !slot.exists() {
            return 0;
        }
        path_size_bytes(&slot)
    }

    pub fn remove_diarization_model(&self, model_id: &str) -> io::Result<()> {
        let Some(spec) = find_diarization_model(model_id) else {
            return Ok(());
        };
        let slot = self.diarization_dir().join(spec.id);
        if slot.exists() {
            fs::remove_dir_all(slot)?;
        }
        Ok(())
    }

    pub fn find_sherpa_diarizer_binary(&self, custom_dir: Option<&Path>) -> Option<PathBuf> {
        let bin_name = if cfg!(windows) {
            "sherpa-onnx-offline-speaker-diarization.exe"
        } else {
            "sherpa-onnx-offline-speaker-diarization"
        };
        if let Some(dir) = custom_dir {
            let direct = dir.join(bin_name);
            if is_executable(&direct) {
                return Some(direct);
            }
        }
        if let Some(found) = find_file_recursive(&self.managed_sherpa_engine_dir(), bin_name) {
            if is_executable(&found) {
                return Some(found);
            }
        }
        find_in_path_or_standard_dirs(bin_name)
    }

    pub async fn download_diarization_model<F>(
        &self,
        model_id: &str,
        cancel: Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<PathBuf, AssetError>
    where
        F: FnMut(DownloadProgress),
    {
        let spec = find_diarization_model(model_id).ok_or_else(|| {
            AssetError::Archive(format!("unknown diarization model id: {model_id}"))
        })?;
        let target_dir = self.diarization_dir().join(spec.id);
        let staging_dir = self
            .diarization_dir()
            .join(format!("{}.downloading", spec.id));
        let _ = fs::remove_dir_all(&staging_dir);
        fs::create_dir_all(&staging_dir)?;

        let download_path = staging_dir.join(spec.file_name);
        let res = download_file_with_optional_sha256(
            spec.url,
            &download_path,
            spec.sha256,
            spec.display_name,
            cancel,
            &mut on_progress,
        )
        .await;
        if let Err(err) = res {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(err);
        }

        if spec.is_archive {
            let extract_archive = download_path.clone();
            let extract_dest = staging_dir.clone();
            let extract_res = tokio::task::spawn_blocking(move || {
                extract_tar_bz2_safely(&extract_archive, &extract_dest)
            })
            .await
            .map_err(|e| AssetError::Archive(e.to_string()))?;
            if let Err(err) = extract_res {
                let _ = fs::remove_dir_all(&staging_dir);
                return Err(err);
            }
            let _ = fs::remove_file(&download_path);
            if find_file_recursive(&staging_dir, "model.onnx").is_none()
                && find_file_recursive(&staging_dir, "model.int8.onnx").is_none()
            {
                let _ = fs::remove_dir_all(&staging_dir);
                return Err(AssetError::Archive(
                    "diarization model.onnx not found in archive".to_owned(),
                ));
            }
        }

        if target_dir.exists() {
            fs::remove_dir_all(&target_dir)?;
        }
        fs::rename(&staging_dir, &target_dir)?;
        self.diarization_model_path(spec.id).ok_or_else(|| {
            AssetError::Archive("failed to resolve downloaded diarization model".to_owned())
        })
    }

    pub fn model_path(&self, model: ModelId) -> PathBuf {
        self.models_dir().join(model.spec().file_name)
    }

    pub fn has_model(&self, model: ModelId) -> bool {
        let base = self.model_path(model);
        match model.engine() {
            AsrEngine::Whisper | AsrEngine::Universal => {
                fs::metadata(&base).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
            }
            AsrEngine::GigaAm => model.files().iter().all(|file| {
                fs::metadata(base.join(file.file_name))
                    .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
            }),
        }
    }

    pub fn model_size_bytes(&self, model: ModelId) -> u64 {
        let path = self.model_path(model);
        if !path.exists() {
            return 0;
        }
        path_size_bytes(&path)
    }

    pub fn remove_model(&self, model: ModelId) -> io::Result<()> {
        let path = self.model_path(model);
        match model.engine() {
            AsrEngine::Whisper | AsrEngine::Universal => {
                if path.exists() {
                    fs::remove_file(&path)?;
                }
                let part = path.with_extension("part");
                if part.exists() {
                    let _ = fs::remove_file(&part);
                }
            }
            AsrEngine::GigaAm => {
                if path.exists() {
                    fs::remove_dir_all(&path)?;
                }
            }
        }
        Ok(())
    }

    pub fn remove_managed_whisper_engine(&self) -> io::Result<()> {
        let dir = self.managed_whisper_engine_dir();
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn remove_managed_sherpa_engine(&self) -> io::Result<()> {
        let dir = self.managed_sherpa_engine_dir();
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn part_files_size_bytes(&self) -> u64 {
        collect_part_files(&self.root)
            .into_iter()
            .map(|p| path_size_bytes(&p))
            .sum()
    }

    pub fn remove_part_files(&self) -> io::Result<()> {
        for path in collect_part_files(&self.root) {
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_dir() && !meta.file_type().is_symlink() {
                fs::remove_dir_all(&path)?;
            } else {
                fs::remove_file(&path)?;
            }
        }
        Ok(())
    }

    pub fn installed_models(&self) -> Vec<ModelId> {
        ModelId::ALL
            .into_iter()
            .filter(|&m| self.has_model(m))
            .collect()
    }

    pub fn find_server_binary(
        &self,
        backend: BackendMode,
        custom_path: Option<&str>,
    ) -> Option<PathBuf> {
        if let Some(custom) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
            let candidate = PathBuf::from(custom);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }

        let binary_name = server_binary_name();

        if cfg!(windows) {
            let order = match backend {
                BackendMode::Cuda => vec!["cuda", "cpu"],
                BackendMode::Cpu => vec!["cpu"],
                _ => vec!["cuda", "cpu"],
            };
            for sub in order {
                if let Some(found) =
                    find_file_recursive(&self.root.join("engine").join(sub), binary_name)
                {
                    if is_executable(&found) {
                        return Some(found);
                    }
                }
            }
        } else {
            let local_dirs = [
                self.root.join("engine").join("metal"),
                self.root.join("engine").join("bin"),
                self.root.join("engine"),
            ];
            for dir in local_dirs {
                let candidate = dir.join(binary_name);
                if is_executable(&candidate) {
                    return Some(candidate);
                }
            }
        }

        find_in_path_or_standard_dirs(binary_name)
    }

    pub fn find_sherpa_binary(&self, custom_path: Option<&str>) -> Option<PathBuf> {
        if let Some(custom) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
            let candidate = PathBuf::from(custom);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }

        let binary_name = sherpa_binary_name();
        if let Some(found) = find_file_recursive(&self.managed_sherpa_engine_dir(), binary_name) {
            if is_executable(&found) {
                return Some(found);
            }
        }

        find_in_path_or_standard_dirs(binary_name)
    }

    pub fn run_preflight(
        &self,
        engine: AsrEngine,
        backend: BackendMode,
        custom_whisper_path: Option<&str>,
        custom_sherpa_path: Option<&str>,
    ) -> PreflightReport {
        let mut issues = Vec::new();

        if engine == AsrEngine::Whisper && TcpListener::bind("127.0.0.1:0").is_err() {
            issues.push(PreflightIssue {
                id: "loopback_port".to_owned(),
                fatal: true,
                message: "Cannot bind local loopback port on 127.0.0.1. Check firewall or security software."
                    .to_owned(),
            });
        }

        #[cfg(windows)]
        {
            let sys32 = env::var_os("SystemRoot")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
                .join("System32");
            let missing_vc = ["vcruntime140.dll", "msvcp140.dll", "vcomp140.dll"]
                .into_iter()
                .filter(|dll| !sys32.join(dll).exists())
                .collect::<Vec<_>>();
            if !missing_vc.is_empty() {
                issues.push(PreflightIssue {
                    id: "vcredist".to_owned(),
                    fatal: false,
                    message: format!(
                        "Microsoft Visual C++ Redistributable 2015-2022 (x64) appears missing ({}).",
                        missing_vc.join(", ")
                    ),
                });
            }
        }

        let whisper_path = self.find_server_binary(backend, custom_whisper_path);
        let sherpa_path = self.find_sherpa_binary(custom_sherpa_path);
        let can_auto_download_sherpa = sherpa_engine_asset().is_some();

        let active_path = match engine {
            AsrEngine::Universal => Some(PathBuf::from("built-in:transcribe-cpp")),
            AsrEngine::Whisper => {
                match &whisper_path {
                    None => issues.push(PreflightIssue {
                        id: "missing_server".to_owned(),
                        fatal: true,
                        message: missing_server_hint().to_owned(),
                    }),
                    Some(path) => {
                        if let Err(reason) = probe_server_help(path) {
                            issues.push(PreflightIssue {
                                id: "server_probe_failed".to_owned(),
                                fatal: true,
                                message: format!("whisper-server failed startup probe: {reason}"),
                            });
                        }
                    }
                }
                whisper_path.clone()
            }
            AsrEngine::GigaAm => {
                match &sherpa_path {
                    None => issues.push(PreflightIssue {
                        id: "missing_sherpa".to_owned(),
                        fatal: true,
                        message: missing_sherpa_hint().to_owned(),
                    }),
                    Some(path) => {
                        if let Err(reason) = probe_sherpa_help(path) {
                            issues.push(PreflightIssue {
                                id: "sherpa_probe_failed".to_owned(),
                                fatal: true,
                                message: format!(
                                    "sherpa-onnx-offline failed startup probe: {reason}"
                                ),
                            });
                        }
                    }
                }
                sherpa_path.clone()
            }
        };

        PreflightReport {
            platform: env::consts::OS.to_owned(),
            server_path: active_path.map(|p| p.display().to_string()),
            can_auto_download_engine: match engine {
                AsrEngine::Universal => false,
                AsrEngine::Whisper => cfg!(windows),
                AsrEngine::GigaAm => can_auto_download_sherpa,
            },
            whisper_path: whisper_path.map(|p| p.display().to_string()),
            sherpa_path: sherpa_path.map(|p| p.display().to_string()),
            can_auto_download_sherpa,
            issues,
        }
    }

    pub async fn download_model<F>(
        &self,
        model: ModelId,
        cancel: Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<PathBuf, AssetError>
    where
        F: FnMut(DownloadProgress),
    {
        fs::create_dir_all(self.models_dir())?;
        let spec = model.spec();
        let target = self.model_path(model);
        let files = model.files();
        let total_expected: u64 = files.iter().map(|f| f.size_bytes).sum();

        match model.engine() {
            AsrEngine::Whisper | AsrEngine::Universal => {
                let file = &files[0];
                download_verified_file(
                    file.url,
                    &target,
                    file.sha256,
                    spec.display_name,
                    cancel,
                    &mut on_progress,
                )
                .await?;
            }
            AsrEngine::GigaAm => {
                let staging = self
                    .models_dir()
                    .join(format!("{}.downloading", spec.file_name));
                if staging.exists() {
                    let _ = fs::remove_dir_all(&staging);
                }
                fs::create_dir_all(&staging)?;

                let mut completed_bytes = 0_u64;
                for file in files {
                    let file_target = staging.join(file.file_name);
                    let item_name = spec.display_name.to_owned();
                    let base_offset = completed_bytes;
                    let res = download_verified_file(
                        file.url,
                        &file_target,
                        file.sha256,
                        &item_name,
                        Arc::clone(&cancel),
                        &mut |prog| {
                            let file_total = if prog.total_bytes > 0 {
                                prog.total_bytes
                            } else {
                                file.size_bytes
                            };
                            on_progress(DownloadProgress {
                                item: item_name.clone(),
                                received_bytes: base_offset + prog.received_bytes,
                                total_bytes: total_expected.max(base_offset + file_total),
                            });
                        },
                    )
                    .await;
                    if let Err(err) = res {
                        let _ = fs::remove_dir_all(&staging);
                        return Err(err);
                    }
                    completed_bytes += fs::metadata(&file_target)
                        .map(|m| m.len())
                        .unwrap_or(file.size_bytes);
                }

                if target.exists() {
                    fs::remove_dir_all(&target)?;
                }
                fs::rename(&staging, &target)?;
            }
        }
        Ok(target)
    }

    pub async fn download_windows_engine<F>(
        &self,
        kind: WindowsEngineKind,
        cancel: Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<PathBuf, AssetError>
    where
        F: FnMut(DownloadProgress),
    {
        let (file_name, expected_sha, _) = kind.asset_info();
        let sub = match kind {
            WindowsEngineKind::Cpu => "cpu",
            WindowsEngineKind::Cuda => "cuda",
        };
        let engine_root = self.root.join("engine").join(sub);
        fs::create_dir_all(&engine_root)?;
        let archive_path = self.root.join("engine").join(file_name);
        let url = kind.download_url();
        download_verified_file(
            &url,
            &archive_path,
            expected_sha,
            file_name,
            cancel,
            &mut on_progress,
        )
        .await?;
        let extract_archive = archive_path.clone();
        let extract_dest = engine_root.clone();
        let extract_res = tokio::task::spawn_blocking(move || {
            let res = extract_zip_safely(&extract_archive, &extract_dest);
            let _ = fs::remove_file(&extract_archive);
            res
        })
        .await
        .map_err(|e| AssetError::Archive(e.to_string()))?;
        extract_res?;
        find_file_recursive(&engine_root, server_binary_name()).ok_or_else(|| {
            AssetError::Archive("whisper-server binary not found in archive".to_owned())
        })
    }

    pub async fn download_sherpa_engine<F>(
        &self,
        cancel: Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<PathBuf, AssetError>
    where
        F: FnMut(DownloadProgress),
    {
        let asset = sherpa_engine_asset().ok_or_else(|| {
            AssetError::Archive(
                "sherpa-onnx prebuilt archive is unavailable for this OS".to_owned(),
            )
        })?;
        let sherpa_root = self.managed_sherpa_engine_dir();
        let staging_dir = sherpa_root.with_file_name("sherpa.downloading");
        let _ = fs::remove_dir_all(&staging_dir);
        fs::create_dir_all(&staging_dir)?;
        let archive_path = staging_dir.join(asset.file_name);
        let url = asset.download_url();
        let res = download_verified_file(
            &url,
            &archive_path,
            asset.sha256,
            "sherpa-onnx (GigaAM)",
            cancel,
            &mut on_progress,
        )
        .await;
        if let Err(err) = res {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(err);
        }
        let extract_archive = archive_path.clone();
        let extract_dest = staging_dir.clone();
        let extract_res = tokio::task::spawn_blocking(move || {
            extract_tar_bz2_safely(&extract_archive, &extract_dest)
        })
        .await
        .map_err(|e| AssetError::Archive(e.to_string()))?;
        if let Err(err) = extract_res {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(err);
        }
        let _ = fs::remove_file(&archive_path);
        if find_file_recursive(&staging_dir, sherpa_binary_name()).is_none() {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(AssetError::Archive(
                "sherpa-onnx-offline binary not found in archive".to_owned(),
            ));
        }
        if sherpa_root.exists() {
            fs::remove_dir_all(&sherpa_root)?;
        }
        fs::rename(&staging_dir, &sherpa_root)?;
        find_file_recursive(&sherpa_root, sherpa_binary_name()).ok_or_else(|| {
            AssetError::Archive("sherpa-onnx-offline binary not found in archive".to_owned())
        })
    }
}
