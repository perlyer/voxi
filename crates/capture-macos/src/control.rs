use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering},
        mpsc::{sync_channel, Receiver, SyncSender, TrySendError},
        Arc,
    },
};

use voxi_capture_api::{rms_f32, store_level, CaptureEvent, CaptureSink, PcmFrame};
use voxi_domain::{TimestampNs, TrackRole};

pub(crate) const QUEUE_CAPACITY: usize = 256;
pub(crate) const CONTROL_QUEUE_CAPACITY: usize = 16;
const CONTROL_SLOT_COUNT: usize = 10;
const BARRIER_FRAME_CAPACITY: usize = 256;
const CONTROL_SLOT_PENDING: u64 = 1 << 63;
pub(crate) const ROLE_SYSTEM: u32 = 1;
pub(crate) const ROLE_MICROPHONE: u32 = 2;
pub(crate) const EVENT_PERMISSION_DENIED: u32 = 1;
pub(crate) const EVENT_DEVICE_CHANGED: u32 = 2;
pub(crate) const EVENT_FORMAT_CHANGED: u32 = 3;
pub(crate) const EVENT_GAP: u32 = 4;
pub(crate) const EVENT_FATAL: u32 = 5;
pub(crate) const EVENT_DEVICE_OBSERVED: u32 = 6;

pub(crate) enum Handoff {
    Pcm { frame: PcmFrame, generation: u64 },
    Shutdown,
}

#[derive(Clone, Copy)]
pub(crate) struct ControlEvent {
    pub(crate) kind: u32,
    pub(crate) role: u32,
    pub(crate) timestamp_ns: u64,
    pub(crate) detail: u32,
    pub(crate) channels: u32,
    pub(crate) generation: u64,
}

pub(crate) struct GenerationGate {
    active_generation: u64,
    delivered_boundary: Option<u64>,
    pending_microphone: BTreeMap<u64, VecDeque<PcmFrame>>,
    pending_frames: usize,
    failed_closed: bool,
    pub(crate) dropped_microphone_frames: Arc<AtomicU64>,
    pub(crate) system_level: Arc<AtomicU32>,
    pub(crate) microphone_level: Arc<AtomicU32>,
}

impl GenerationGate {
    pub(crate) fn new(
        dropped_microphone_frames: Arc<AtomicU64>,
        system_level: Arc<AtomicU32>,
        microphone_level: Arc<AtomicU32>,
    ) -> Self {
        Self {
            active_generation: 1,
            delivered_boundary: None,
            pending_microphone: BTreeMap::new(),
            pending_frames: 0,
            failed_closed: false,
            dropped_microphone_frames,
            system_level,
            microphone_level,
        }
    }

    pub(crate) fn push_pcm(&mut self, sink: &dyn CaptureSink, frame: PcmFrame, generation: u64) {
        if frame.role != TrackRole::Microphone {
            store_level(&self.system_level, rms_f32(&frame.samples));
            sink.push_pcm(frame);
        } else if self.failed_closed {
            self.count_dropped_microphone_frames(1);
        } else if generation < self.active_generation {
            // A late old callback must never cross a segment boundary: drop it.
        } else if generation == self.active_generation {
            store_level(&self.microphone_level, rms_f32(&frame.samples));
            sink.push_pcm(frame);
        } else {
            if self.pending_frames == BARRIER_FRAME_CAPACITY {
                self.latch_failed_closed(sink, 1);
                return;
            }
            self.pending_microphone
                .entry(generation)
                .or_default()
                .push_back(frame);
            self.pending_frames += 1;
        }
    }

    pub(crate) fn push_event(&mut self, sink: &dyn CaptureSink, event: ControlEvent) {
        let capture_event = event.into_capture_event();
        if let Some(event) = capture_event {
            sink.push_event(event);
        }
        if event.role == ROLE_MICROPHONE && !self.failed_closed {
            match event.kind {
                EVENT_DEVICE_CHANGED => {
                    if event.generation == self.active_generation + 1 {
                        self.delivered_boundary = Some(event.generation);
                    }
                }
                EVENT_GAP
                    if event.detail != 0 && self.delivered_boundary == Some(event.generation) =>
                {
                    self.active_generation = event.generation;
                    self.delivered_boundary = None;
                }
                _ => {}
            }
            self.release_ready(sink);
        }
    }

    pub(crate) fn release_ready(&mut self, sink: &dyn CaptureSink) {
        let ready: Vec<u64> = self
            .pending_microphone
            .keys()
            .copied()
            .take_while(|generation| *generation <= self.active_generation)
            .collect();
        for generation in ready {
            if let Some(mut frames) = self.pending_microphone.remove(&generation) {
                while let Some(frame) = frames.pop_front() {
                    self.pending_frames -= 1;
                    store_level(&self.microphone_level, rms_f32(&frame.samples));
                    sink.push_pcm(frame);
                }
            }
        }
    }

    fn fail_closed(&mut self, sink: &dyn CaptureSink) {
        self.latch_failed_closed(sink, 0);
    }

