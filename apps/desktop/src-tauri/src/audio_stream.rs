use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufRead, BufReader, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, SystemTime},
};

use voxi_domain::ConversationId;

const READ_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_HEADER_LINES: usize = 64;
const MAX_HEADER_LINE_BYTES: u64 = 8192;
const AUDIO_CACHE_DIR: &str = "audio-cache";
const MAX_CACHED_CONVERSATIONS: usize = 4;
const MAX_ACTIVE_CONNECTIONS: usize = 32;

struct ActiveConnGuard(Arc<AtomicUsize>);
impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

type DecodeLockMap = Arc<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>>;

/// Embedded loopback-only HTTP/1.1 server streaming recording audio with Byte-Range support.
/// Decodes variable-blocksize FLAC tracks into cached PCM `.wav` on demand so macOS `WKWebView` /
/// AVFoundation (and Windows/Linux WebViews) report exact duration and support instant seeking.
pub struct AudioStreamServer {
    base_url: String,
    addr: SocketAddr,
    data_root: PathBuf,
    decode_locks: DecodeLockMap,
    stop: Arc<AtomicBool>,
}

impl AudioStreamServer {
    pub fn start(data_root: PathBuf) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Failed to bind loopback audio server: {e}"))?;
        let addr = listener
            .local_addr()
            .map_err(|e| format!("Failed to inspect audio server address: {e}"))?;
        let token = format!("{}-{}", ConversationId::new(), ConversationId::new());
        let base_url = format!("http://127.0.0.1:{}/{token}", addr.port());
        let stop = Arc::new(AtomicBool::new(false));
        let decode_locks: DecodeLockMap = Arc::new(Mutex::new(HashMap::new()));

