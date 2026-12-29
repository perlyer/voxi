use super::{
    http::resolve_allowed_origin,
    wav_cache::{lock_for_path, prune_audio_cache},
    *,
};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
};

/// Valid 1-frame silent FLAC (16-bit mono 48kHz, 16 samples) verified by `claxon`.
const TINY_VALID_FLAC: &[u8] = &[
    0x66, 0x4c, 0x61, 0x43, 0x80, 0x00, 0x00, 0x22, 0x00, 0x10, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x0b, 0xb8, 0x00, 0xf0, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xf8, 0x6a, 0x08, 0x00, 0x0f,
    0x0a, 0x00, 0x00, 0x00, 0x3e, 0x80,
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
        &format!(
            "GET /wrong/{conv_id}/screenshots/s_001000_001.jpg HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        ),
    );
    assert!(bad_tok.starts_with("HTTP/1.1 403"));

    let (trav, _) = http_roundtrip(
        server.addr,
        &format!(
            "GET /{prefix}/{conv_id}/screenshots/..secret.jpg HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        ),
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
