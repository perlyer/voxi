use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use sha2::{Digest, Sha256};
use voxi_domain::{ConversationId, TrackRole};
use voxi_storage::{
    recover_all, seal_recovered, CanonicalPcmBuffer, DiskBudgetState, DurableFs, FreeSpaceProvider,
    RecoveryState, SegmentBoundary, SpoolStore, StorageError, GIB, MIB,
};

struct CrashFixture {
    root: tempfile::TempDir,
    conversation: ConversationId,
}

impl CrashFixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        Self {
            root,
            conversation: ConversationId::new(),
        }
    }

    fn root(&self) -> &std::path::Path {
        self.root.path()
    }

    fn conversation_dir(&self) -> std::path::PathBuf {
        self.root.path().join(self.conversation.to_string())
    }

    fn write_committed_flac(&self, role: TrackRole, index: u64, bytes: u64) {
        let dir = self.conversation_dir();
        fs::create_dir_all(&dir).unwrap();
        let filename = format!("{}_{}.flac", role_name(role), index);
        fs::write(dir.join(&filename), vec![0_u8; bytes as usize]).unwrap();
        fs::write(
            dir.join("journal.ndjson"),
            format!("{{\"kind\":\"commit\",\"file\":\"{filename}\",\"bytes\":{bytes}}}\n"),
        )
        .unwrap();
    }

    fn write_torn_part(&self, role: TrackRole, index: u64, contents: &[u8]) {
        fs::write(
            self.conversation_dir()
                .join(format!("{}_{}.part", role_name(role), index)),
            contents,
        )
        .unwrap();
    }
}

fn role_name(role: TrackRole) -> &'static str {
    match role {
        TrackRole::Microphone => "microphone",
        TrackRole::System => "system",
    }
}

#[test]
fn recovery_keeps_committed_segment_and_reports_torn_tail() {
    let fixture = CrashFixture::new();
    fixture.write_committed_flac(TrackRole::System, 0, 48_000);
    fixture.write_torn_part(TrackRole::System, 1, b"partial-frame");
    let recovered = recover_all(fixture.root()).unwrap();
    assert_eq!(recovered[0].committed_segments, 1);
    assert_eq!(recovered[0].lost_tail_bytes, 13);
    assert_eq!(recovered[0].state, RecoveryState::Sealable);
}

#[test]
fn recovery_ignores_a_torn_journal_tail() {
    let fixture = CrashFixture::new();
    fixture.write_committed_flac(TrackRole::System, 0, 11);
    fs::OpenOptions::new()
        .append(true)
        .open(fixture.conversation_dir().join("journal.ndjson"))
        .unwrap()
        .write_all(b"{\"kind\":\"commit\"")
        .unwrap();
    assert_eq!(
        recover_all(fixture.root()).unwrap()[0].committed_segments,
        1
    );
}

#[derive(Default)]
struct FailingFs {
    fail_at: std::cell::Cell<Option<usize>>,
    calls: std::cell::Cell<usize>,
}
impl FailingFs {
    fn at(n: usize) -> Self {
        Self {
            fail_at: std::cell::Cell::new(Some(n)),
            calls: std::cell::Cell::new(0),
        }
    }
    fn call(&self) -> io::Result<()> {
        let n = self.calls.get() + 1;
        self.calls.set(n);
        if self.fail_at.get() == Some(n) {
            Err(io::Error::other("injected"))
        } else {
            Ok(())
        }
    }
}
impl DurableFs for FailingFs {
    fn sync_file(&self, _: &Path) -> io::Result<()> {
        self.call()
    }
    fn sync_dir(&self, _: &Path) -> io::Result<()> {
        self.call()
    }
    fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.call()?;
        fs::rename(from, to)
    }
    fn append_journal(&self, path: &Path, line: &[u8]) -> io::Result<()> {
        self.call()?;
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all(line)
    }
}