        let stop_flag = Arc::clone(&stop);
        let expected_token = token;
        let server_root = data_root.clone();
        let server_locks = Arc::clone(&decode_locks);
        let active_conns = Arc::new(AtomicUsize::new(0));
        thread::Builder::new()
            .name("voxi-audio-http".to_owned())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stop_flag.load(Ordering::Acquire) {
                        break;
                    }
                    let Ok(stream) = stream else {
                        continue;
                    };
                    let mut acquired = false;
                    let mut cur = active_conns.load(Ordering::Acquire);
                    while cur < MAX_ACTIVE_CONNECTIONS {
                        match active_conns.compare_exchange_weak(
                            cur,
                            cur + 1,
                            Ordering::AcqRel,
                            Ordering::Acquire,
                        ) {
                            Ok(_) => {
                                acquired = true;
                                break;
                            }
                            Err(actual) => cur = actual,
                        }
                    }
                    if !acquired {
                        drop(stream);
                        continue;
                    }
                    let root = server_root.clone();
                    let tok = expected_token.clone();
                    let locks = Arc::clone(&server_locks);
                    let conns = Arc::clone(&active_conns);
                    let spawn_res = thread::Builder::new()
                        .name("voxi-audio-conn".to_owned())
                        .spawn(move || {
                            let _guard = ActiveConnGuard(conns);
                            let _ = handle_connection(stream, &root, &tok, &locks);
                        });
                    if spawn_res.is_err() {
                        active_conns.fetch_sub(1, Ordering::AcqRel);
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn audio HTTP server thread: {e}"))?;

        Ok(Self {
            base_url,
            addr,
            data_root,
            decode_locks,
            stop,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Pre-decodes both tracks (`microphone` & `system`) in parallel so clicking Play starts cleanly.
    pub fn prewarm(&self, conv_id: ConversationId) {
        for stem in ["microphone", "system"] {
            let root = self.data_root.clone();
            let locks = Arc::clone(&self.decode_locks);
            thread::spawn(move || {
                let _ = ensure_cached_wav(&root, conv_id, stem, &locks);
            });
        }
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
    }
}

impl Drop for AudioStreamServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Parses an RFC 7233 `Range: bytes=...` header against a file of `total_len` bytes.
pub fn parse_byte_range(range_header: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = range_header
        .trim()
        .strip_prefix("bytes=")?
        .split(',')
        .next()?
        .trim();
    let (start_str, end_str) = spec.split_once('-')?;

    if start_str.is_empty() {
        let suffix_len = end_str.trim().parse::<u64>().ok()?;
        if suffix_len == 0 {
            return None;
        }
        let clamped = suffix_len.min(total_len);
        return Some((total_len - clamped, total_len - 1));
    }

    let start = start_str.trim().parse::<u64>().ok()?;
    if start >= total_len {
        return None;
    }

    let end = if end_str.trim().is_empty() {
        total_len - 1
    } else {
        let parsed_end = end_str.trim().parse::<u64>().ok()?;
        if parsed_end < start {
            return None;
        }
        parsed_end.min(total_len - 1)
    };

    Some((start, end))
}

fn lock_for_path(locks: &DecodeLockMap, path: &Path) -> Arc<Mutex<()>> {
    let mut map = locks.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(
        map.entry(path.to_path_buf())
            .or_insert_with(|| Arc::new(Mutex::new(()))),
    )
}

fn prune_decode_locks(locks: &DecodeLockMap, keep_dir: Option<&Path>) {
    let mut map = locks.lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|path, lock| {
        keep_dir.is_some_and(|dir| path.starts_with(dir))
            || Arc::strong_count(lock) > 1
            || path.is_file()
    });
}

fn write_wav_header<W: Write>(
    writer: &mut W,
    sample_rate: u32,
    channels: u16,
    data_bytes: u32,
) -> io::Result<()> {
    let byte_rate = sample_rate
        .saturating_mul(u32::from(channels))
        .saturating_mul(2);
    let block_align = channels.saturating_mul(2);
    let riff_size = data_bytes.saturating_add(36);

    writer.write_all(b"RIFF")?;
    writer.write_all(&riff_size.to_le_bytes())?;
    writer.write_all(b"WAVE")?;
    writer.write_all(b"fmt ")?;
    writer.write_all(&16u32.to_le_bytes())?;
    writer.write_all(&1u16.to_le_bytes())?;
    writer.write_all(&channels.to_le_bytes())?;
    writer.write_all(&sample_rate.to_le_bytes())?;
    writer.write_all(&byte_rate.to_le_bytes())?;
    writer.write_all(&block_align.to_le_bytes())?;
    writer.write_all(&16u16.to_le_bytes())?;
    writer.write_all(b"data")?;
    writer.write_all(&data_bytes.to_le_bytes())
}

fn decode_flac_to_wav(src: &Path, dst: &Path) -> io::Result<()> {
    let parent = dst
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing cache directory"))?;
    fs::create_dir_all(parent)?;

    let mut reader = claxon::FlacReader::open(src)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("FLAC open: {e}")))?;
    let info = reader.streaminfo();
    let channels = info.channels as usize;
    let src_rate = info.sample_rate;
    if channels == 0 || src_rate == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid FLAC streaminfo",
        ));
    }
    let shift = info.bits_per_sample.saturating_sub(16);
    let downsample_2x = src_rate == 48_000;
    let out_rate = if downsample_2x { 24_000 } else { src_rate };

    let tmp_path = dst.with_extension("wav.tmp");
    let decode_result = (|| -> io::Result<()> {
        let mut writer = BufWriter::with_capacity(64 * 1024, File::create(&tmp_path)?);
        write_wav_header(&mut writer, out_rate, 1, 0)?;

        let mut data_bytes: u64 = 0;
        let mut pending_sample: Option<i16> = None;
        let mut block_reader = reader.blocks();
        let mut block_buf = Vec::new();
        let mut byte_buf = Vec::with_capacity(32 * 1024);

        loop {
            let next = block_reader.read_next_or_eof(block_buf).map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidData, format!("FLAC block: {e}"))
            })?;
            let Some(block) = next else {
                break;
            };
            if (block.channels() as usize) < channels {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "FLAC block channel count mismatch",
                ));
            }

            let frames = block.duration() as usize;
            byte_buf.clear();
            for frame_idx in 0..frames {
                let mut sum: i64 = 0;
                for ch in 0..channels {
                    let raw = block.sample(ch as u32, frame_idx as u32);
                    let s16 = if shift > 0 { raw >> shift } else { raw };
                    sum += i64::from(s16.clamp(i16::MIN as i32, i16::MAX as i32));
                }
                let mono = (sum / channels as i64) as i16;

                if downsample_2x {
                    match pending_sample.take() {
                        Some(prev) => {
                            let avg = ((i32::from(prev) + i32::from(mono)) / 2) as i16;
                            byte_buf.extend_from_slice(&avg.to_le_bytes());
                        }
                        None => {
                            pending_sample = Some(mono);
                        }
                    }
                } else {
                    byte_buf.extend_from_slice(&mono.to_le_bytes());
                }
            }

            if !byte_buf.is_empty() {
                data_bytes = data_bytes.saturating_add(byte_buf.len() as u64);
                writer.write_all(&byte_buf)?;
            }
            block_buf = block.into_buffer();
        }

        if let Some(last) = pending_sample.take() {
            data_bytes = data_bytes.saturating_add(2);
            writer.write_all(&last.to_le_bytes())?;
        }

        writer.flush()?;
        let mut file = writer.into_inner().map_err(|e| e.into_error())?;
        let clamped_bytes = u32::try_from(data_bytes).unwrap_or(u32::MAX - 36);
        file.seek(SeekFrom::Start(0))?;
        write_wav_header(&mut file, out_rate, 1, clamped_bytes)?;
        file.flush()?;
        drop(file);

        fs::rename(&tmp_path, dst)?;
        Ok(())
    })();
    if decode_result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    decode_result
}

