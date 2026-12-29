use std::ffi::c_void;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use voxi_capture_api::{CaptureEvent, CaptureSink, PcmFrame};
use voxi_domain::{TimestampNs, TrackRole};

use crate::{adapter::*, control::*};

#[derive(Default)]
struct SaturatedSink {
    blocked: AtomicBool,
    gate: (Mutex<bool>, Condvar),
    events: Mutex<Vec<CaptureEvent>>,
}

impl SaturatedSink {
    fn wait_until_worker_is_blocked(&self) {
        let (lock, ready) = &self.gate;
        let mut released = lock.lock().expect("gate lock");
        while !self.blocked.load(Ordering::Acquire) {
            released = ready.wait(released).expect("gate wait");
        }
    }

    fn release_worker(&self) {
        let (lock, ready) = &self.gate;
        *lock.lock().expect("gate lock") = true;
        ready.notify_all();
    }

    fn events(&self) -> Vec<CaptureEvent> {
        self.events.lock().expect("event lock").clone()
    }
}

impl CaptureSink for SaturatedSink {
    fn push_pcm(&self, _frame: PcmFrame) {
        let (lock, ready) = &self.gate;
        let mut released = lock.lock().expect("gate lock");
        if !self.blocked.swap(true, Ordering::AcqRel) {
            ready.notify_all();
            while !*released {
                released = ready.wait(released).expect("gate wait");
            }
        }
    }

    fn push_event(&self, event: CaptureEvent) {
        self.events.lock().expect("event lock").push(event);
    }
}

#[test]
fn production_callback_state_has_no_worker_generation_trace() {
    let sink = Arc::new(SaturatedSink::default());
    let mut state = CallbackState::new(sink);

    assert!(state.worker_generations.is_none());

    state.shutdown();
}

#[test]
fn production_event_callback_preserves_latest_controls_when_data_queue_is_full() {
    let sink = Arc::new(SaturatedSink::default());
    let mut state = Box::new(CallbackState::with_capacities(
        sink.clone(),
        QUEUE_CAPACITY,
        1,
        None,
    ));
    let context = (&mut *state) as *mut CallbackState as *mut c_void;
    let sample = 0.5_f32;

    unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, 1, 1) };
    sink.wait_until_worker_is_blocked();
    for timestamp in 2..=(QUEUE_CAPACITY as u64 + 16) {
        unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, timestamp, 1) };
    }

    unsafe {
        event_callback(context, EVENT_PERMISSION_DENIED, 0, 10, 1, 0, 1);
        event_callback(context, EVENT_DEVICE_CHANGED, ROLE_MICROPHONE, 20, 2, 0, 2);
        event_callback(context, EVENT_FORMAT_CHANGED, ROLE_SYSTEM, 30, 44_100, 1, 1);
        event_callback(context, EVENT_FORMAT_CHANGED, ROLE_SYSTEM, 31, 48_000, 2, 1);
        event_callback(context, EVENT_GAP, ROLE_MICROPHONE, 40, 4, 0, 2);
        event_callback(context, EVENT_FATAL, 0, 50, 7, 0, 1);
        event_callback(context, EVENT_FATAL, 0, 51, 9, 0, 1);
    }

    sink.release_worker();
    state.shutdown();
    let events = sink.events();

    assert!(events.contains(&CaptureEvent::PermissionDenied));
    assert!(events.contains(&CaptureEvent::DeviceChanged {
        role: TrackRole::Microphone,
        endpoint_id: 2,
    }));
    assert!(events.contains(&CaptureEvent::FormatChanged {
        role: TrackRole::System,
        sample_rate: 48_000,
        channels: 2,
    }));
    assert!(events.contains(&CaptureEvent::Gap {
        role: TrackRole::Microphone,
        timestamp_ns: TimestampNs(40),
    }));
    assert!(events.contains(&CaptureEvent::Fatal { code: 9 }));
    assert!(!events.contains(&CaptureEvent::Fatal { code: 7 }));
    assert!(events.contains(&CaptureEvent::Overrun {
        role: TrackRole::System,
        timestamp_ns: TimestampNs(51),
    }));
}

#[test]
fn saturated_pcm_queue_counts_every_rejected_frame() {
    let sink = Arc::new(SaturatedSink::default());
    let mut state = Box::new(CallbackState::with_capacities(sink.clone(), 1, 1, None));
    let context = (&mut *state) as *mut CallbackState as *mut c_void;
    let sample = 0.5_f32;

    unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, 0, 1) };
    sink.wait_until_worker_is_blocked();
    unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, 1, 1) };
    for timestamp in 2..=4 {
        unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, timestamp, 1) };
    }

    sink.release_worker();
    state.shutdown();
    assert_eq!(state.metrics().dropped_system_frames, 3);
}

#[test]
fn saturated_control_queue_counts_every_rejected_event() {
    let sink = Arc::new(SaturatedSink::default());
    let mut state = CallbackState::with_capacities(sink.clone(), 1, 0, None);
    let context = (&mut state) as *mut CallbackState as *mut c_void;
    let sample = 0.5_f32;

    unsafe { pcm_callback(context, ROLE_SYSTEM, &sample, 1, 0, 1) };
    sink.wait_until_worker_is_blocked();

    for timestamp in 1..=3 {
        unsafe {
            event_callback(
                context,
                EVENT_DEVICE_OBSERVED,
                ROLE_MICROPHONE,
                timestamp,
                91,
                0,
                1,
            )
        };
    }

    sink.release_worker();
    state.shutdown();
    assert_eq!(state.metrics().dropped_control_events, 3);
}

#[test]
fn observation_and_boundary_keep_endpoint_id() {
    let events = [
        ControlEvent {
            kind: EVENT_DEVICE_OBSERVED,
            role: ROLE_MICROPHONE,
            timestamp_ns: 0,
            detail: 91,
            channels: 0,
            generation: 1,
        },
        ControlEvent {
            kind: EVENT_DEVICE_CHANGED,
            role: ROLE_MICROPHONE,
            timestamp_ns: 5,
            detail: 91,
            channels: 0,
            generation: 1,
        },
    ]
    .map(|event| event.into_capture_event().expect("valid device event"));

    assert_eq!(
        events[0],
        CaptureEvent::DeviceObserved {
            role: TrackRole::Microphone,
            endpoint_id: 91,
        }
    );
    assert_eq!(
        events[1],
        CaptureEvent::DeviceChanged {
            role: TrackRole::Microphone,
            endpoint_id: 91,
        }
    );
}
