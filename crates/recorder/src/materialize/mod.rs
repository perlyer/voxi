//! Canonical dual-track FLAC materialization.
//!
//! Consumes a verified [`SealedConversation`] and produces one canonical
//! application input directory containing `microphone.flac`, `system.flac`,
//! and a canonical source manifest with byte sizes, SHA-256 values, sample
//! rate, channel count, frame count, and duration in milliseconds.
//!
//! The materializer never shells out and never invokes FFmpeg: segments are
//! decoded with the workspace-pinned `claxon` and re-encoded with the
//! workspace-pinned `flacenc`. Segments are decoded and re-encoded one at a
//! time (each recorder segment is itself bounded in length), and re-encoded
//! output is streamed straight to disk one FLAC frame at a time, so
//! materializing an arbitrarily long recording never requires holding the
//! whole recording -- decoded or re-encoded -- in memory at once. Only the
//! fixed-size `STREAMINFO` header (34 bytes) is ever rewritten in place,
//! once, after every frame has already been flushed to disk.
//!
//! Publication follows a same-parent candidate directory: every output file
//! is written and file-synced inside a temporary candidate directory next to
//! the final destination, the candidate directory itself is synced, and only
//! then is it atomically renamed into place, followed by a sync of the parent
//! directory. A prior, verifiable completed materialization for the same
//! conversation is reused idempotently instead of being redone.

mod flac_encode;
mod fs_verify;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use voxi_domain::{ArtifactV1, ConversationId, TrackRole};
use voxi_storage::{sync_directory, sync_file};

use self::{
    flac_encode::encode_role,
    fs_verify::{
        build_role_plan, check_output_not_aliasing_source, create_candidate_dir,
        create_private_file, is_real_dir, open_no_follow, ordered_segments_by_role,
        reopen_verified_artifact, to_hex, verify_identity, verify_regular_file,
        verify_segments_unchanged, RolePlan,
    },
};
use crate::SealedConversation;

const MANIFEST_FILE_NAME: &str = "manifest.json";

/// One canonical output track produced by materialization.
#[derive(Clone, Eq, PartialEq)]
pub struct MaterializedArtifact {
    pub relative_path: &'static str,
    pub bytes: u64,
    pub sha256: [u8; 32],
    pub frames: u64,
    pub sample_rate: u32,
    pub channels: u32,
}

/// The canonical materialized dual-track result for one conversation.
#[derive(Clone, Eq, PartialEq)]
pub struct MaterializedDualTrack {
    pub conversation_id: ConversationId,
    pub root: PathBuf,
    pub microphone: MaterializedArtifact,
    pub system: MaterializedArtifact,
    pub duration_ms: u64,
}

/// Failure reasons for materialization.
///
/// Every variant is intentionally fieldless: no path, hash, or transcript
/// content is ever carried inside this error, so both [`std::fmt::Debug`]
/// (derived) and [`std::fmt::Display`] (below) are constant, privacy-safe
/// strings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MaterializeError {
    Io,
    MissingTrack,
    ForeignArtifact,
    DuplicateArtifact,
    ManifestGap,
    InconsistentFormat,
    SymlinkRejected,
    HardlinkRejected,
    NotRegularFile,
    SourceMutated,
    ZeroDuration,
    Overflow,
    OutputAliasesSource,
    OutputCollision,
    CandidateCleanupFailed,
    Decode,
    Encode,
}

impl std::fmt::Display for MaterializeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Io => "materialization failed: I/O error",
            Self::MissingTrack => "materialization failed: a required track is missing",
            Self::ForeignArtifact => "materialization failed: unexpected source artifact",
            Self::DuplicateArtifact => "materialization failed: duplicate source segment",
            Self::ManifestGap => "materialization failed: source segment sequence has a gap",
            Self::InconsistentFormat => "materialization failed: inconsistent audio format",
            Self::SymlinkRejected => "materialization failed: source is a symlink",
            Self::HardlinkRejected => "materialization failed: source is hard-linked",
            Self::NotRegularFile => "materialization failed: source is not a regular file",
            Self::SourceMutated => "materialization failed: verified source audio changed",
            Self::ZeroDuration => "materialization failed: zero duration",
            Self::Overflow => "materialization failed: arithmetic overflow",
            Self::OutputAliasesSource => "materialization failed: output aliases source",
            Self::OutputCollision => "materialization failed: output already exists and differs",
            Self::CandidateCleanupFailed => "materialization failed: candidate cleanup failed",
            Self::Decode => "materialization failed: audio decode error",
            Self::Encode => "materialization failed: audio encode error",
        })
    }
}

