use std::sync::Arc;

use async_trait::async_trait;
use voxi_capture_api::{
    CaptureAdapter, CaptureConfig, CaptureError, CaptureEvent, CaptureLevels, CaptureSink,
    PcmFrame, PreparedCapture,
};
use voxi_domain::{ConversationId, TimestampNs, TrackRole};
use voxi_recorder::{RecordRequest, RecorderService};
use voxi_storage::recover_all;

struct SyntheticCapture;

#[async_trait]
impl CaptureAdapter for SyntheticCapture {
    async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        Ok(PreparedCapture)
    }

    async fn start(&mut self, _: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        Ok(())
    }

    async fn stop(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }

    fn levels(&self) -> CaptureLevels {
        CaptureLevels::default()
    }
}

#[tokio::test]
async fn stop_is_idempotent() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let conversation_id = ConversationId::new();
    let mut service = RecorderService::new(SyntheticCapture, temporary_directory.path());
    service
        .record(RecordRequest::new(conversation_id))
        .await
        .unwrap();

    let first = service.stop().await.unwrap();
    let second = service.stop().await.unwrap();

    assert_eq!(first.conversation_id, second.conversation_id);
    assert_eq!(service.state(), voxi_recorder::RecordingState::Idle);
}

struct DeviceChangingCapture;

#[async_trait]
impl CaptureAdapter for DeviceChangingCapture {
    async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        Ok(PreparedCapture)
    }
    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        sink.push_pcm(PcmFrame {
            role: TrackRole::Microphone,
            samples: vec![0.1],
            timestamp_ns: TimestampNs(1),
        });
        sink.push_pcm(PcmFrame {
            role: TrackRole::System,
            samples: vec![0.1, 0.1],
            timestamp_ns: TimestampNs(1),
        });
        sink.push_event(CaptureEvent::DeviceChanged {
            role: TrackRole::Microphone,
            endpoint_id: 0,
        });
        sink.push_pcm(PcmFrame {
            role: TrackRole::Microphone,
            samples: vec![0.2],
            timestamp_ns: TimestampNs(2),
        });
        Ok(())
    }
    async fn stop(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }
    fn levels(&self) -> CaptureLevels {
        CaptureLevels::default()
    }
}

#[tokio::test]
async fn device_change_rotates_only_the_affected_track() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let mut service = RecorderService::new(DeviceChangingCapture, temporary_directory.path());
    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();

    let sealed = service.stop().await.unwrap();
    let mut artifacts: Vec<_> = sealed
        .manifest
        .artifacts
        .iter()
        .map(|artifact| artifact.relative_path.as_str())
        .collect();
    artifacts.sort_unstable();

    assert_eq!(
        artifacts,
        ["microphone_0.flac", "microphone_1.flac", "system_0.flac"]
    );
}

#[tokio::test]
async fn live_callback_is_durable_before_a_crash() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let conversation_id = ConversationId::new();
    let mut service = RecorderService::new(DeviceChangingCapture, temporary_directory.path());
    service
        .record(RecordRequest::new(conversation_id))
        .await
        .unwrap();
    drop(service);

    let recovered = recover_all(temporary_directory.path()).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].committed_segments, 1);
}

#[tokio::test]
async fn recover_rejects_an_active_recording_without_destroying_its_tail() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let mut service = RecorderService::new(DeviceChangingCapture, temporary_directory.path());
    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();
    assert!(service.recover().await.is_err());
    assert_eq!(service.state(), voxi_recorder::RecordingState::Recording);
    assert!(service.stop().await.is_ok());
}

#[tokio::test]
async fn set_live_tap_none_detaches_active_sink_immediately() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };

    struct RetainingCapture {
        sink: Arc<Mutex<Option<Arc<dyn CaptureSink>>>>,
    }
    #[async_trait]
    impl CaptureAdapter for RetainingCapture {
        async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
            Ok(PreparedCapture)
        }
        async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
            *self.sink.lock().unwrap() = Some(sink);
            Ok(())
        }
        async fn stop(&mut self) -> Result<(), CaptureError> {
            Ok(())
        }
        fn levels(&self) -> CaptureLevels {
            CaptureLevels::default()
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let captured_sink = Arc::new(Mutex::new(None));
    let mut service = RecorderService::new(
        RetainingCapture {
            sink: Arc::clone(&captured_sink),
        },
        dir.path(),
    );
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&hits);
    service.set_live_tap(Some(Arc::new(move |_| {
        hits_clone.fetch_add(1, Ordering::SeqCst);
    })));

    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();
    let sink = captured_sink.lock().unwrap().clone().unwrap();
    sink.push_pcm(PcmFrame {
        role: TrackRole::Microphone,
        samples: vec![0.1; 16],
        timestamp_ns: TimestampNs(1),
    });
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Detach tap while capture sink is still alive and draining callbacks.
    service.set_live_tap(None);
    sink.push_pcm(PcmFrame {
        role: TrackRole::Microphone,
        samples: vec![0.2; 16],
        timestamp_ns: TimestampNs(2),
    });
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    service.stop().await.unwrap();
}