#[test]
fn failures_at_every_durable_commit_step_never_create_a_false_journal_commit() {
    // Steps:
    // 1: sync_dir(spool_root) in begin_with_fs
    // 2: sync PCM part
    // 3: sync FLAC part
    // 4: rename
    // 5: sync dir (after rename)
    // 6: journal append
    // 7: sync journal
    // 8: sync dir (after creating journal)
    // A sub-second append stages without a durable step, so steps 2..=8 land in rotate.
    {
        let root = tempfile::tempdir().unwrap();
        let id = ConversationId::new();
        let result = SpoolStore::begin_with_fs(root.path(), id, FailingFs::at(1), 48_000);
        assert!(matches!(result, Err(StorageError::Io(_))));
        let records = recover_all(root.path()).unwrap();
        assert_eq!(records[0].committed_segments, 0, "failure step 1");
    }
    for fail_at in 2..=8 {
        let root = tempfile::tempdir().unwrap();
        let id = ConversationId::new();
        let mut spool =
            SpoolStore::begin_with_fs(root.path(), id, FailingFs::at(fail_at), 48_000).unwrap();
        spool
            .append_pcm(
                TrackRole::System,
                CanonicalPcmBuffer {
                    samples: vec![1, 2],
                    sample_rate_hz: 48_000,
                    channels: 2,
                },
            )
            .unwrap();
        let result = spool.rotate(
            TrackRole::System,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(1),
            },
        );
        assert!(
            matches!(result, Err(StorageError::Io(_))),
            "failure step {fail_at}: {result:?}"
        );
        let records = recover_all(root.path()).unwrap();
        assert_eq!(
            records[0].committed_segments,
            if fail_at >= 7 { 1 } else { 0 },
            "failure step {fail_at}"
        );
    }
}

#[test]
fn sealing_hashes_published_segment_without_rewriting_it() {
    let root = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let mut spool = SpoolStore::begin(root.path(), id, 48_000).unwrap();
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![1, -2, 3]),
        )
        .unwrap();
    spool
        .rotate(
            TrackRole::Microphone,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(3),
            },
        )
        .unwrap();
    let source = spool.root().join("microphone_0.flac");
    let before = fs::read(&source).unwrap();
    assert_eq!(&before[..4], b"fLaC");
    let mut decoder = claxon::FlacReader::open(&source).unwrap();
    assert_eq!(decoder.streaminfo().sample_rate, 48_000);
    assert_eq!(decoder.streaminfo().channels, 1);
    assert_eq!(decoder.streaminfo().samples, Some(3));
    assert_eq!(
        decoder
            .samples()
            .take(3)
            .collect::<Result<Vec<_>, _>>()
            .unwrap(),
        vec![1, -2, 3]
    );
    let sealed = spool.stop_and_seal().unwrap();
    assert_eq!(fs::read(&source).unwrap(), before);
    assert_eq!(sealed.manifest.artifacts.len(), 1);
    assert_eq!(
        sealed.manifest.artifacts[0].sha256,
        format!("{:x}", Sha256::digest(&before))
    );
}

#[test]
fn sealing_rejects_a_corrupted_published_flac_without_rewriting_it() {
    let root = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let mut spool = SpoolStore::begin(root.path(), id, 48_000).unwrap();
    spool
        .append_pcm(
            TrackRole::System,
            CanonicalPcmBuffer {
                samples: vec![7, 8, 9, 10],
                sample_rate_hz: 48_000,
                channels: 2,
            },
        )
        .unwrap();
    spool
        .rotate(
            TrackRole::System,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(2),
            },
        )
        .unwrap();
    let source = spool.root().join("system_0.flac");
    let mut corrupt = fs::read(&source).unwrap();
    corrupt.truncate(8);
    fs::write(&source, &corrupt).unwrap();
    assert!(matches!(
        spool.stop_and_seal(),
        Err(StorageError::InvalidSegment(_))
    ));
    assert_eq!(fs::read(&source).unwrap(), corrupt);
}