fn prune_audio_cache(
    cache_root: &Path,
    keep: usize,
    protected_dir: Option<&Path>,
    locks: &DecodeLockMap,
) {
    let Ok(entries) = fs::read_dir(cache_root) else {
        return;
    };
    let active_dirs: std::collections::HashSet<PathBuf> = {
        let map = locks.lock().unwrap_or_else(|e| e.into_inner());
        map.iter()
            .filter(|(_, lock)| Arc::strong_count(lock) > 1)
            .filter_map(|(path, _)| path.parent().map(Path::to_path_buf))
            .collect()
    };
    let mut dirs: Vec<(SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            if !meta.is_dir() {
                return None;
            }
            let path = entry.path();
            if protected_dir.is_some_and(|p| p == path) || active_dirs.contains(&path) {
                return None;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((modified, path))
        })
        .collect();
    if dirs.len() < keep {
        return;
    }
    dirs.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, path) in dirs.into_iter().skip(keep.saturating_sub(1)) {
        let _ = fs::remove_dir_all(path);
    }
}

/// Ensures `<data_root>/audio-cache/<conv_id>/<track_stem>.wav` exists and is fresh for
/// `<data_root>/recordings/<conv_id>/<track_stem>.flac`. Public for verification & tests.
pub fn ensure_cached_wav(
    data_root: &Path,
    conv_id: ConversationId,
    track_stem: &str,
    locks: &DecodeLockMap,
) -> io::Result<PathBuf> {
    let src_path = data_root
        .join("recordings")
        .join(conv_id.to_string())
        .join(format!("{track_stem}.flac"));
    let src_meta = fs::metadata(&src_path)?;
    if !src_meta.is_file() || src_meta.len() == 0 {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Audio track not found",
        ));
    }

    let cache_root = data_root.join(AUDIO_CACHE_DIR);
    let cache_path = cache_root
        .join(conv_id.to_string())
        .join(format!("{track_stem}.wav"));

    let path_lock = lock_for_path(locks, &cache_path);
    let _guard = path_lock.lock().unwrap_or_else(|e| e.into_inner());

    if let Ok(cache_meta) = fs::metadata(&cache_path) {
        let src_mtime = src_meta.modified().ok();
        let cache_mtime = cache_meta.modified().ok();
        let fresh = match (src_mtime, cache_mtime) {
            (Some(s), Some(c)) => c >= s,
            _ => true,
        };
        if cache_meta.is_file() && cache_meta.len() > 44 && fresh {
            return Ok(cache_path);
        }
    }

    decode_flac_to_wav(&src_path, &cache_path)?;
    prune_audio_cache(
        &cache_root,
        MAX_CACHED_CONVERSATIONS,
        cache_path.parent(),
        locks,
    );
    prune_decode_locks(locks, cache_path.parent());
    Ok(cache_path)
}