#[tokio::test]
async fn fatal_capture_event_rotates_staged_audio_before_clearing_active() {
    struct FatalCapture;
    #[async_trait]
    impl CaptureAdapter for FatalCapture {
        async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
            Ok(PreparedCapture)
        }
        async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
            sink.push_pcm(PcmFrame {
                role: TrackRole::Microphone,
                samples: vec![0.25; 128],
                timestamp_ns: TimestampNs(1),
            });
            sink.push_pcm(PcmFrame {
                role: TrackRole::System,
                samples: vec![0.15; 256],
                timestamp_ns: TimestampNs(2),
            });
            sink.push_event(CaptureEvent::Fatal { code: 1 });
            Ok(())
        }
        async fn stop(&mut self) -> Result<(), CaptureError> {
            Ok(())
        }
        fn levels(&self) -> CaptureLevels {
            CaptureLevels::default()
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let mut service = RecorderService::new(FatalCapture, dir.path());
    service.record(RecordRequest::new(id)).await.unwrap();
    assert!(matches!(
        service.stop().await,
        Err(voxi_recorder::RecorderError::Interrupted)
    ));
    assert_eq!(service.state(), voxi_recorder::RecordingState::Idle);

    let recovered = recover_all(dir.path()).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].conversation_id, id);
    assert_eq!(recovered[0].committed_segments, 2);
    assert_eq!(recovered[0].lost_tail_bytes, 0);
}

#[tokio::test]
async fn capture_stopped_allows_new_record_and_recover() {
    struct MalformedCapture {
        emit_malformed: bool,
    }
    #[async_trait]
    impl CaptureAdapter for MalformedCapture {
        async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
            Ok(PreparedCapture)
        }
        async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
            if self.emit_malformed {
                self.emit_malformed = false;
                sink.push_pcm(PcmFrame {
                    role: TrackRole::System,
                    samples: vec![0.1; 3],
                    timestamp_ns: TimestampNs(1),
                });
            } else {
                sink.push_pcm(PcmFrame {
                    role: TrackRole::Microphone,
                    samples: vec![0.1; 64],
                    timestamp_ns: TimestampNs(1),
                });
            }
            Ok(())
        }
        async fn stop(&mut self) -> Result<(), CaptureError> {
            Ok(())
        }
        fn levels(&self) -> CaptureLevels {
            CaptureLevels::default()
        }
    }

    // 1. Subsequent record() escapes CaptureStopped.
    let dir = tempfile::tempdir().unwrap();
    let mut service = RecorderService::new(
        MalformedCapture {
            emit_malformed: true,
        },
        dir.path(),
    );
    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();
    assert!(service.stop().await.is_err());
    assert_eq!(
        service.state(),
        voxi_recorder::RecordingState::CaptureStopped
    );
    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();
    let sealed = service.stop().await.unwrap();
    assert_eq!(sealed.manifest.artifacts.len(), 1);

    // 2. recover() also escapes CaptureStopped instead of returning Busy.
    let dir2 = tempfile::tempdir().unwrap();
    let mut service2 = RecorderService::new(
        MalformedCapture {
            emit_malformed: true,
        },
        dir2.path(),
    );
    service2
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();
    assert!(service2.stop().await.is_err());
    assert_eq!(
        service2.state(),
        voxi_recorder::RecordingState::CaptureStopped
    );
    assert!(service2.recover().await.is_ok());
    assert_eq!(service2.state(), voxi_recorder::RecordingState::Idle);
}