#[test]
fn recovery_commits_only_safe_regular_flac_paths() {
    let fixture = CrashFixture::new();
    let dir = fixture.conversation_dir();
    fs::create_dir_all(dir.join("nested.flac")).unwrap();
    fs::write(dir.join("ok.flac"), b"ok").unwrap();
    fs::write(dir.join("wrong.wav"), b"no").unwrap();
    fs::write(
        dir.join("journal.ndjson"),
        concat!(
            "{\"kind\":\"commit\",\"file\":\"ok.flac\",\"bytes\":2}\n",
            "{\"kind\":\"commit\",\"file\":\"../outside.flac\",\"bytes\":2}\n",
            "{\"kind\":\"commit\",\"file\":\"/tmp/rooted.flac\",\"bytes\":2}\n",
            "{\"kind\":\"commit\",\"file\":\"wrong.wav\",\"bytes\":2}\n",
            "{\"kind\":\"commit\",\"file\":\"nested.flac\",\"bytes\":2}\n",
        ),
    )
    .unwrap();
    assert_eq!(
        recover_all(fixture.root()).unwrap()[0].committed_segments,
        1
    );
}

#[test]
fn append_pcm_enforces_canonical_role_formats_and_rejects_mixed_buffers() {
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 8).unwrap();
    assert!(matches!(
        spool.append_pcm(
            TrackRole::System,
            CanonicalPcmBuffer {
                samples: vec![1],
                sample_rate_hz: 48_000,
                channels: 1
            }
        ),
        Err(StorageError::InvalidPcmFormat(_))
    ));
    assert!(matches!(
        spool.append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer {
                samples: vec![1, 2],
                sample_rate_hz: 44_100,
                channels: 1
            }
        ),
        Err(StorageError::InvalidPcmFormat(_))
    ));
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![1, 2]),
        )
        .unwrap();
    assert!(matches!(
        spool.append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer {
                samples: vec![3, 4],
                sample_rate_hz: 48_000,
                channels: 2
            }
        ),
        Err(StorageError::InvalidPcmFormat(_))
    ));
}

#[test]
fn segment_frame_boundary_rotates_exactly_without_losing_samples_per_track() {
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 2).unwrap();
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![1]),
        )
        .unwrap();
    assert!(!spool.root().join("microphone_0.flac").exists());
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![2]),
        )
        .unwrap();
    assert!(spool.root().join("microphone_0.flac").exists());
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![3]),
        )
        .unwrap();
    spool
        .append_pcm(
            TrackRole::System,
            CanonicalPcmBuffer {
                samples: vec![10, 11, 12, 13],
                sample_rate_hz: 48_000,
                channels: 2,
            },
        )
        .unwrap();
    assert!(spool.root().join("system_0.flac").exists());
    spool
        .rotate(
            TrackRole::Microphone,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(2),
                end: voxi_domain::TimestampNs(3),
            },
        )
        .unwrap();
    let mic0 = claxon::FlacReader::open(spool.root().join("microphone_0.flac")).unwrap();
    let mic1 = claxon::FlacReader::open(spool.root().join("microphone_1.flac")).unwrap();
    let sys0 = claxon::FlacReader::open(spool.root().join("system_0.flac")).unwrap();
    assert_eq!(mic0.streaminfo().samples, Some(2));
    assert_eq!(mic1.streaminfo().samples, Some(1));
    assert_eq!(sys0.streaminfo().samples, Some(2));
}

struct FixedFreeSpace(u64);
impl FreeSpaceProvider for FixedFreeSpace {
    fn free_bytes(&self) -> io::Result<u64> {
        Ok(self.0)
    }
}