    pub(crate) fn latch_failed_closed(&mut self, sink: &dyn CaptureSink, rejected_frames: usize) {
        if self.failed_closed {
            self.count_dropped_microphone_frames(rejected_frames);
            return;
        }
        self.failed_closed = true;
        self.count_dropped_microphone_frames(self.pending_frames + rejected_frames);
        self.pending_microphone.clear();
        self.pending_frames = 0;
        sink.push_event(CaptureEvent::Fatal { code: 10 });
    }

    fn count_dropped_microphone_frames(&self, frames: usize) {
        self.dropped_microphone_frames
            .fetch_add(frames as u64, Ordering::Release);
    }
}

impl ControlEvent {
    fn slot_index(self) -> Option<usize> {
        let role_offset = match self.role {
            ROLE_SYSTEM => 0,
            ROLE_MICROPHONE => 1,
            _ => {
                return match self.kind {
                    EVENT_PERMISSION_DENIED => Some(0),
                    EVENT_FATAL => Some(1),
                    _ => None,
                }
            }
        };
        match self.kind {
            EVENT_PERMISSION_DENIED => Some(0),
            EVENT_FATAL => Some(1),
            EVENT_DEVICE_CHANGED => Some(2 + role_offset),
            EVENT_FORMAT_CHANGED => Some(4 + role_offset),
            EVENT_GAP => Some(6 + role_offset),
            EVENT_DEVICE_OBSERVED => Some(8 + role_offset),
            _ => None,
        }
    }

    pub(crate) fn track_role(self) -> Option<TrackRole> {
        match self.role {
            ROLE_SYSTEM => Some(TrackRole::System),
            ROLE_MICROPHONE => Some(TrackRole::Microphone),
            _ => None,
        }
    }

    pub(crate) fn into_capture_event(self) -> Option<CaptureEvent> {
        match self.kind {
            EVENT_PERMISSION_DENIED => Some(CaptureEvent::PermissionDenied),
            EVENT_DEVICE_OBSERVED => Some(CaptureEvent::DeviceObserved {
                role: self.track_role()?,
                endpoint_id: self.detail,
            }),
            EVENT_DEVICE_CHANGED => Some(CaptureEvent::DeviceChanged {
                role: self.track_role()?,
                endpoint_id: self.detail,
            }),
            EVENT_FORMAT_CHANGED => Some(CaptureEvent::FormatChanged {
                role: self.track_role()?,
                sample_rate: self.detail,
                channels: self.channels,
            }),
            EVENT_GAP => Some(CaptureEvent::Gap {
                role: self.track_role()?,
                timestamp_ns: TimestampNs(self.timestamp_ns),
            }),
            EVENT_FATAL => Some(CaptureEvent::Fatal { code: self.detail }),
            _ => None,
        }
    }
}

struct ControlSlot {
    kind: u32,
    role: u32,
    state: AtomicU64,
}

impl ControlSlot {
    pub(crate) fn new(kind: u32, role: u32) -> Self {
        Self {
            kind,
            role,
            state: AtomicU64::new(0),
        }
    }

    // Each slot has a fixed kind/role, so all event data needed by CaptureEvent fits in one
    // atomic word. The callback is wait-free: one swap keeps the latest repetition.
    fn replace(&self, event: ControlEvent) -> Option<bool> {
        let payload = match self.kind {
            EVENT_PERMISSION_DENIED => 0,
            EVENT_DEVICE_OBSERVED | EVENT_DEVICE_CHANGED => u64::from(event.detail),
            EVENT_FORMAT_CHANGED if event.channels < (1 << 31) => {
                u64::from(event.detail) | (u64::from(event.channels) << 32)
            }
            EVENT_GAP if event.timestamp_ns < CONTROL_SLOT_PENDING => event.timestamp_ns,
            EVENT_FATAL => u64::from(event.detail),
            _ => return None,
        };
        let previous = self
            .state
            .swap(CONTROL_SLOT_PENDING | payload, Ordering::AcqRel);
        Some(previous & CONTROL_SLOT_PENDING != 0)
    }

    fn take(&self) -> Option<ControlEvent> {
        let state = self.state.swap(0, Ordering::AcqRel);
        if state & CONTROL_SLOT_PENDING == 0 {
            return None;
        }
        let payload = state & !CONTROL_SLOT_PENDING;
        Some(ControlEvent {
            kind: self.kind,
            role: self.role,
            timestamp_ns: if self.kind == EVENT_GAP { payload } else { 0 },
            detail: if matches!(
                self.kind,
                EVENT_DEVICE_OBSERVED | EVENT_DEVICE_CHANGED | EVENT_FORMAT_CHANGED | EVENT_FATAL
            ) {
                payload as u32
            } else {
                0
            },
            channels: if self.kind == EVENT_FORMAT_CHANGED {
                (payload >> 32) as u32
            } else {
                0
            },
            generation: 0,
        })
    }
}

pub(crate) struct ControlMailbox {
    sender: SyncSender<ControlEvent>,
    barrier_sender: SyncSender<ControlEvent>,
    slots: [ControlSlot; CONTROL_SLOT_COUNT],
    coalesced_repetitions: AtomicU64,
    latest_loss: AtomicU64,
    pub(crate) dropped_events: AtomicU64,
    barrier_overflow: AtomicU64,
}

