mod fs;
mod pcm;
mod store;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use voxi_domain::{ConversationId, TrackRole};

pub use fs::{
    map_indexed_in_parallel, map_ordered_in_parallel, sync_directory, sync_file, DurableFs,
    StdDurableFs, StorageError,
};
pub use pcm::{AudioGap, CanonicalPcmBuffer, SegmentBoundary};

use self::pcm::{PartState, TrackGap};

pub struct SpoolStore<F: DurableFs> {
    pub(in crate::segment) root: PathBuf,
    pub(in crate::segment) conversation_id: ConversationId,
    pub(in crate::segment) fs: F,
    pub segment_frames: u64,
    pub(in crate::segment) next_index: HashMap<TrackRole, u64>,
    pub(in crate::segment) parts: HashMap<TrackRole, PartState>,
    pub(in crate::segment) published: HashSet<String>,
    /// Journal length before an append that failed and may have left a torn line.
    pub(in crate::segment) journal_repair_len: Option<u64>,
    /// Whether `self.root` has been synced after `journal.ndjson` was created.
    pub(in crate::segment) journal_dir_synced: bool,
    pub(in crate::segment) disk_warnings: Vec<String>,
    pub(in crate::segment) stopped: bool,
    /// Refused PCM frames are retried at most once per this many refused
    /// frames of a track (about one second of audio by default).
    pub rotation_retry_frames: u64,
    /// Largest refused span per track, in frames, that is replaced by
    /// silence once the track recovers. A larger span is never filled.
    pub max_gap_frames: u64,
    pub(in crate::segment) gaps: HashMap<TrackRole, TrackGap>,
    /// A buffer was rejected for its format; that audio is not a gap.
    pub(in crate::segment) format_rejected: bool,
}