#[test]
fn disk_budget_warning_and_stop_are_operational_and_testable() {
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 8).unwrap();
    assert_eq!(
        spool.check_disk_budget(&FixedFreeSpace(5 * GIB)).unwrap(),
        DiskBudgetState::Healthy
    );
    assert_eq!(
        spool
            .check_disk_budget(&FixedFreeSpace(5 * GIB - 1))
            .unwrap(),
        DiskBudgetState::Warning
    );
    assert!(spool.take_disk_warnings().next().is_some());
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![1, 2]),
        )
        .unwrap();
    assert_eq!(
        spool.check_disk_budget(&FixedFreeSpace(512 * MIB)).unwrap(),
        DiskBudgetState::Warning
    );
    assert_eq!(
        spool
            .check_disk_budget(&FixedFreeSpace(512 * MIB - 1))
            .unwrap(),
        DiskBudgetState::Stop
    );
    assert_eq!(
        recover_all(root.path()).unwrap()[0].state,
        RecoveryState::Sealable
    );
}

#[test]
fn rotate_encodes_segments_longer_than_flac_max_block_size() {
    // flacenc rejects block_size > 32767. A few seconds of 48 kHz audio is
    // already larger; the encoder must use a fixed block size instead of the
    // full frame count.
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 48_000 * 5).unwrap();
    let frames = 40_000_usize;
    let samples: Vec<i16> = (0..frames).map(|i| (i % 17) as i16).collect();
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(samples),
        )
        .unwrap();
    spool
        .rotate(
            TrackRole::Microphone,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(frames as u64),
            },
        )
        .unwrap();
    let path = spool.root().join("microphone_0.flac");
    let decoder = claxon::FlacReader::open(&path).unwrap();
    assert_eq!(decoder.streaminfo().sample_rate, 48_000);
    assert_eq!(decoder.streaminfo().channels, 1);
    assert_eq!(decoder.streaminfo().samples, Some(frames as u64));
}

#[test]
fn sealing_rejects_frame_boundary_truncated_flac() {
    let root = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let mut spool = SpoolStore::begin(root.path(), id, 48_000).unwrap();
    // 5_000 frames encodes as 2 fixed 4096-frame FLAC blocks.
    let samples: Vec<i16> = (0..5_000).map(|i| ((i * 29) % 1000) as i16).collect();
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(samples),
        )
        .unwrap();
    spool
        .rotate(
            TrackRole::Microphone,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(5_000),
            },
        )
        .unwrap();
    let seg_path = spool.root().join("microphone_0.flac");
    let full = fs::read(&seg_path).unwrap();
    // Locate the second FLAC frame sync (0xFF 0xF8) after the STREAMINFO header
    // and first frame, then truncate cleanly on the frame boundary.
    let mut sync_positions = Vec::new();
    for pos in 42..full.len().saturating_sub(1) {
        if full[pos] == 0xFF && full[pos + 1] == 0xF8 {
            // Confirm truncating here still parses as a valid prefix in claxon.
            if let Ok(mut reader) = claxon::FlacReader::new(&full[..pos]) {
                let decoded = reader.samples().collect::<Result<Vec<_>, _>>();
                if let Ok(decoded) = decoded {
                    if decoded.len() == 4096 {
                        sync_positions.push(pos);
                    }
                }
            }
        }
    }
    let cut = *sync_positions
        .first()
        .expect("must find exact frame boundary after block 0");
    let truncated = &full[..cut];
    fs::write(&seg_path, truncated).unwrap();
    // Rewrite journal to match truncated byte length so seal_recovered also reaches verify_segment.
    fs::write(
        spool.root().join("journal.ndjson"),
        format!(
            "{{\"kind\":\"commit\",\"file\":\"microphone_0.flac\",\"bytes\":{}}}\n",
            truncated.len()
        ),
    )
    .unwrap();

    assert!(matches!(
        spool.stop_and_seal(),
        Err(StorageError::InvalidSegment(_))
    ));
    let recovered = recover_all(root.path()).unwrap();
    assert_eq!(recovered.len(), 1);
    assert!(matches!(
        seal_recovered(&recovered[0]),
        Err(StorageError::InvalidSegment(_))
    ));
}