fn is_benign_disconnect(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
    )
}

fn send_text_error(
    stream: &mut TcpStream,
    allowed_origin: &str,
    code: u16,
    reason: &str,
    msg: &str,
) -> io::Result<()> {
    let body = msg.as_bytes();
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Access-Control-Allow-Origin: {allowed_origin}\r\n\
         Vary: Origin\r\n\
         Connection: close\r\n\
         \r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)
}

fn resolve_allowed_origin(origin_header: Option<&str>) -> String {
    const DEFAULT_ORIGIN: &str = "tauri://localhost";
    let Some(raw) = origin_header.map(str::trim).filter(|s| !s.is_empty()) else {
        return DEFAULT_ORIGIN.to_owned();
    };
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return DEFAULT_ORIGIN.to_owned();
    }
    if matches!(
        raw,
        "tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost"
    ) {
        return raw.to_owned();
    }
    if let Ok(parsed) = reqwest::Url::parse(raw) {
        let no_extra = parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.query().is_none()
            && parsed.fragment().is_none()
            && matches!(parsed.path(), "" | "/");
        if no_extra {
            let scheme = parsed.scheme();
            let host = parsed.host_str().map(str::to_ascii_lowercase);
            let port = parsed.port();
            if matches!(scheme, "http" | "https")
                && matches!(host.as_deref(), Some("localhost" | "127.0.0.1"))
                && matches!(port, Some(1420 | 5173))
            {
                return format!("{scheme}://{}:{}", host.unwrap(), port.unwrap());
            }
        }
    }
    DEFAULT_ORIGIN.to_owned()
}

