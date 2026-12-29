use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

use flacenc::{component::BitRepr, error::Verify};
use voxi_domain::{TimestampNs, TrackRole};

use super::fs::StorageError;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CanonicalPcmBuffer {
    pub samples: Vec<i16>,
    pub sample_rate_hz: u32,
    pub channels: u8,
}
impl CanonicalPcmBuffer {
    pub fn mono_48khz(samples: Vec<i16>) -> Self {
        Self {
            samples,
            sample_rate_hz: 48_000,
            channels: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SegmentBoundary {
    pub start: TimestampNs,
    pub end: TimestampNs,
}

/// The open staging `.part` of one track.
///
/// Frame counts live in memory so the capture path never stats the file, and
/// each append is a single write of whole frames.
pub(super) struct PartWriter {
    pub(super) file: File,
    pub(super) channels: u8,
    pub(super) staged_frames: u64,
    pub(super) unsynced_frames: u64,
}

/// Lifecycle of a track's current `.part` across a rotation.
pub(super) enum PartState {
    /// Accepting PCM appends.
    Staging(PartWriter),
    /// The staging writer has been closed and rotation is in progress before
    /// `<file>.flac.tmp` has been written; a pre-encode failure stays pending
    /// so `rotation_retry_frames` throttles retries instead of re-encoding on
    /// every capture callback.
    Rotating,
    /// The encoded FLAC stream is in `<file>.flac.tmp` and the PCM part is kept;
    /// a retried rotation must not re-encode it.
    Encoded { bytes: u64 },
    /// The FLAC stream is in place under its final name but not yet committed.
    /// The index has not advanced, so no PCM is staged until a retried
    /// rotation commits it; `journaled` records whether its commit line was
    /// appended, so a retry never writes a second one.
    Renamed { bytes: u64, journaled: bool },
}

/// Audio a track refused while it could not stage PCM.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct TrackGap {
    /// Refused frames not yet replaced by silence.
    pub(super) pending_frames: u64,
    /// Every refused frame of the recording, replaced by silence or not.
    pub(super) total_frames: u64,
    /// Refused frames since the last attempt to retry a pending rotation.
    pub(super) frames_since_retry: u64,
}

/// Frames of audio each track refused during the recording. They are
/// replaced by the same number of silent frames, so both tracks stay
/// time-aligned, but the audio itself is gone.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AudioGap {
    pub microphone_frames: u64,
    pub system_frames: u64,
}

/// `PCM0` magic, little-endian sample rate, channel count.
pub(super) const PCM_HEADER_LEN: usize = 9;

pub(super) fn validate_format(
    role: TrackRole,
    buffer: &CanonicalPcmBuffer,
) -> Result<(), StorageError> {
    let expected_channels = match role {
        TrackRole::System => 2,
        TrackRole::Microphone => 1,
    };
    if buffer.sample_rate_hz != 48_000
        || buffer.channels != expected_channels
        || buffer.samples.len() % usize::from(buffer.channels) != 0
    {
        return Err(StorageError::InvalidPcmFormat(format!(
            "{role:?} requires 48 kHz/{expected_channels} channels"
        )));
    }
    Ok(())
}

pub(super) fn read_staged_pcm(path: &Path) -> Result<(u32, u8, Vec<i16>), StorageError> {
    let bytes = fs::read(path)?;
    if bytes.len() < PCM_HEADER_LEN || &bytes[..4] != b"PCM0" {
        return Err(StorageError::InvalidSegment(path.display().to_string()));
    }
    let sample_rate_hz = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let channels = bytes[8];
    if channels == 0 || (bytes.len() - PCM_HEADER_LEN) % (2 * usize::from(channels)) != 0 {
        return Err(StorageError::InvalidSegment(path.display().to_string()));
    }
    let samples = bytes[PCM_HEADER_LEN..]
        .chunks_exact(2)
        .map(|sample| i16::from_le_bytes([sample[0], sample[1]]))
        .collect();
    Ok((sample_rate_hz, channels, samples))
}

pub(super) fn encode_flac(
    samples: &[i16],
    sample_rate_hz: u32,
    channels: u8,
) -> Result<Vec<u8>, StorageError> {
    if channels == 0 || samples.is_empty() {
        return Err(StorageError::Encode(
            "cannot encode empty PCM stream".into(),
        ));
    }
    if samples.len() % usize::from(channels) != 0 {
        return Err(StorageError::Encode(
            "sample count is not interleaved by channel".into(),
        ));
    }
    let frames = samples.len() / usize::from(channels);
    let mut encoder = flacenc::config::Encoder::default();
    // Fixed-size FLAC blocks. Using the full stream length used to set
    // block_size to minutes of 48 kHz audio, which exceeds flacenc's
    // MAX_BLOCK_SIZE (32767) and failed every stop after ~0.7s of capture.
    encoder.block_size = frames.clamp(
        flacenc::constant::MIN_BLOCK_SIZE,
        flacenc::constant::DEFAULT_BLOCK_SIZE,
    );
    let config = encoder
        .into_verified()
        .map_err(|error| StorageError::Encode(format!("{error:?}")))?;
    let signal: Vec<i32> = samples.iter().copied().map(i32::from).collect();
    let source = flacenc::source::MemSource::from_samples(
        &signal,
        usize::from(channels),
        16,
        sample_rate_hz as usize,
    );
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|error| StorageError::Encode(format!("{error:?}")))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|error| StorageError::Encode(format!("{error:?}")))?;
    Ok(sink.as_slice().to_vec())
}