#[cfg(unix)]
#[test]
fn sealing_rejects_symlink_segment_without_following_it() {
    let root = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let mut spool = SpoolStore::begin(root.path(), id, 48_000).unwrap();
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![10, 20, 30, 40]),
        )
        .unwrap();
    spool
        .rotate(
            TrackRole::Microphone,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(4),
            },
        )
        .unwrap();
    let seg_path = spool.root().join("microphone_0.flac");
    let real_path = spool.root().join("microphone_0.flac.real");
    fs::rename(&seg_path, &real_path).unwrap();
    std::os::unix::fs::symlink(&real_path, &seg_path).unwrap();

    assert!(matches!(
        spool.stop_and_seal(),
        Err(StorageError::InvalidSegment(_))
    ));
}

#[test]
fn rotating_header_only_or_torn_part_removes_it_without_committing_invalid_flac() {
    for (label, bytes) in [
        (
            "header-only-9-bytes",
            [b'P', b'C', b'M', b'0', 0x80, 0xBB, 0x00, 0x00, 1].to_vec(),
        ),
        ("torn-4-bytes", b"PCM0".to_vec()),
        ("empty-0-bytes", Vec::new()),
    ] {
        let root = tempfile::tempdir().unwrap();
        let id = ConversationId::new();
        let mut spool = SpoolStore::begin(root.path(), id, 48_000).unwrap();
        // Stage a valid system segment so sealing has something to verify.
        spool
            .append_pcm(
                TrackRole::System,
                CanonicalPcmBuffer {
                    samples: vec![11, 22, 33, 44],
                    sample_rate_hz: 48_000,
                    channels: 2,
                },
            )
            .unwrap();
        // Leave a 0-sample or torn-header microphone `.part` on disk.
        let mic_part = spool.root().join("microphone_0.part");
        fs::write(&mic_part, &bytes).unwrap();

        spool
            .rotate(
                TrackRole::Microphone,
                SegmentBoundary {
                    start: voxi_domain::TimestampNs(0),
                    end: voxi_domain::TimestampNs(0),
                },
            )
            .unwrap_or_else(|err| panic!("{label}: rotate failed: {err:?}"));
        assert!(!mic_part.exists(), "{label}: stale .part was not removed");
        assert!(
            !spool.root().join("microphone_0.flac").exists(),
            "{label}: invalid empty FLAC was published"
        );

        let sealed = spool
            .stop_and_seal()
            .unwrap_or_else(|err| panic!("{label}: stop_and_seal failed: {err:?}"));
        assert_eq!(sealed.manifest.artifacts.len(), 1, "{label}");
        assert_eq!(sealed.manifest.artifacts[0].relative_path, "system_0.flac");

        let recovered = recover_all(root.path()).unwrap();
        assert_eq!(recovered[0].committed_segments, 1, "{label}");
        let resealed = seal_recovered(&recovered[0]).unwrap();
        assert_eq!(resealed.manifest.artifacts.len(), 1, "{label}");
    }
}

#[test]
fn begin_and_first_rotate_sync_parent_and_journal_directories() {
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct TraceFs(Arc<Mutex<Vec<String>>>);
    impl DurableFs for TraceFs {
        fn sync_file(&self, path: &Path) -> io::Result<()> {
            self.0.lock().unwrap().push(format!(
                "sync_file:{}",
                path.file_name().unwrap().to_string_lossy()
            ));
            voxi_storage::StdDurableFs.sync_file(path)
        }
        fn sync_dir(&self, path: &Path) -> io::Result<()> {
            self.0
                .lock()
                .unwrap()
                .push(format!("sync_dir:{}", path.display()));
            voxi_storage::StdDurableFs.sync_dir(path)
        }
        fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            fs::rename(from, to)
        }
    }

    let root = tempfile::tempdir().unwrap();
    let trace = TraceFs::default();
    let id = ConversationId::new();
    let mut spool = SpoolStore::begin_with_fs(root.path(), id, trace.clone(), 48_000).unwrap();
    let conv_dir = spool.root().to_path_buf();
    {
        let events = trace.0.lock().unwrap();
        assert!(
            events.contains(&format!("sync_dir:{}", root.path().display())),
            "begin_with_fs must sync spool_root: {events:?}"
        );
    }

    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![1, 2, 3, 4]),
        )
        .unwrap();
    spool
        .rotate(
            TrackRole::Microphone,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(4),
            },
        )
        .unwrap();

    let events = trace.0.lock().unwrap();
    let sync_journal_idx = events
        .iter()
        .position(|e| e == "sync_file:journal.ndjson")
        .expect("journal.ndjson must be synced");
    let expected_conv_dir_sync = format!("sync_dir:{}", conv_dir.display());
    assert!(
        events[sync_journal_idx + 1..]
            .iter()
            .any(|e| e == &expected_conv_dir_sync),
        "conversation dir must be synced after journal.ndjson creation: {events:?}"
    );
}