fn handle_connection(
    mut stream: TcpStream,
    data_root: &Path,
    expected_token: &str,
    locks: &DecodeLockMap,
) -> io::Result<()> {
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if (&mut reader)
        .take(MAX_HEADER_LINE_BYTES)
        .read_line(&mut request_line)?
        == 0
    {
        return Ok(());
    }

    let mut parts = request_line.split_whitespace();
    let Some(method) = parts.next() else {
        return send_text_error(
            &mut stream,
            "tauri://localhost",
            400,
            "Bad Request",
            "Missing HTTP method",
        );
    };
    let Some(target) = parts.next() else {
        return send_text_error(
            &mut stream,
            "tauri://localhost",
            400,
            "Bad Request",
            "Missing request target",
        );
    };

    let mut range_header: Option<String> = None;
    let mut origin_header: Option<String> = None;
    for _ in 0..MAX_HEADER_LINES {
        let mut line = String::new();
        if (&mut reader)
            .take(MAX_HEADER_LINE_BYTES)
            .read_line(&mut line)?
            == 0
        {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, val)) = trimmed.split_once(':') {
            if name.trim().eq_ignore_ascii_case("range") {
                range_header = Some(val.trim().to_owned());
            } else if name.trim().eq_ignore_ascii_case("origin") {
                origin_header = Some(val.trim().to_owned());
            }
        }
    }
    let allowed_origin_owned = resolve_allowed_origin(origin_header.as_deref());
    let allowed_origin = allowed_origin_owned.as_str();

    if method == "OPTIONS" {
        let head = format!(
            "HTTP/1.1 204 No Content\r\n\
             Access-Control-Allow-Origin: {allowed_origin}\r\n\
             Vary: Origin\r\n\
             Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\n\
             Access-Control-Allow-Headers: Range\r\n\
             Connection: close\r\n\
             \r\n"
        );
        return stream.write_all(head.as_bytes());
    }

    if method != "GET" && method != "HEAD" {
        return send_text_error(
            &mut stream,
            allowed_origin,
            405,
            "Method Not Allowed",
            "Method not allowed",
        );
    }

    let clean_path = target.split('?').next().unwrap_or(target).trim_matches('/');
    let mut segments = clean_path.split('/');
    let Some(token) = segments.next() else {
        return send_text_error(
            &mut stream,
            allowed_origin,
            403,
            "Forbidden",
            "Missing token",
        );
    };
    let Some(conv_str) = segments.next() else {
        return send_text_error(
            &mut stream,
            allowed_origin,
            400,
            "Bad Request",
            "Missing conversation id",
        );
    };
    let Some(seg3) = segments.next() else {
        return send_text_error(
            &mut stream,
            allowed_origin,
            400,
            "Bad Request",
            "Missing resource name",
        );
    };
    let seg4 = segments.next();
    if segments.next().is_some() {
        return send_text_error(
            &mut stream,
            allowed_origin,
            400,
            "Bad Request",
            "Unexpected path segment",
        );
    }

    if token != expected_token {
        return send_text_error(
            &mut stream,
            allowed_origin,
            403,
            "Forbidden",
            "Invalid session token",
        );
    }

    let Ok(conv_id) = ConversationId::parse(conv_str) else {
        return send_text_error(
            &mut stream,
            allowed_origin,
            400,
            "Bad Request",
            "Invalid conversation id",
        );
    };

    if let Some(filename) = seg4 {
        return serve_visual_asset(
            &mut stream,
            method,
            allowed_origin,
            data_root,
            conv_id,
            seg3,
            filename,
        );
    }

    let track_seg = seg3;

    let track_stem = match track_seg {
        "microphone.wav" | "microphone.flac" | "microphone" => "microphone",
        "system.wav" | "system.flac" | "system" => "system",
        _ => {
            return send_text_error(
                &mut stream,
                allowed_origin,
                400,
                "Bad Request",
                "Unknown audio track",
            )
        }
    };

    // Decode the sibling track concurrently only if not already locked/cached.
    let sibling_stem = if track_stem == "microphone" {
        "system"
    } else {
        "microphone"
    };
    let sibling_cache = data_root
        .join(AUDIO_CACHE_DIR)
        .join(conv_id.to_string())
        .join(format!("{sibling_stem}.wav"));
    if fs::metadata(&sibling_cache).is_err() {
        let sib_lock = lock_for_path(locks, &sibling_cache);
        if sib_lock.try_lock().is_ok() {
            drop(sib_lock);
            let root = data_root.to_path_buf();
            let locks_clone = Arc::clone(locks);
            thread::spawn(move || {
                let _ = ensure_cached_wav(&root, conv_id, sibling_stem, &locks_clone);
            });
        }
    }

    let wav_path = match ensure_cached_wav(data_root, conv_id, track_stem, locks) {
        Ok(path) => path,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return send_text_error(
                &mut stream,
                allowed_origin,
                404,
                "Not Found",
                "Audio track not found",
            );
        }
        Err(_) => {
            return send_text_error(
                &mut stream,
                allowed_origin,
                500,
                "Internal Server Error",
                "Failed to decode FLAC audio",
            );
        }
    };

    let mut file = match File::open(&wav_path) {
        Ok(f) => f,
        Err(_) => {
            return send_text_error(
                &mut stream,
                allowed_origin,
                404,
                "Not Found",
                "Cached audio missing",
            )
        }
    };
    let total_len = match file.metadata() {
        Ok(meta) if meta.is_file() && meta.len() > 44 => meta.len(),
        _ => {
            return send_text_error(
                &mut stream,
                allowed_origin,
                404,
                "Not Found",
                "Audio track is empty",
            )
        }
    };

    if let Some(range_str) = range_header {
        let Some((start, end)) = parse_byte_range(&range_str, total_len) else {
            let head = format!(
                "HTTP/1.1 416 Range Not Satisfiable\r\n\
                 Content-Range: bytes */{total_len}\r\n\
                 Content-Length: 0\r\n\
                 Access-Control-Allow-Origin: {allowed_origin}\r\n\
                 Vary: Origin\r\n\
                 Connection: close\r\n\
                 \r\n"
            );
            return stream.write_all(head.as_bytes());
        };

        let len = end - start + 1;
        let head = format!(
            "HTTP/1.1 206 Partial Content\r\n\
             Content-Type: audio/wav\r\n\
             Accept-Ranges: bytes\r\n\
             Content-Range: bytes {start}-{end}/{total_len}\r\n\
             Content-Length: {len}\r\n\
             Cache-Control: private, max-age=3600\r\n\
             Access-Control-Allow-Origin: {allowed_origin}\r\n\
             Vary: Origin\r\n\
             Connection: close\r\n\
             \r\n"
        );
        stream.write_all(head.as_bytes())?;

        if method == "GET" {
            file.seek(SeekFrom::Start(start))?;
            if let Err(err) = io::copy(&mut file.take(len), &mut stream) {
                if !is_benign_disconnect(&err) {
                    return Err(err);
                }
            }
        }
        return Ok(());
    }

    let head = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: audio/wav\r\n\
         Accept-Ranges: bytes\r\n\
         Content-Length: {total_len}\r\n\
         Cache-Control: private, max-age=3600\r\n\
         Access-Control-Allow-Origin: {allowed_origin}\r\n\
         Vary: Origin\r\n\
         Connection: close\r\n\
         \r\n"
    );
    stream.write_all(head.as_bytes())?;

    if method == "GET" {
        if let Err(err) = io::copy(&mut file, &mut stream) {
            if !is_benign_disconnect(&err) {
                return Err(err);
            }
        }
    }
    Ok(())
}

