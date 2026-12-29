use std::{
    collections::{HashMap, HashSet},
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use voxi_domain::{ConversationId, TimestampNs, TrackRole};

use super::{
    fs::{create_private_spool_dir, DurableFs, StdDurableFs, StorageError},
    pcm::{
        encode_flac, open_part, read_staged_pcm, role_name, validate_format, zero_boundary,
        AudioGap, CanonicalPcmBuffer, PartState, PartWriter, SegmentBoundary, PCM_HEADER_LEN,
    },
    SpoolStore,
};
use crate::{
    disk_budget::{DiskBudget, DiskBudgetState, FreeSpaceProvider},
    journal::{encode_commit, CommitRecord},
    seal::{seal, SealedConversation},
};

impl SpoolStore<StdDurableFs> {
    pub fn begin(
        root: impl Into<PathBuf>,
        conversation_id: ConversationId,
        segment_frames: u64,
    ) -> Result<Self, StorageError> {
        Self::begin_with_fs(root, conversation_id, StdDurableFs, segment_frames)
    }
}

impl<F: DurableFs> SpoolStore<F> {
    pub const DEFAULT_SEGMENT_FRAMES: u64 = 60 * 48_000;
    /// Staged audio is made durable once per second of audio per track, which
    /// bounds power-loss exposure to about one second of audio per track.
    pub const SYNC_INTERVAL_FRAMES: u64 = 48_000;
    /// Default for [`Self::rotation_retry_frames`]: one second of audio.
    pub const ROTATION_RETRY_FRAMES: u64 = 48_000;
    /// Default for [`Self::max_gap_frames`]: five seconds of audio.
    pub const MAX_GAP_FRAMES: u64 = 240_000;
    pub fn begin_with_fs(
        root: impl Into<PathBuf>,
        conversation_id: ConversationId,
        fs: F,
        segment_frames: u64,
    ) -> Result<Self, StorageError> {
        let spool_root = root.into();
        let conv_root = spool_root.join(conversation_id.to_string());
        create_private_spool_dir(&spool_root, &conv_root)?;
        fs.sync_dir(&spool_root)?;
        Ok(Self {
            root: conv_root,
            conversation_id,
            fs,
            segment_frames: if segment_frames == 0 {
                Self::DEFAULT_SEGMENT_FRAMES
            } else {
                segment_frames
            },
            next_index: HashMap::new(),
            parts: HashMap::new(),
            published: HashSet::new(),
            journal_repair_len: None,
            journal_dir_synced: false,
            disk_warnings: Vec::new(),
            stopped: false,
            rotation_retry_frames: Self::ROTATION_RETRY_FRAMES,
            max_gap_frames: Self::MAX_GAP_FRAMES,
            gaps: HashMap::new(),
            format_rejected: false,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// Stages PCM for the track, rotating whenever a segment is full.
    ///
    /// Audio the track cannot stage is refused with an error and counted. A
    /// rotation that failed part-way is retried at most once per
    /// [`Self::rotation_retry_frames`] refused frames, and once the track
    /// accepts audio again a refused span of at most [`Self::max_gap_frames`]
    /// is first replaced by the same number of silent frames, so both tracks
    /// stay time-aligned. A longer span is never filled: the track stays
    /// refused and [`Self::gaps_recovered`] reports it.
    pub fn append_pcm(
        &mut self,
        role: TrackRole,
        buffer: CanonicalPcmBuffer,
    ) -> Result<(), StorageError> {
        if self.stopped {
            return Err(StorageError::Stopped);
        }
        if let Err(error) = validate_format(role, &buffer) {
            self.format_rejected = true;
            return Err(error);
        }
        let frames = (buffer.samples.len() / usize::from(buffer.channels)) as u64;
        if self.rotation_pending(role) {
            let since_retry = self.gaps.get(&role).map_or(0, |gap| gap.frames_since_retry);
            if since_retry < self.rotation_retry_frames {
                self.refuse(role, frames);
                return Err(StorageError::InvalidSegment(
                    self.part_path(role).display().to_string(),
                ));
            }
            if let Err(error) = self.rotate(role, zero_boundary()) {
                self.refuse_after_attempt(role, frames);
                return Err(error);
            }
        }
        if let Err(error) = self.fill_gap(role) {
            if self.rotation_pending(role) {
                self.refuse_after_attempt(role, frames);
            } else {
                self.refuse(role, frames);
            }
            return Err(error);
        }
        match self.stage(role, &buffer) {
            Ok(()) => Ok(()),
            Err((error, staged)) => {
                if self.rotation_pending(role) {
                    self.refuse_after_attempt(role, frames - staged);
                } else {
                    self.refuse(role, frames - staged);
                }
                Err(error)
            }
        }
    }

    fn rotation_pending(&self, role: TrackRole) -> bool {
        matches!(
            self.parts.get(&role),
            Some(PartState::Rotating | PartState::Encoded { .. } | PartState::Renamed { .. })
        )
    }

    fn refuse(&mut self, role: TrackRole, frames: u64) {
        let gap = self.gaps.entry(role).or_default();
        gap.pending_frames += frames;
        gap.total_frames += frames;
        gap.frames_since_retry += frames;
    }

    /// Counts frames refused by a rotation attempt that has just failed; the
    /// retry interval restarts from this attempt.
    fn refuse_after_attempt(&mut self, role: TrackRole, frames: u64) {
        self.gaps.entry(role).or_default().frames_since_retry = 0;
        self.refuse(role, frames);
    }

    /// Stages the track's pending refused span as silence, through the same
    /// rotation-aware path as captured audio. A track that has refused more
    /// than [`Self::max_gap_frames`] is never filled and stays refused.
    fn fill_gap(&mut self, role: TrackRole) -> Result<(), StorageError> {
        if self
            .gaps
            .get(&role)
            .is_some_and(|gap| gap.pending_frames > 0 && gap.total_frames > self.max_gap_frames)
        {
            return Err(StorageError::InvalidSegment(
                self.part_path(role).display().to_string(),
            ));
        }
        let channels = match role {
            TrackRole::Microphone => 1,
            TrackRole::System => 2,
        };
        loop {
            let pending = self.gaps.get(&role).map_or(0, |gap| gap.pending_frames);
            if pending == 0 {
                return Ok(());
            }
            let chunk = pending.min(Self::SYNC_INTERVAL_FRAMES);
            let silence = CanonicalPcmBuffer {
                samples: vec![0; chunk as usize * usize::from(channels)],
                sample_rate_hz: 48_000,
                channels,
            };
            let outcome = self.stage(role, &silence);
            let staged = match &outcome {
                Ok(()) => chunk,
                Err((_, staged)) => *staged,
            };
            if let Some(gap) = self.gaps.get_mut(&role) {
                gap.pending_frames -= staged;
            }
            outcome.map_err(|(error, _)| error)?;
        }
    }

    /// Appends whole frames, rotating each time the segment fills. On error,
    /// returns how many frames of the buffer were staged before it.
    fn stage(
        &mut self,
        role: TrackRole,
        buffer: &CanonicalPcmBuffer,
    ) -> Result<(), (StorageError, u64)> {
        let channels = usize::from(buffer.channels);
        let mut cursor = 0;
        let staged = |cursor: usize| (cursor / channels) as u64;
        while cursor < buffer.samples.len() {
            let staged_frames = match self.writer(role, buffer) {
                Ok(writer) => writer.staged_frames,
                Err(error) => return Err((error, staged(cursor))),
            };
            let available_frames = self.segment_frames.saturating_sub(staged_frames);
            if available_frames == 0 {
                self.rotate(role, zero_boundary())
                    .map_err(|error| (error, staged(cursor)))?;
                continue;
            }
            let available_samples = usize::try_from(available_frames)
                .ok()
                .and_then(|frames| frames.checked_mul(channels))
                .unwrap_or(usize::MAX);
            let take_samples = available_samples.min(buffer.samples.len() - cursor);
            self.append_staged(role, &buffer.samples[cursor..cursor + take_samples])
                .map_err(|error| (error, staged(cursor)))?;
            cursor += take_samples;
            let outcome = if staged_frames.saturating_add((take_samples / channels) as u64)
                >= self.segment_frames
            {
                // Rotation syncs the part itself before reading it.
                self.rotate(role, zero_boundary())
            } else {
                self.sync_if_due(role)
            };
            outcome.map_err(|error| (error, staged(cursor)))?;
        }
        Ok(())
    }

    /// Whether every refused span of the recording was recovered during
    /// capture: no rotation is pending, every refused span within the cap was
    /// already replaced by silence, and no buffer was rejected for its format.
    pub fn gaps_recovered(&self) -> bool {
        !self.format_rejected
            && !self.stopped
            && [TrackRole::Microphone, TrackRole::System]
                .into_iter()
                .all(|role| !self.rotation_pending(role))
            && self
                .gaps
                .values()
                .all(|gap| gap.pending_frames == 0 && gap.total_frames <= self.max_gap_frames)
    }

    /// Frames each track has refused so far in this recording.
    pub fn audio_gap(&self) -> AudioGap {
        let total = |role| self.gaps.get(&role).map_or(0, |gap| gap.total_frames);
        AudioGap {
            microphone_frames: total(TrackRole::Microphone),
            system_frames: total(TrackRole::System),
        }
    }

    pub fn check_disk_budget<P: FreeSpaceProvider>(
        &mut self,
        provider: &P,
    ) -> Result<DiskBudgetState, StorageError> {
        let state = DiskBudget::new(provider.free_bytes()?).state();
        match state {
            DiskBudgetState::Healthy => {}
            DiskBudgetState::Warning => {
                const MSG: &str = "recording disk space is below 5 GiB";
                if self.disk_warnings.last().map(String::as_str) != Some(MSG) {
                    self.disk_warnings.push(MSG.into());
                }
            }
            DiskBudgetState::Stop => {
                // Latch stopped before rotating so an ENOSPC during rotation
                // can never allow subsequent appends to keep writing.
                self.stopped = true;
                const MSG: &str = "recording disk space is below 512 MiB; stopping safely";
                if self.disk_warnings.last().map(String::as_str) != Some(MSG) {
                    self.disk_warnings.push(MSG.into());
                }
                let mut first_error = None;
                for role in [TrackRole::Microphone, TrackRole::System] {
                    if let Err(error) = self.rotate(
                        role,
                        SegmentBoundary {
                            start: TimestampNs(0),
                            end: TimestampNs(0),
                        },
                    ) {
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                }
                if let Some(error) = first_error {
                    return Err(error);
                }
            }
        }
        Ok(state)
    }

    pub fn take_disk_warnings(&mut self) -> impl Iterator<Item = String> + '_ {
        self.disk_warnings.drain(..)
    }

    /// Publishes the track's current part as the next FLAC segment.
    ///
    /// Every step is resumable: after a failure the track keeps its state and
    /// index, and a retry -- an explicit call, or an append once the retry
    /// interval has passed -- continues from the failed step. Appends are
    /// refused and counted as a gap meanwhile. The index advances only once
    /// the commit is durable.
    pub fn rotate(
        &mut self,
        role: TrackRole,
        _boundary: SegmentBoundary,
    ) -> Result<(), StorageError> {
        let part = self.part_path(role);
        let index = self.next_index.get(&role).copied().unwrap_or(0);
        let filename = format!("{}_{}.flac", role_name(role), index);
        let final_path = self.root.join(&filename);
        // Private until renamed; recovery reclaims it like a `.part`.
        let encoded = self.root.join(format!("{filename}.tmp"));
        let bytes = match self.parts.get(&role) {
            Some(PartState::Encoded { bytes } | PartState::Renamed { bytes, .. }) => *bytes,
            Some(PartState::Staging(_) | PartState::Rotating) | None => {
                // Close the staging writer before the part is read and mark the
                // track as `Rotating` so any pre-encode failure stays pending
                // and obeys `rotation_retry_frames`.
                self.parts.insert(role, PartState::Rotating);
                let meta = match fs::metadata(&part) {
                    Ok(meta) => meta,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        self.parts.remove(&role);
                        return Ok(());
                    }
                    Err(error) => return Err(error.into()),
                };
                // A 0-sample (header-only 9-byte) or torn (<9-byte) `.part` has
                // no audio frames; encoding an empty stream produces an invalid
                // FLAC that bricks sealing and crash recovery.
                if meta.len() <= PCM_HEADER_LEN as u64 {
                    let _ = fs::remove_file(&part);
                    self.parts.remove(&role);
                    return Ok(());
                }
                // The staging PCM is durable before it is finalised into a standard FLAC stream.
                self.fs.sync_file(&part)?;
                let (sample_rate_hz, channels, samples) = read_staged_pcm(&part)?;
                if samples.is_empty() {
                    let _ = fs::remove_file(&part);
                    self.parts.remove(&role);
                    return Ok(());
                }
                let flac = encode_flac(&samples, sample_rate_hz, channels)?;
                // The durable PCM part is kept until the commit; the FLAC stream goes
                // to its own private file. Published files are never opened for writing.
                self.fs.write_file(&encoded, &flac)?;
                let bytes = flac.len() as u64;
                self.parts.insert(role, PartState::Encoded { bytes });
                bytes
            }
        };
        // Finalize FLAC -> fsync file -> rename -> fsync directory -> journal append+fsync
        // -> fsync directory if journal.ndjson was newly created.
        if matches!(self.parts.get(&role), Some(PartState::Encoded { .. })) {
            // A rename that took effect but reported an error leaves only the final file.
            if encoded.exists() || !final_path.exists() {
                self.fs.sync_file(&encoded)?;
                self.fs.atomic_rename(&encoded, &final_path)?;
            }
            self.parts.insert(
                role,
                PartState::Renamed {
                    bytes,
                    journaled: false,
                },
            );
        }
        self.fs.sync_dir(&self.root)?;
        let journal = self.root.join("journal.ndjson");
        if matches!(
            self.parts.get(&role),
            Some(PartState::Renamed {
                journaled: false,
                ..
            })
        ) {
            let line = encode_commit(&CommitRecord {
                kind: "commit".into(),
                file: filename.clone(),
                bytes,
            })?;
            self.append_commit(&journal, &line)?;
            self.parts.insert(
                role,
                PartState::Renamed {
                    bytes,
                    journaled: true,
                },
            );
        }
        self.fs.sync_file(&journal)?;
        if !self.journal_dir_synced {
            self.fs.sync_dir(&self.root)?;
            self.journal_dir_synced = true;
        }
        // Committed: the next append for this track opens a fresh writer on the next index.
        self.parts.remove(&role);
        self.published.insert(filename);
        *self.next_index.entry(role).or_default() += 1;
        // The PCM source is redundant once its segment is committed. Removal is
        // best effort: a leftover is reclaimed by recovery and never reused,
        // because the track has moved on to the next index.
        let _ = fs::remove_file(&part);
        Ok(())
    }

    /// Appends one commit line. A failed append may leave a torn line, which
    /// would make every later line unreadable, so the journal is cut back to
    /// its last complete line before the next append of any track.
    fn append_commit(&mut self, journal: &Path, line: &[u8]) -> Result<(), StorageError> {
        let len = match self.journal_repair_len {
            Some(len) => {
                // Cut exactly to the last complete line; earlier commits are kept.
                let mut options = OpenOptions::new();
                options.create(true).truncate(false).write(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt as _;
                    options.mode(0o600);
                }
                let file = options.open(journal)?;
                file.set_len(len)?;
                file.sync_all()?;
                self.journal_repair_len = None;
                len
            }
            None => match fs::metadata(journal) {
                Ok(metadata) => metadata.len(),
                Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
                Err(error) => return Err(error.into()),
            },
        };
        if let Err(error) = self.fs.append_journal(journal, line) {
            self.journal_repair_len = Some(len);
            return Err(error.into());
        }
        Ok(())
    }

    pub fn stop_and_seal(mut self) -> Result<SealedConversation, StorageError> {
        for role in [TrackRole::Microphone, TrackRole::System] {
            self.rotate(
                role,
                SegmentBoundary {
                    start: TimestampNs(0),
                    end: TimestampNs(0),
                },
            )?;
        }
        let mut files: Vec<_> = self.published.into_iter().collect();
        files.sort_by_key(|name| {
            let role_rank = if name.starts_with("microphone_") {
                0_u8
            } else {
                1_u8
            };
            let idx = name
                .rsplit_once('_')
                .and_then(|(_, rest)| rest.strip_suffix(".flac"))
                .and_then(|n| n.parse::<u64>().ok())
                .unwrap_or(u64::MAX);
            (role_rank, idx, name.clone())
        });
        seal(self.root, self.conversation_id, files)
    }

    fn part_path(&self, role: TrackRole) -> PathBuf {
        self.root.join(format!(
            "{}_{}.part",
            role_name(role),
            self.next_index.get(&role).copied().unwrap_or(0)
        ))
    }

    /// Returns the staging writer for the track's current part, opening it on
    /// first use.
    fn writer(
        &mut self,
        role: TrackRole,
        buffer: &CanonicalPcmBuffer,
    ) -> Result<&mut PartWriter, StorageError> {
        let path = self.part_path(role);
        match self.parts.get(&role) {
            // The segment is being published; PCM would corrupt it or reuse its index.
            Some(PartState::Rotating | PartState::Encoded { .. } | PartState::Renamed { .. }) => {
                return Err(StorageError::InvalidSegment(path.display().to_string()))
            }
            Some(PartState::Staging(writer)) if writer.channels != buffer.channels => {
                return Err(StorageError::InvalidSegment(path.display().to_string()))
            }
            Some(PartState::Staging(_)) => {}
            None => {
                let writer = open_part(&path, buffer)?;
                self.parts.insert(role, PartState::Staging(writer));
            }
        }
        match self.parts.get_mut(&role) {
            Some(PartState::Staging(writer)) => Ok(writer),
            _ => Err(StorageError::InvalidSegment(path.display().to_string())),
        }
    }

    /// Appends whole frames to the open staging writer with a single write.
    fn append_staged(&mut self, role: TrackRole, samples: &[i16]) -> Result<(), StorageError> {
        let Some(PartState::Staging(writer)) = self.parts.get_mut(&role) else {
            return Err(StorageError::InvalidSegment(
                self.part_path(role).display().to_string(),
            ));
        };
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for sample in samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let frame_bytes = 2 * u64::from(writer.channels);
        let expected_len = PCM_HEADER_LEN as u64 + writer.staged_frames.saturating_mul(frame_bytes);
        if let Err(error) = write_staged_bytes_or_rollback(&mut writer.file, expected_len, |file| {
            file.write_all(&bytes)
        }) {
            // A failed write may have been short; we truncated back to `expected_len`
            // and drop the writer so the next append re-validates the part on disk.
            self.parts.remove(&role);
            return Err(error.into());
        }
        let frames = (samples.len() / usize::from(writer.channels)) as u64;
        writer.staged_frames += frames;
        writer.unsynced_frames += frames;
        Ok(())
    }

    /// Syncs the track's part once a second of audio has been staged since the
    /// previous sync.
    fn sync_if_due(&mut self, role: TrackRole) -> Result<(), StorageError> {
        let due = matches!(
            self.parts.get(&role),
            Some(PartState::Staging(writer)) if writer.unsynced_frames >= Self::SYNC_INTERVAL_FRAMES
        );
        if !due {
            return Ok(());
        }
        self.fs.sync_file(&self.part_path(role))?;
        if let Some(PartState::Staging(writer)) = self.parts.get_mut(&role) {
            writer.unsynced_frames = 0;
        }
        Ok(())
    }
}

fn write_staged_bytes_or_rollback(
    file: &mut fs::File,
    expected_len: u64,
    write_op: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<()> {
    if let Err(error) = write_op(file) {
        let _ = file.set_len(expected_len);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_write_failure_truncates_part_back_to_expected_frame_boundary() {
        let tmp = tempfile::tempdir().unwrap();
        let part_path = tmp.path().join("microphone_0.part");
        let buf = CanonicalPcmBuffer::mono_48khz(vec![100, -200, 300, -400]);

        // 1. Newly created part: stage 4 frames, then simulate a misaligned short write error.
        let mut writer = open_part(&part_path, &buf).unwrap();
        let mut valid_bytes = Vec::new();
        for s in &buf.samples {
            valid_bytes.extend_from_slice(&s.to_le_bytes());
        }
        writer.file.write_all(&valid_bytes).unwrap();
        writer.staged_frames = 4;
        let expected_len = PCM_HEADER_LEN as u64 + writer.staged_frames * 2;

        let err = write_staged_bytes_or_rollback(&mut writer.file, expected_len, |file| {
            // Write 3 partial misaligned bytes before failing (e.g. ENOSPC mid-write).
            file.write_all(&[0xAA, 0xBB, 0xCC])?;
            Err(io::Error::other("simulated short write"))
        });
        assert!(err.is_err());
        drop(writer);
        assert_eq!(fs::metadata(&part_path).unwrap().len(), expected_len);
        let (_, channels, decoded) = read_staged_pcm(&part_path).unwrap();
        assert_eq!(channels, 1);
        assert_eq!(decoded, buf.samples);

        // 2. Re-opened existing part: verify set_len also works after AlreadyExists reopen.
        let mut reopened = open_part(&part_path, &buf).unwrap();
        assert_eq!(reopened.staged_frames, 4);
        let err2 = write_staged_bytes_or_rollback(&mut reopened.file, expected_len, |file| {
            file.write_all(&[0x01, 0x02, 0x03, 0x04, 0x05])?;
            Err(io::Error::other("simulated short write on reopened part"))
        });
        assert!(err2.is_err());
        drop(reopened);
        assert_eq!(fs::metadata(&part_path).unwrap().len(), expected_len);
        let (_, _, decoded2) = read_staged_pcm(&part_path).unwrap();
        assert_eq!(decoded2, buf.samples);
    }
}