impl std::error::Error for MaterializeError {}

/// Materializes a verified sealed dual-track recording into one canonical,
/// immutable output directory under `output_parent`.
pub fn materialize_dual_track(
    sealed: &SealedConversation,
    output_parent: &Path,
) -> Result<MaterializedDualTrack, MaterializeError> {
    check_output_not_aliasing_source(output_parent, &sealed.root)?;

    let final_dir = output_parent.join(sealed.conversation_id.to_string());
    match fs::symlink_metadata(&final_dir) {
        Ok(meta) => {
            if !is_real_dir(&meta) {
                return Err(MaterializeError::OutputCollision);
            }
            return reuse_existing(&final_dir, sealed.conversation_id);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(MaterializeError::Io),
    }

    let by_role = ordered_segments_by_role(&sealed.manifest)?;
    let artifacts_by_path: HashMap<&str, &ArtifactV1> = sealed
        .manifest
        .artifacts
        .iter()
        .map(|artifact| (artifact.relative_path.as_str(), artifact))
        .collect();

    let microphone_plan = build_role_plan(
        &sealed.root,
        &by_role,
        &artifacts_by_path,
        TrackRole::Microphone,
    )?;
    let system_plan = build_role_plan(
        &sealed.root,
        &by_role,
        &artifacts_by_path,
        TrackRole::System,
    )?;

    if microphone_plan.frames == 0 || system_plan.frames == 0 {
        return Err(MaterializeError::ZeroDuration);
    }

    let candidate_dir = create_candidate_dir(output_parent, sealed.conversation_id)?;

    match materialize_into_candidate(
        &sealed.root,
        &candidate_dir,
        sealed.conversation_id,
        &microphone_plan,
        &system_plan,
    ) {
        Ok((microphone, system, duration_ms)) => match fs::rename(&candidate_dir, &final_dir) {
            Ok(()) => {
                sync_directory(output_parent).map_err(|_| MaterializeError::Io)?;
                Ok(MaterializedDualTrack {
                    conversation_id: sealed.conversation_id,
                    root: final_dir,
                    microphone,
                    system,
                    duration_ms,
                })
            }
            Err(_) => Err(finish_with_cleanup(
                &candidate_dir,
                MaterializeError::OutputCollision,
            )),
        },
        Err(error) => Err(finish_with_cleanup(&candidate_dir, error)),
    }
}

fn finish_with_cleanup(candidate_dir: &Path, error: MaterializeError) -> MaterializeError {
    match fs::remove_dir_all(candidate_dir) {
        Ok(()) => error,
        Err(_) => MaterializeError::CandidateCleanupFailed,
    }
}

fn materialize_into_candidate(
    root: &Path,
    candidate_dir: &Path,
    conversation_id: ConversationId,
    microphone_plan: &RolePlan,
    system_plan: &RolePlan,
) -> Result<(MaterializedArtifact, MaterializedArtifact, u64), MaterializeError> {
    // The tracks share nothing, so the system track is decoded and encoded
    // while the microphone track is; decoding is serial within a track.
    let (microphone, system) = std::thread::scope(|scope| {
        let system = scope.spawn(|| {
            encode_role(
                root,
                &system_plan.paths,
                &system_plan.records,
                &system_plan.format,
                system_plan.frames,
                &candidate_dir.join("system.flac"),
                "system.flac",
            )
        });
        let microphone = encode_role(
            root,
            &microphone_plan.paths,
            &microphone_plan.records,
            &microphone_plan.format,
            microphone_plan.frames,
            &candidate_dir.join("microphone.flac"),
            "microphone.flac",
        );
        let system = system.join().map_err(|_| MaterializeError::Encode);
        (microphone, system)
    });
    let microphone = microphone?;
    let system = system??;

    // Second hash pass: reject any source mutation that happened while we
    // were busy decoding and re-encoding.
    verify_segments_unchanged(root, &microphone_plan.paths, &microphone_plan.records)?;
    verify_segments_unchanged(root, &system_plan.paths, &system_plan.records)?;

    if microphone.frames == 0 || system.frames == 0 {
        return Err(MaterializeError::ZeroDuration);
    }
    let mic_ms = duration_ms_from_frames(microphone.frames, microphone.sample_rate)?;
    let sys_ms = duration_ms_from_frames(system.frames, system.sample_rate)?;
    let duration_ms = mic_ms.max(sys_ms).max(1);

    write_canonical_manifest(
        candidate_dir,
        conversation_id,
        &microphone,
        &system,
        duration_ms,
    )?;
    sync_directory(candidate_dir).map_err(|_| MaterializeError::Io)?;

    Ok((microphone, system, duration_ms))
}

fn duration_ms_from_frames(frames: u64, sample_rate: u32) -> Result<u64, MaterializeError> {
    if sample_rate == 0 {
        return Err(MaterializeError::InconsistentFormat);
    }
    let scaled = u128::from(frames)
        .checked_mul(1000)
        .ok_or(MaterializeError::Overflow)?;
    let rounded = scaled
        .checked_add(u128::from(sample_rate) / 2)
        .ok_or(MaterializeError::Overflow)?;
    let ms = rounded / u128::from(sample_rate);
    u64::try_from(ms).map_err(|_| MaterializeError::Overflow)
}

#[derive(Serialize, Deserialize)]
struct CanonicalManifestV1 {
    schema_version: u32,
    conversation_id: ConversationId,
    duration_ms: u64,
    microphone: CanonicalArtifactV1,
    system: CanonicalArtifactV1,
}

#[derive(Serialize, Deserialize)]
pub(super) struct CanonicalArtifactV1 {
    relative_path: String,
    bytes: u64,
    sha256: String,
    frames: u64,
    sample_rate: u32,
    channels: u32,
}

impl From<&MaterializedArtifact> for CanonicalArtifactV1 {
    fn from(artifact: &MaterializedArtifact) -> Self {
        Self {
            relative_path: artifact.relative_path.to_string(),
            bytes: artifact.bytes,
            sha256: to_hex(&artifact.sha256),
            frames: artifact.frames,
            sample_rate: artifact.sample_rate,
            channels: artifact.channels,
        }
    }
}

fn write_canonical_manifest(
    candidate_dir: &Path,
    conversation_id: ConversationId,
    microphone: &MaterializedArtifact,
    system: &MaterializedArtifact,
    duration_ms: u64,
) -> Result<(), MaterializeError> {
    let manifest = CanonicalManifestV1 {
        schema_version: 1,
        conversation_id,
        duration_ms,
        microphone: microphone.into(),
        system: system.into(),
    };
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|_| MaterializeError::Encode)?;
    let path = candidate_dir.join(MANIFEST_FILE_NAME);
    create_private_file(&path)
        .and_then(|mut file| file.write_all(&bytes))
        .map_err(|_| MaterializeError::Io)?;
    sync_file(&path).map_err(|_| MaterializeError::Io)
}

