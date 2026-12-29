use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom, Write},
    net::TcpStream,
    path::Path,
    sync::Arc,
    thread,
};

use voxi_domain::ConversationId;

use super::{
    wav_cache::{ensure_cached_wav, lock_for_path, DecodeLockMap},
    AUDIO_CACHE_DIR, MAX_HEADER_LINES, MAX_HEADER_LINE_BYTES, READ_TIMEOUT, WRITE_TIMEOUT,
};

struct FileStreamResponse<'a> {
    status_line: &'a str,
    content_type: &'a str,
    allowed_origin: &'a str,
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
         Cache-Control: private, max-age=3600\r\n\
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

    write_file_stream_response(
        stream,
        method,
        FileStreamResponse {
            status_line: "200 OK",
            content_type,
            allowed_origin,
            content_range: None,
            len,
        },
        &mut file,
    )
}