#[cfg(unix)]
#[test]
fn spool_creates_private_unix_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 48_000).unwrap();
    let dir_mode = fs::metadata(spool.root()).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        dir_mode & 0o077,
        0,
        "spool dir must not be group/world accessible: {dir_mode:o}"
    );

    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![1, 2, 3, 4]),
        )
        .unwrap();
    let part_mode = fs::metadata(spool.root().join("microphone_0.part"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(part_mode & 0o077, 0, ".part must be 0o600: {part_mode:o}");

    spool
        .rotate(
            TrackRole::Microphone,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(4),
            },
        )
        .unwrap();
    for file in ["microphone_0.flac", "journal.ndjson"] {
        let mode = fs::metadata(spool.root().join(file))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode & 0o077, 0, "{file} must be 0o600: {mode:o}");
    }
}

#[test]
fn check_disk_budget_stop_latches_stopped_even_when_rotation_fails() {
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct FailMicSync {
        sys_synced: Arc<Mutex<bool>>,
    }
    impl DurableFs for FailMicSync {
        fn sync_file(&self, path: &Path) -> io::Result<()> {
            let name = path.file_name().unwrap().to_string_lossy();
            if name.starts_with("microphone_") {
                return Err(io::Error::other("injected ENOSPC"));
            }
            if name.starts_with("system_") {
                *self.sys_synced.lock().unwrap() = true;
            }
            voxi_storage::StdDurableFs.sync_file(path)
        }
        fn sync_dir(&self, path: &Path) -> io::Result<()> {
            voxi_storage::StdDurableFs.sync_dir(path)
        }
        fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            fs::rename(from, to)
        }
    }

    let root = tempfile::tempdir().unwrap();
    let fs_impl = FailMicSync::default();
    let mut spool =
        SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fs_impl.clone(), 48_000)
            .unwrap();
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![1, 2, 3]),
        )
        .unwrap();
    spool
        .append_pcm(
            TrackRole::System,
            CanonicalPcmBuffer {
                samples: vec![4, 5, 6, 7],
                sample_rate_hz: 48_000,
                channels: 2,
            },
        )
        .unwrap();

    // Stop budget returns rotation error, latches stopped=true, AND still attempts System track.
    assert!(spool
        .check_disk_budget(&FixedFreeSpace(512 * MIB - 1))
        .is_err());
    assert!(spool.is_stopped());
    assert!(*fs_impl.sys_synced.lock().unwrap());
    assert!(matches!(
        spool.append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![9])
        ),
        Err(StorageError::Stopped)
    ));
}

#[test]
fn stage_handles_u64_max_segment_frames_without_overflow() {
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), u64::MAX).unwrap();
    spool
        .append_pcm(
            TrackRole::System,
            CanonicalPcmBuffer {
                samples: vec![1, 2, 3, 4],
                sample_rate_hz: 48_000,
                channels: 2,
            },
        )
        .unwrap();
    let sealed = spool.stop_and_seal().unwrap();
    assert_eq!(sealed.manifest.artifacts.len(), 1);
}
