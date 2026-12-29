//! Crash-safe, append-only on-disk recording spool.

mod disk_budget;
mod journal;
mod recovery;
mod seal;
mod segment;

pub use disk_budget::{
    DiskBudget, DiskBudgetState, FreeSpaceProvider, SystemFreeSpaceProvider, GIB, MIB,
};
pub use recovery::{recover_all, seal_recovered, RecoveredConversation, RecoveryState};
pub use seal::{open_regular_no_follow, HashingReader, SealedConversation};
pub use segment::{
    map_indexed_in_parallel, map_ordered_in_parallel, sync_directory, sync_file, AudioGap,
    CanonicalPcmBuffer, DurableFs, SegmentBoundary, SpoolStore, StdDurableFs, StorageError,
};