fn reuse_existing(
    final_dir: &Path,
    conversation_id: ConversationId,
) -> Result<MaterializedDualTrack, MaterializeError> {
    let dir_meta =
        fs::symlink_metadata(final_dir).map_err(|_| MaterializeError::OutputCollision)?;
    if !is_real_dir(&dir_meta) {
        return Err(MaterializeError::OutputCollision);
    }
    let manifest_path = final_dir.join(MANIFEST_FILE_NAME);
    let manifest_meta =
        verify_regular_file(&manifest_path).map_err(|_| MaterializeError::OutputCollision)?;
    let mut manifest_file =
        open_no_follow(&manifest_path).map_err(|_| MaterializeError::OutputCollision)?;
    verify_identity(&manifest_file, &manifest_meta)
        .map_err(|_| MaterializeError::OutputCollision)?;
    let mut bytes = Vec::with_capacity(usize::try_from(manifest_meta.len).unwrap_or(0));
    manifest_file
        .read_to_end(&mut bytes)
        .map_err(|_| MaterializeError::OutputCollision)?;
    verify_identity(&manifest_file, &manifest_meta)
        .map_err(|_| MaterializeError::OutputCollision)?;
    if bytes.len() as u64 != manifest_meta.len {
        return Err(MaterializeError::OutputCollision);
    }
    let manifest: CanonicalManifestV1 =
        serde_json::from_slice(&bytes).map_err(|_| MaterializeError::OutputCollision)?;
    if manifest.schema_version != 1 || manifest.conversation_id != conversation_id {
        return Err(MaterializeError::OutputCollision);
    }
    if manifest.duration_ms == 0 {
        return Err(MaterializeError::OutputCollision);
    }
    let microphone = reopen_verified_artifact(final_dir, &manifest.microphone, "microphone.flac")?;
    let system = reopen_verified_artifact(final_dir, &manifest.system, "system.flac")?;
    Ok(MaterializedDualTrack {
        conversation_id,
        root: final_dir.to_path_buf(),
        microphone,
        system,
        duration_ms: manifest.duration_ms,
    })
}