pub(super) fn zero_boundary() -> SegmentBoundary {
    SegmentBoundary {
        start: TimestampNs(0),
        end: TimestampNs(0),
    }
}

pub(super) fn role_name(role: TrackRole) -> &'static str {
    match role {
        TrackRole::Microphone => "microphone",
        TrackRole::System => "system",
    }
}

/// Opens the staging part for appends. A new part gets the `PCM0` header; a
/// part left by an earlier failed rotation is resumed only if its header
/// matches the buffer format and it holds whole frames.
pub(super) fn open_part(
    path: &Path,
    buffer: &CanonicalPcmBuffer,
) -> Result<PartWriter, StorageError> {
    let mut header = Vec::with_capacity(PCM_HEADER_LEN);
    header.extend_from_slice(b"PCM0");
    header.extend_from_slice(&buffer.sample_rate_hz.to_le_bytes());
    header.push(buffer.channels);
    let mut create_options = OpenOptions::new();
    create_options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        create_options.mode(0o600);
    }
    match create_options.open(path) {
        Ok(mut file) => {
            if let Err(error) = file.write_all(&header) {
                drop(file);
                let _ = fs::remove_file(path);
                return Err(error.into());
            }
            Ok(PartWriter {
                file,
                channels: buffer.channels,
                staged_frames: 0,
                unsynced_frames: 0,
            })
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let mut file = OpenOptions::new().read(true).write(true).open(path)?;
            let invalid = || StorageError::InvalidSegment(path.display().to_string());
            let bytes = file.metadata()?.len();
            let frame_bytes = 2 * u64::from(buffer.channels);
            if bytes < PCM_HEADER_LEN as u64 || (bytes - PCM_HEADER_LEN as u64) % frame_bytes != 0 {
                return Err(invalid());
            }
            let mut existing = [0_u8; PCM_HEADER_LEN];
            file.read_exact(&mut existing)?;
            if existing[..] != header[..] {
                return Err(invalid());
            }
            file.seek(SeekFrom::End(0))?;
            let staged_frames = (bytes - PCM_HEADER_LEN as u64) / frame_bytes;
            Ok(PartWriter {
                file,
                channels: buffer.channels,
                staged_frames,
                // Durability of the resumed bytes is unknown; count them as unsynced.
                unsynced_frames: staged_frames,
            })
        }
        Err(error) => Err(error.into()),
    }
}
