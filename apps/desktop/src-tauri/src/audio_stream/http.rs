use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, BufRead, BufReader, Cursor, ErrorKind, Read, Seek, SeekFrom, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    thread,
};

use serde::Deserialize;
use voxi_domain::{AnnotationsV1, ConversationId, ScreenshotsV1};
use voxi_screen_capture::render::flatten_annotated_jpeg;

use super::{
    wav_cache::{ensure_cached_wav, lock_for_path, DecodeLockMap},
    AUDIO_CACHE_DIR, MAX_HEADER_LINES, MAX_HEADER_LINE_BYTES, READ_TIMEOUT, WRITE_TIMEOUT,
};

struct FileStreamResponse<'a> {
    status_line: &'a str,
    content_type: &'a str,
    allowed_origin: &'a str,
    cache_control: &'a str,
    content_range: Option<&'a str>,
    len: u64,
}

fn write_file_stream_response(
    stream: &mut TcpStream,
    method: &str,
    meta: FileStreamResponse<'_>,
    reader: &mut impl Read,
) -> io::Result<()> {
    let FileStreamResponse {
        status_line,
        content_type,
        allowed_origin,
        cache_control,
        content_range,
        len,
    } = meta;
    let range_headers = match content_range {
        Some(range) => format!("Accept-Ranges: bytes\r\nContent-Range: {range}\r\n"),
        None => String::new(),
    };
    let head = format!(
        "HTTP/1.1 {status_line}\r\n\
         Content-Type: {content_type}\r\n\
         {range_headers}\
         Content-Length: {len}\r\n\
         Cache-Control: {cache_control}\r\n\
         Access-Control-Allow-Origin: {allowed_origin}\r\n\
         Vary: Origin\r\n\
         Connection: close\r\n\
         \r\n"
    );
    stream.write_all(head.as_bytes())?;
    if method == "GET" {
        if let Err(err) = io::copy(reader, stream) {
            if !is_benign_disconnect(&err) {
                return Err(err);
            }
        }
    }
    Ok(())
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

pub(super) fn resolve_allowed_origin(origin_header: Option<&str>) -> String {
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

pub(super) fn handle_connection(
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

    let (raw_path, query_str) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target, None),
    };
    let request_raw_visual = query_str.is_some_and(|q| {
        q.split('&')
            .any(|pair| pair == "raw=1" || pair.eq_ignore_ascii_case("raw=true"))
    });
    let clean_path = raw_path.trim_matches('/');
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
            request_raw_visual,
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

    // Decode the sibling track concurrently only when its source FLAC exists and
    // it is neither cached nor already being prewarmed.
    let sibling_stem = if track_stem == "microphone" {
        "system"
    } else {
        "microphone"
    };
    let sibling_flac = data_root
        .join("recordings")
        .join(conv_id.to_string())
        .join(format!("{sibling_stem}.flac"));
    let sibling_cache = data_root
        .join(AUDIO_CACHE_DIR)
        .join(conv_id.to_string())
        .join(format!("{sibling_stem}.wav"));
    if sibling_flac.is_file() && fs::metadata(&sibling_cache).is_err() {
        static IN_FLIGHT_PREWARM: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
        let in_flight = IN_FLIGHT_PREWARM.get_or_init(|| Mutex::new(HashSet::new()));
        let claimed = {
            let mut set = in_flight.lock().unwrap_or_else(|e| e.into_inner());
            set.insert(sibling_cache.clone())
        };
        if claimed {
            let sib_lock = lock_for_path(locks, &sibling_cache);
            if sib_lock.try_lock().is_ok() {
                drop(sib_lock);
                let root = data_root.to_path_buf();
                let locks_clone = Arc::clone(locks);
                let cache_key = sibling_cache;
                thread::spawn(move || {
                    struct ReleasePrewarm(PathBuf);
                    impl Drop for ReleasePrewarm {
                        fn drop(&mut self) {
                            if let Some(m) = IN_FLIGHT_PREWARM.get() {
                                m.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
                            }
                        }
                    }
                    let _release = ReleasePrewarm(cache_key);
                    let _ = ensure_cached_wav(&root, conv_id, sibling_stem, &locks_clone);
                });
            } else {
                in_flight
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&sibling_cache);
            }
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
        if method == "GET" {
            file.seek(SeekFrom::Start(start))?;
        }
        let range_val = format!("bytes {start}-{end}/{total_len}");
        let mut limited = file.take(len);
        return write_file_stream_response(
            &mut stream,
            method,
            FileStreamResponse {
                status_line: "206 Partial Content",
                content_type: "audio/wav",
                allowed_origin,
                cache_control: "private, max-age=3600",
                content_range: Some(&range_val),
                len,
            },
            &mut limited,
        );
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

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum VisualSpoolEvent {
    Frame {
        id: String,
        file_name: String,
        #[serde(default)]
        annotations: AnnotationsV1,
    },
    Annotate {
        id: String,
        annotations: AnnotationsV1,
    },
    #[serde(other)]
    Other,
}

fn lookup_visual_redaction_annotations(
    data_root: &Path,
    conv_id: ConversationId,
    bucket: &str,
    filename: &str,
) -> Option<AnnotationsV1> {
    let conv_str = conv_id.to_string();
    match bucket {
        "screenshots" | "filmstrip" => {
            let meta_path = data_root
                .join("recordings")
                .join(&conv_str)
                .join("screenshots.json");
            let bytes = fs::read(&meta_path).ok()?;
            let doc = serde_json::from_slice::<ScreenshotsV1>(&bytes).ok()?;
            let expected_rel = format!("{bucket}/{filename}");
            let entry = doc.items.into_iter().find(|item| {
                item.relative_path == expected_rel
                    || item.filmstrip_path.as_deref() == Some(expected_rel.as_str())
                    || Path::new(&item.relative_path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        == Some(filename)
            })?;
            entry
                .annotations
                .has_redaction()
                .then_some(entry.annotations)
        }
        "spool-visual" => {
            let events_path = data_root
                .join("spool-visual")
                .join(&conv_str)
                .join("events.jsonl");
            let raw = fs::read_to_string(&events_path).ok()?;
            let mut target_id: Option<String> = None;
            let mut latest: Option<AnnotationsV1> = None;
            for line in raw.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(ev) = serde_json::from_str::<VisualSpoolEvent>(trimmed) else {
                    continue;
                };
                match ev {
                    VisualSpoolEvent::Frame {
                        id,
                        file_name,
                        annotations,
                    } if file_name == filename => {
                        target_id = Some(id);
                        latest = Some(annotations);
                    }
                    VisualSpoolEvent::Annotate { id, annotations }
                        if target_id.as_deref() == Some(id.as_str()) =>
                    {
                        latest = Some(annotations);
                    }
                    _ => {}
                }
            }
            latest.filter(AnnotationsV1::has_redaction)
        }
        _ => None,
    }
}

fn is_symlink_or_non_dir(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(meta) => meta.file_type().is_symlink() || !meta.is_dir(),
        Err(_) => true,
    }
}

#[allow(clippy::too_many_arguments)]
fn serve_visual_asset(
    stream: &mut TcpStream,
    method: &str,
    allowed_origin: &str,
    data_root: &Path,
    conv_id: ConversationId,
    bucket: &str,
    filename: &str,
    raw_requested: bool,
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

    let (bucket_dir, path) = match bucket {
        "screenshots" => {
            let dir = data_root
                .join("recordings")
                .join(conv_id.to_string())
                .join("screenshots");
            let file = dir.join(filename);
            (dir, file)
        }
        "filmstrip" => {
            let dir = data_root
                .join("recordings")
                .join(conv_id.to_string())
                .join("filmstrip");
            let file = dir.join(filename);
            (dir, file)
        }
        "spool-visual" => {
            let dir = data_root
                .join("spool-visual")
                .join(conv_id.to_string())
                .join("frames");
            let file = dir.join(filename);
            (dir, file)
        }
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

    // Reject symlinked bucket directories or leaf files before opening.
    if is_symlink_or_non_dir(&bucket_dir) {
        return send_text_error(
            stream,
            allowed_origin,
            404,
            "Not Found",
            "Screenshot not found",
        );
    }
    let leaf_meta = match fs::symlink_metadata(&path) {
        Ok(m) if !m.file_type().is_symlink() && m.is_file() => m,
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

    if !raw_requested {
        if let Some(annotations) =
            lookup_visual_redaction_annotations(data_root, conv_id, bucket, filename)
        {
            let Ok(raw_bytes) = fs::read(&path) else {
                return send_text_error(
                    stream,
                    allowed_origin,
                    404,
                    "Not Found",
                    "Screenshot not found",
                );
            };
            // Fail closed if redaction flattening fails — never leak unredacted pixels.
            let Ok(flattened) = flatten_annotated_jpeg(&raw_bytes, &annotations, None, 90) else {
                return send_text_error(
                    stream,
                    allowed_origin,
                    500,
                    "Internal Server Error",
                    "Failed to apply screenshot redaction",
                );
            };
            let len = flattened.len() as u64;
            let mut cursor = Cursor::new(flattened);
            return write_file_stream_response(
                stream,
                method,
                FileStreamResponse {
                    status_line: "200 OK",
                    content_type: "image/jpeg",
                    allowed_origin,
                    cache_control: "private, no-store",
                    content_range: None,
                    len,
                },
                &mut cursor,
            );
        }
    }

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
    let len = leaf_meta.len();
    let cache_control = if raw_requested {
        "private, no-store"
    } else {
        "private, no-cache"
    };

    write_file_stream_response(
        stream,
        method,
        FileStreamResponse {
            status_line: "200 OK",
            content_type,
            allowed_origin,
            cache_control,
            content_range: None,
            len,
        },
        &mut file,
    )
}

#[cfg(test)]
mod visual_redaction_tests {
    use std::net::TcpStream;

    use super::*;
    use crate::audio_stream::AudioStreamServer;
    use voxi_domain::{
        AnnotationItem, RedactStyle, ScreenshotEntry, ScreenshotInterval, ScreenshotStatus,
        ScreenshotTrigger,
    };
    use voxi_screen_capture::session::encode_rgba_to_jpeg;

    fn http_get(base_url: &str, suffix: &str) -> (String, Vec<u8>) {
        let full = format!("{base_url}{suffix}");
        let stripped = full.trim_start_matches("http://");
        let (host_port, req_path) = stripped.split_once('/').unwrap();
        let mut s = TcpStream::connect(host_port).unwrap();
        let req = format!(
            "GET /{req_path} HTTP/1.1\r\nHost: {host_port}\r\nOrigin: tauri://localhost\r\nConnection: close\r\n\r\n"
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = Vec::new();
        s.read_to_end(&mut resp).unwrap();
        let split = resp
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("HTTP header separator");
        let headers = String::from_utf8_lossy(&resp[..split]).into_owned();
        (headers, resp[split + 4..].to_vec())
    }

    #[test]
    fn serve_visual_asset_flattens_redactions_by_default_and_supports_raw_override() {
        let dir = tempfile::tempdir().unwrap();
        let conv_id = ConversationId::new();
        let shots_dir = dir
            .path()
            .join("recordings")
            .join(conv_id.to_string())
            .join("screenshots");
        fs::create_dir_all(&shots_dir).unwrap();

        // Bright white 64x64 image -> solid redaction paints top-left dark (<25).
        let white_rgba = vec![245_u8; 64 * 64 * 4];
        let raw_jpg = encode_rgba_to_jpeg(&white_rgba, 64, 64, 92).unwrap();
        fs::write(shots_dir.join("s_100.jpg"), &raw_jpg).unwrap();

        let doc = ScreenshotsV1::new(
            conv_id,
            vec![ScreenshotEntry {
                id: "s_100".to_owned(),
                timestamp_ms: 100,
                end_timestamp_ms: 200,
                intervals: vec![ScreenshotInterval {
                    start_ms: 100,
                    end_ms: 200,
                }],
                relative_path: "screenshots/s_100.jpg".to_owned(),
                filmstrip_path: None,
                width: 64,
                height: 64,
                app_name: None,
                window_title: None,
                trigger: ScreenshotTrigger::Manual,
                status: ScreenshotStatus::Promoted,
                score_bps: 10_000,
                pinned: true,
                caption: None,
                ocr_text: None,
                linked_turn_index: None,
                annotations: AnnotationsV1 {
                    schema_version: 1,
                    items: vec![AnnotationItem::Redact {
                        id: "r1".to_owned(),
                        x: 0.0,
                        y: 0.0,
                        w: 0.5,
                        h: 0.5,
                        style: RedactStyle::Solid,
                    }],
                },
            }],
        );
        fs::write(
            dir.path()
                .join("recordings")
                .join(conv_id.to_string())
                .join("screenshots.json"),
            serde_json::to_vec(&doc).unwrap(),
        )
        .unwrap();

        let server = AudioStreamServer::start(dir.path().to_path_buf()).unwrap();
        let (redacted_hdr, redacted_body) = http_get(
            server.base_url(),
            &format!("/{conv_id}/screenshots/s_100.jpg?v=1"),
        );
        assert!(redacted_hdr.contains("200 OK"));
        assert!(redacted_hdr.contains("Cache-Control: private, no-store"));
        let (w, h, rgba) = voxi_screen_capture::render::flatten_annotated_image(
            &redacted_body,
            &AnnotationsV1::default(),
            None,
        )
        .unwrap();
        assert_eq!((w, h), (64, 64));
        let px = |x: usize, y: usize, buf: &[u8]| buf[(y * 64 + x) * 4];
        assert!(
            px(8, 8, &rgba) < 25,
            "redacted top-left pixel should be dark"
        );
        assert!(
            px(56, 56, &rgba) > 200,
            "unredacted bottom-right pixel should remain bright"
        );

        let (raw_hdr, raw_body) = http_get(
            server.base_url(),
            &format!("/{conv_id}/screenshots/s_100.jpg?raw=1"),
        );
        assert!(raw_hdr.contains("200 OK"));
        assert!(raw_hdr.contains("Cache-Control: private, no-store"));
        let (_, _, rgba_raw) = voxi_screen_capture::render::flatten_annotated_image(
            &raw_body,
            &AnnotationsV1::default(),
            None,
        )
        .unwrap();
        assert!(
            px(8, 8, &rgba_raw) > 200,
            "raw=1 should return original unredacted bytes for annotator editing"
        );
        server.shutdown();
    }
}