fn is_safe_image_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn image_content_type(filename: &str) -> Option<&'static str> {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        Some("image/jpeg")
    } else if lower.ends_with(".webp") {
        Some("image/webp")
    } else if lower.ends_with(".png") {
        Some("image/png")
    } else {
        None
    }
}

fn serve_visual_asset(
    stream: &mut TcpStream,
    method: &str,
    allowed_origin: &str,
    data_root: &Path,
    conv_id: ConversationId,
    bucket: &str,
    filename: &str,
) -> io::Result<()> {
    if !is_safe_image_filename(filename) {
        return send_text_error(
            stream,
            allowed_origin,
            400,
            "Bad Request",
            "Invalid image filename",
        );
    }
    let Some(content_type) = image_content_type(filename) else {
        return send_text_error(
            stream,
            allowed_origin,
            400,
            "Bad Request",
            "Unsupported image extension",
        );
    };

    let path = match bucket {
        "screenshots" => data_root
            .join("recordings")
            .join(conv_id.to_string())
            .join("screenshots")
            .join(filename),
        "filmstrip" => data_root
            .join("recordings")
            .join(conv_id.to_string())
            .join("filmstrip")
            .join(filename),
        "spool-visual" => data_root
            .join("spool-visual")
            .join(conv_id.to_string())
            .join("frames")
            .join(filename),
        _ => {
            return send_text_error(
                stream,
                allowed_origin,
                400,
                "Bad Request",
                "Unknown visual asset bucket",
            )
        }
    };

    let mut file = match File::open(&path) {
        Ok(f) => f,
        Err(_) => {
            return send_text_error(
                stream,
                allowed_origin,
                404,
                "Not Found",
                "Screenshot not found",
            )
        }
    };
    let len = match file.metadata() {
        Ok(m) if m.is_file() => m.len(),
        _ => {
            return send_text_error(
                stream,
                allowed_origin,
                404,
                "Not Found",
                "Screenshot not found",
            )
        }
    };

    let head = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {len}\r\n\
         Cache-Control: private, max-age=3600\r\n\
         Access-Control-Allow-Origin: {allowed_origin}\r\n\
         Vary: Origin\r\n\
         Connection: close\r\n\
         \r\n"
    );
    stream.write_all(head.as_bytes())?;
    if method == "GET" {
        if let Err(err) = io::copy(&mut file, stream) {
            if !is_benign_disconnect(&err) {
                return Err(err);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Valid 1-frame silent FLAC (16-bit mono 48kHz, 16 samples) verified by `claxon`.
    const TINY_VALID_FLAC: &[u8] = &[
        0x66, 0x4c, 0x61, 0x43, 0x80, 0x00, 0x00, 0x22, 0x00, 0x10, 0x00, 0x10, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x0b, 0xb8, 0x00, 0xf0, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xf8, 0x6a,
        0x08, 0x00, 0x0f, 0x0a, 0x00, 0x00, 0x00, 0x3e, 0x80,
    ];

    fn http_roundtrip(addr: SocketAddr, req: &str) -> (String, Vec<u8>) {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(req.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let split = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("HTTP response should contain header separator");
        let headers = String::from_utf8_lossy(&raw[..split]).into_owned();
        let body = raw[split + 4..].to_vec();
        (headers, body)
    }

    #[test]
    fn parses_valid_and_rejects_invalid_byte_ranges() {
        assert_eq!(parse_byte_range("bytes=0-1", 1000), Some((0, 1)));
        assert_eq!(parse_byte_range("bytes=0-", 1000), Some((0, 999)));
        assert_eq!(parse_byte_range("bytes=100-199", 1000), Some((100, 199)));
        assert_eq!(parse_byte_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(parse_byte_range("bytes=-50", 1000), Some((950, 999)));
        assert_eq!(parse_byte_range("bytes=1000-", 1000), None);
        assert_eq!(parse_byte_range("bytes=500-100", 1000), None);
        assert_eq!(parse_byte_range("bytes=-0", 1000), None);
        assert_eq!(parse_byte_range("items=0-10", 1000), None);
    }

    #[test]
    fn streams_decoded_wav_from_flac_over_loopback_http() {
        let tmp = tempfile::tempdir().unwrap();
        let conv_id = ConversationId::new();
        let dir = tmp.path().join("recordings").join(conv_id.to_string());
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("microphone.flac"), TINY_VALID_FLAC).unwrap();

        let server = AudioStreamServer::start(tmp.path().to_path_buf()).unwrap();
        let prefix = server
            .base_url()
            .trim_start_matches("http://")
            .split_once('/')
            .unwrap()
            .1
            .to_owned();

        // Wrong session token rejected with 403.
        let (bad_tok_hdr, _) = http_roundtrip(
            server.addr,
            &format!("GET /wrong/{conv_id}/microphone.wav HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
        );
        assert!(bad_tok_hdr.starts_with("HTTP/1.1 403"));

        // Path traversal rejected with 400.
        let (trav_hdr, _) = http_roundtrip(
            server.addr,
            &format!("GET /{prefix}/../secret/microphone.wav HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
        );
        assert!(trav_hdr.starts_with("HTTP/1.1 400"));

        // HEAD metadata probe triggers FLAC -> WAV decode and returns exact WAV Content-Length.
        let (head_hdr, head_body) = http_roundtrip(
            server.addr,
            &format!("HEAD /{prefix}/{conv_id}/microphone.wav HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
        );
        assert!(head_hdr.starts_with("HTTP/1.1 200 OK"));
        assert!(head_hdr.contains("Content-Type: audio/wav"));
        assert!(head_hdr.contains("Content-Length: 60"));
        assert!(head_body.is_empty());

        // Partial byte-range stream returns 206 with RIFF header.
        let (r_hdr, r_body) = http_roundtrip(
            server.addr,
            &format!(
                "GET /{prefix}/{conv_id}/microphone.wav HTTP/1.1\r\n\
                 Host: 127.0.0.1\r\n\
                 Range: bytes=0-11\r\n\r\n"
            ),
        );
        assert!(r_hdr.starts_with("HTTP/1.1 206 Partial Content"));
        assert!(r_hdr.contains("Content-Range: bytes 0-11/60"));
        assert_eq!(&r_body[..4], b"RIFF");
        assert_eq!(&r_body[8..12], b"WAVE");

        // Full GET returns 200 OK with complete decoded 24kHz PCM WAV (44 hdr + 16 data bytes = 60).
        let (full_hdr, full_body) = http_roundtrip(
            server.addr,
            &format!("GET /{prefix}/{conv_id}/microphone.wav HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
        );
        assert!(full_hdr.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(full_body.len(), 60);

        server.shutdown();
    }

    #[test]
    fn serves_screenshots_and_rejects_traversal_and_bad_tokens() {
        let tmp = tempfile::tempdir().unwrap();
        let conv_id = ConversationId::new();
        let shot_dir = tmp
            .path()
            .join("recordings")
            .join(conv_id.to_string())
            .join("screenshots");
        fs::create_dir_all(&shot_dir).unwrap();
        let fake_jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        fs::write(shot_dir.join("s_001000_001.jpg"), &fake_jpg).unwrap();

        let server = AudioStreamServer::start(tmp.path().to_path_buf()).unwrap();
        let prefix = server
            .base_url()
            .trim_start_matches("http://")
            .split_once('/')
            .unwrap()
            .1
            .to_owned();

        let (bad_tok, _) = http_roundtrip(
            server.addr,
            &format!("GET /wrong/{conv_id}/screenshots/s_001000_001.jpg HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
        );
        assert!(bad_tok.starts_with("HTTP/1.1 403"));

        let (trav, _) = http_roundtrip(
            server.addr,
            &format!("GET /{prefix}/{conv_id}/screenshots/..secret.jpg HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
        );
        assert!(trav.starts_with("HTTP/1.1 400"));

        let (head_hdr, head_body) = http_roundtrip(
            server.addr,
            &format!(
                "HEAD /{prefix}/{conv_id}/screenshots/s_001000_001.jpg HTTP/1.1\r\n\
                 Host: 127.0.0.1\r\n\
                 Origin: tauri://localhost\r\n\r\n"
            ),
        );
        assert!(head_hdr.starts_with("HTTP/1.1 200 OK"));
        assert!(head_hdr.contains("Content-Type: image/jpeg"));
        assert!(head_hdr.contains("Access-Control-Allow-Origin: tauri://localhost"));
        assert!(head_body.is_empty());

        let (get_hdr, get_body) = http_roundtrip(
            server.addr,
            &format!("GET /{prefix}/{conv_id}/screenshots/s_001000_001.jpg HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
        );
        assert!(get_hdr.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(get_body, fake_jpg);

        server.shutdown();
    }

    #[test]
    fn rejects_control_chars_paths_and_arbitrary_ports_in_origin() {
        assert_eq!(
            resolve_allowed_origin(Some("tauri://localhost")),
            "tauri://localhost"
        );
        assert_eq!(
            resolve_allowed_origin(Some("http://localhost:1420")),
            "http://localhost:1420"
        );
        assert_eq!(
            resolve_allowed_origin(Some("http://127.0.0.1:5173")),
            "http://127.0.0.1:5173"
        );
        // Bare CR, extra path/query, or arbitrary local port must fall back to default.
        assert_eq!(
            resolve_allowed_origin(Some("http://localhost:1420/\rX-Injected: 1")),
            "tauri://localhost"
        );
        assert_eq!(
            resolve_allowed_origin(Some("http://localhost:1420/evil?x=1")),
            "tauri://localhost"
        );
        assert_eq!(
            resolve_allowed_origin(Some("http://localhost:9999")),
            "tauri://localhost"
        );
        assert_eq!(
            resolve_allowed_origin(Some("https://evil.example")),
            "tauri://localhost"
        );
    }

    #[test]
    fn prune_audio_cache_skips_directories_with_active_decode_locks() {
        let tmp = tempfile::tempdir().unwrap();
        let cache_root = tmp.path().join(AUDIO_CACHE_DIR);
        let dir_old_locked = cache_root.join("conv-locked");
        let dir_old_free = cache_root.join("conv-free");
        let dir_new = cache_root.join("conv-new");
        fs::create_dir_all(&dir_old_locked).unwrap();
        fs::create_dir_all(&dir_old_free).unwrap();
        fs::create_dir_all(&dir_new).unwrap();

        let locks: DecodeLockMap = Arc::new(Mutex::new(HashMap::new()));
        let held_lock = lock_for_path(&locks, &dir_old_locked.join("microphone.wav"));
        assert_eq!(Arc::strong_count(&held_lock), 2);

        prune_audio_cache(&cache_root, 1, Some(&dir_new), &locks);
        assert!(dir_old_locked.is_dir());
        assert!(!dir_old_free.exists());
        assert!(dir_new.is_dir());
        drop(held_lock);
    }
}
