mod http;
#[cfg(test)]
mod tests;
mod wav_cache;

use std::{
    collections::HashMap,
    net::{SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use voxi_domain::ConversationId;

pub use http::parse_byte_range;
pub use wav_cache::ensure_cached_wav;

use self::{http::handle_connection, wav_cache::DecodeLockMap};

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