impl ControlMailbox {
    pub(crate) fn bounded(
        capacity: usize,
    ) -> (Arc<Self>, Receiver<ControlEvent>, Receiver<ControlEvent>) {
        let (sender, receiver) = sync_channel(capacity);
        // Boundaries have their own preallocated lane; diagnostics cannot consume this pair.
        let (barrier_sender, barrier_receiver) = sync_channel(CONTROL_QUEUE_CAPACITY);
        let mailbox = Arc::new(Self {
            sender,
            barrier_sender,
            slots: std::array::from_fn(|index| match index {
                0 => ControlSlot::new(EVENT_PERMISSION_DENIED, 0),
                1 => ControlSlot::new(EVENT_FATAL, 0),
                2 => ControlSlot::new(EVENT_DEVICE_CHANGED, ROLE_SYSTEM),
                3 => ControlSlot::new(EVENT_DEVICE_CHANGED, ROLE_MICROPHONE),
                4 => ControlSlot::new(EVENT_FORMAT_CHANGED, ROLE_SYSTEM),
                5 => ControlSlot::new(EVENT_FORMAT_CHANGED, ROLE_MICROPHONE),
                6 => ControlSlot::new(EVENT_GAP, ROLE_SYSTEM),
                7 => ControlSlot::new(EVENT_GAP, ROLE_MICROPHONE),
                8 => ControlSlot::new(EVENT_DEVICE_OBSERVED, ROLE_SYSTEM),
                9 => ControlSlot::new(EVENT_DEVICE_OBSERVED, ROLE_MICROPHONE),
                _ => unreachable!(),
            }),
            coalesced_repetitions: AtomicU64::new(0),
            latest_loss: AtomicU64::new(0),
            dropped_events: AtomicU64::new(0),
            barrier_overflow: AtomicU64::new(0),
        });
        (mailbox, receiver, barrier_receiver)
    }

    pub(crate) fn try_push(&self, event: ControlEvent) {
        // Route only true microphone generation-handoff barriers into the bounded barrier lane;
        // system output device changes and routine runtime gaps (detail == 0) belong on the
        // coalescing lane so they can never overflow barriers and fail-close microphone capture.
        let is_microphone_barrier = event.role == ROLE_MICROPHONE
            && event.generation > 1
            && (event.kind == EVENT_DEVICE_CHANGED
                || (event.kind == EVENT_GAP && event.detail != 0));
        if is_microphone_barrier {
            if self.barrier_sender.try_send(event).is_err() {
                self.dropped_events.fetch_add(1, Ordering::Release);
                self.barrier_overflow.store(1, Ordering::Release);
            }
            return;
        }
        match self.sender.try_send(event) {
            Ok(()) => {}
            Err(TrySendError::Full(event)) => {
                self.dropped_events.fetch_add(1, Ordering::Release);
                let Some(index) = event.slot_index() else {
                    return;
                };
                if self.slots[index].replace(event) == Some(true) {
                    let microphone_bit = u64::from(event.role == ROLE_MICROPHONE) << 63;
                    self.latest_loss.store(
                        microphone_bit | (event.timestamp_ns & !CONTROL_SLOT_PENDING),
                        Ordering::Relaxed,
                    );
                    self.coalesced_repetitions.fetch_add(1, Ordering::Release);
                }
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    fn take_coalesced(&self) -> impl Iterator<Item = ControlEvent> + '_ {
        self.slots.iter().filter_map(ControlSlot::take)
    }

    pub(crate) fn take_loss(&self) -> Option<(TrackRole, TimestampNs)> {
        if self.coalesced_repetitions.swap(0, Ordering::AcqRel) == 0 {
            return None;
        }
        let loss = self.latest_loss.load(Ordering::Acquire);
        let role = if loss & CONTROL_SLOT_PENDING != 0 {
            TrackRole::Microphone
        } else {
            TrackRole::System
        };
        Some((role, TimestampNs(loss & !CONTROL_SLOT_PENDING)))
    }

    pub(crate) fn barrier_failed(&self) -> bool {
        self.barrier_overflow.load(Ordering::Acquire) != 0
    }
}

pub(crate) fn drain_controls(
    sink: &dyn CaptureSink,
    receiver: &Receiver<ControlEvent>,
    barrier_receiver: &Receiver<ControlEvent>,
    mailbox: &ControlMailbox,
    gate: &mut GenerationGate,
) {
    if mailbox.barrier_failed() {
        gate.fail_closed(sink);
    }
    while let Ok(event) = receiver.try_recv() {
        gate.push_event(sink, event);
    }
    for event in mailbox.take_coalesced() {
        gate.push_event(sink, event);
    }
    while let Ok(event) = barrier_receiver.try_recv() {
        gate.push_event(sink, event);
    }
    if let Some((role, timestamp_ns)) = mailbox.take_loss() {
        sink.push_event(CaptureEvent::Overrun { role, timestamp_ns });
    }
}