#[tokio::test]
async fn cancelled_record_and_stop_futures_reset_state() {
    #[derive(Clone, Copy)]
    enum HangAt {
        Prepare,
        Start,
        Stop,
        None,
    }
    struct HangingCapture {
        hang: HangAt,
    }
    #[async_trait]
    impl CaptureAdapter for HangingCapture {
        async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
            if matches!(self.hang, HangAt::Prepare) {
                self.hang = HangAt::None;
                std::future::pending::<()>().await;
            }
            Ok(PreparedCapture)
        }
        async fn start(&mut self, _: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
            if matches!(self.hang, HangAt::Start) {
                self.hang = HangAt::None;
                std::future::pending::<()>().await;
            }
            Ok(())
        }
        async fn stop(&mut self) -> Result<(), CaptureError> {
            if matches!(self.hang, HangAt::Stop) {
                self.hang = HangAt::None;
                std::future::pending::<()>().await;
            }
            Ok(())
        }
        fn levels(&self) -> CaptureLevels {
            CaptureLevels::default()
        }
    }

    for phase in [HangAt::Prepare, HangAt::Start, HangAt::Stop] {
        let dir = tempfile::tempdir().unwrap();
        let mut service = RecorderService::new(HangingCapture { hang: phase }, dir.path());
        match phase {
            HangAt::Prepare | HangAt::Start => {
                let res = tokio::time::timeout(
                    std::time::Duration::from_millis(20),
                    service.record(RecordRequest::new(ConversationId::new())),
                )
                .await;
                assert!(res.is_err(), "future should time out and drop");
                assert!(matches!(
                    service.state(),
                    voxi_recorder::RecordingState::Idle
                        | voxi_recorder::RecordingState::Interrupted
                ));
            }
            HangAt::Stop => {
                service
                    .record(RecordRequest::new(ConversationId::new()))
                    .await
                    .unwrap();
                let res =
                    tokio::time::timeout(std::time::Duration::from_millis(20), service.stop())
                        .await;
                assert!(res.is_err(), "stop future should time out and drop");
                assert_eq!(service.state(), voxi_recorder::RecordingState::Interrupted);
            }
            HangAt::None => unreachable!(),
        }
        // Service is not wedged: a new recording succeeds immediately.
        service
            .record(RecordRequest::new(ConversationId::new()))
            .await
            .unwrap();
        service.stop().await.unwrap();
    }
}

#[tokio::test]
async fn recorder_enforces_disk_budget_during_live_capture() {
    use std::sync::atomic::{AtomicU64, Ordering};
    use voxi_storage::{FreeSpaceProvider, GIB, MIB};

    struct DynamicFreeSpace(Arc<AtomicU64>);
    impl FreeSpaceProvider for DynamicFreeSpace {
        fn free_bytes(&self) -> std::io::Result<u64> {
            Ok(self.0.load(Ordering::SeqCst))
        }
    }

    struct BudgetCapture {
        free_bytes: Arc<AtomicU64>,
    }
    #[async_trait]
    impl CaptureAdapter for BudgetCapture {
        async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
            Ok(PreparedCapture)
        }
        async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
            // Starts in Warning range (< 5 GiB): staged cleanly and warning recorded.
            self.free_bytes.store(2 * GIB, Ordering::SeqCst);
            sink.push_pcm(PcmFrame {
                role: TrackRole::Microphone,
                samples: vec![0.1; 1_000],
                timestamp_ns: TimestampNs(1),
            });
            // Drops below 512 MiB before the next budget check boundary (segment_frames = 1_000).
            self.free_bytes.store(512 * MIB - 1, Ordering::SeqCst);
            sink.push_pcm(PcmFrame {
                role: TrackRole::Microphone,
                samples: vec![0.2; 1_000],
                timestamp_ns: TimestampNs(2),
            });
            Ok(())
        }
        async fn stop(&mut self) -> Result<(), CaptureError> {
            Ok(())
        }
        fn levels(&self) -> CaptureLevels {
            CaptureLevels::default()
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let free = Arc::new(AtomicU64::new(10 * GIB));
    let mut service = RecorderService::new(
        BudgetCapture {
            free_bytes: Arc::clone(&free),
        },
        dir.path(),
    );
    service.set_segment_frames(1_000);
    service.set_free_space_provider(Arc::new(DynamicFreeSpace(Arc::clone(&free))));
    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();

    let warnings = service.take_disk_warnings();
    assert!(
        warnings.iter().any(|w| w.contains("5 GiB")),
        "expected 5 GiB warning: {warnings:?}"
    );
    assert!(
        warnings.iter().any(|w| w.contains("512 MiB")),
        "expected 512 MiB stop warning: {warnings:?}"
    );

    // First stop surfaces StorageError::Stopped (not swallowed as recovered gap).
    let err = service.stop().await.unwrap_err();
    assert!(
        matches!(
            err,
            voxi_recorder::RecorderError::Storage(voxi_storage::StorageError::Stopped)
        ),
        "unexpected error: {err:?}"
    );
    // Retrying stop seals what was safely rotated before stopping.
    let sealed = service.stop().await.unwrap();
    assert_eq!(sealed.manifest.artifacts.len(), 1);
}
