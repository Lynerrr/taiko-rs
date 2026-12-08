//! Background sync of local osu!taiko `.osu` files requested by the server (`wanted-charts/1`).
//!
//! Once per signed-in session (after the library scan finishes), asks the server for recent
//! ranked/loved osu!taiko `(set_id, md5)` pairs missing from the Journey pool, filters the local
//! library in memory by `set_id`, and silently uploads up to `MAX_UPLOADS_PER_SESSION` matching
//! `.osu` files on a background thread.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::download;
use crate::library;
use crate::online::{self, Reply, Request};

/// Maximum raw `.osu` chart size accepted by the server (512 KiB).
pub const MAX_CONTRIBUTE_BYTES: usize = 512 * 1024;

/// Maximum charts uploaded in a single game session.
pub const MAX_UPLOADS_PER_SESSION: usize = 8;

/// Lightweight snapshot of one eligible local `.osu` chart for the background worker.
#[derive(Debug, Clone)]
pub struct LocalCandidate {
    pub set_id: u32,
    pub path: PathBuf,
}

/// Per-session state tracking whether the server supports `wanted-charts/1` and whether this
/// session's background sync has already been launched.
#[derive(Debug, Default)]
pub struct WantedChartsSync {
    supported: bool,
    started: bool,
}

impl WantedChartsSync {
    pub fn set_supported(&mut self, supported: bool) {
        self.supported = supported;
    }

    pub fn reset(&mut self) {
        self.supported = false;
        self.started = false;
    }

    /// Launches the one-shot background sync if the server advertises `wanted-charts/1`, the
    /// player is signed in, the library scan is idle, and this session hasn't synced yet.
    pub fn maybe_start(
        &mut self,
        server: &str,
        token: &str,
        library: &[library::Entry],
        scanning: bool,
    ) -> bool {
        if !self.supported || self.started || scanning || token.is_empty() || library.is_empty() {
            return false;
        }
        let candidates = collect_candidates(library);
        self.started = true;
        if candidates.is_empty() {
            return false;
        }
        let server = server.to_owned();
        let token = token.to_owned();
        let _ = std::thread::Builder::new()
            .name("wanted-charts".into())
            .spawn(move || {
                let _ = sync_once(&server, &token, &candidates);
            });
        true
    }
}

/// Collects eligible native osu!taiko `.osu` entries from `library` without touching disk.
pub fn collect_candidates(library: &[library::Entry]) -> Vec<LocalCandidate> {
    library
        .iter()
        .filter_map(|entry| {
            if entry.is_tja()
                || entry.is_own()
                || entry.meta.mode != 1
                || entry.size == 0
                || entry.size > MAX_CONTRIBUTE_BYTES as u64
            {
                return None;
            }
            let set_id = entry.meta.set_id?;
            Some(LocalCandidate {
                set_id,
                path: entry.path.clone(),
            })
        })
        .collect()
}

/// Executes one wanted-charts sync round against `server`. Returns the number of charts accepted.
pub fn sync_once(server: &str, token: &str, candidates: &[LocalCandidate]) -> usize {
    if candidates.is_empty() || token.is_empty() {
        return 0;
    }
    let wanted = match online::call(
        server,
        Request::WantedCharts {
            token: token.to_owned(),
        },
    ) {
        Ok(Reply::WantedCharts(list)) if !list.is_empty() => list,
        _ => return 0,
    };

    let mut wanted_by_set: HashMap<u32, HashSet<String>> = HashMap::new();
    for (set_id, md5) in wanted {
        wanted_by_set
            .entry(set_id)
            .or_default()
            .insert(md5.to_ascii_lowercase());
    }

    let mut uploaded = 0usize;
    for candidate in candidates {
        if uploaded >= MAX_UPLOADS_PER_SESSION {
            break;
        }
        if !wanted_by_set.contains_key(&candidate.set_id) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&candidate.path) else {
            continue;
        };
        if bytes.is_empty() || bytes.len() > MAX_CONTRIBUTE_BYTES {
            continue;
        }
        let md5 = download::md5_hex(&bytes);
        let is_wanted = wanted_by_set
            .get_mut(&candidate.set_id)
            .is_some_and(|set| set.remove(&md5));
        if !is_wanted {
            continue;
        }
        let osu_b64 = download::base64_encode(&bytes);
        match online::call(
            server,
            Request::ContributeChart {
                token: token.to_owned(),
                md5,
                osu_b64,
            },
        ) {
            Ok(Reply::ChartAccepted) => {
                uploaded += 1;
            }
            Err(error) if online::is_unreachable(&error) => break,
            _ => {}
        }
    }
    uploaded
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;

    fn spawn_mock_server(
        wanted: Vec<(u32, String)>,
    ) -> (String, Arc<Mutex<Vec<String>>>, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let received = Arc::new(Mutex::new(Vec::new()));
        let rec_clone = received.clone();
        let handle = std::thread::spawn(move || {
            listener.set_nonblocking(false).unwrap();
            // Accept up to 8 connections or until listener times out.
            for stream in listener.incoming().take(16) {
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    continue;
                }
                rec_clone.lock().unwrap().push(line.clone());
                let reply = if line.contains("\"WantedCharts\"") {
                    Reply::WantedCharts(wanted.clone())
                } else if line.contains("\"ContributeChart\"") {
                    Reply::ChartAccepted
                } else {
                    Reply::Error("unexpected".into())
                };
                let mut out = serde_json::to_string(&reply).unwrap();
                out.push('\n');
                let _ = stream.write_all(out.as_bytes());
                if line.contains("\"ContributeChart\"") || wanted.is_empty() {
                    break;
                }
            }
        });
        (addr, received, handle)
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("taiko-wanted-charts-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn sync_once_uploads_only_matching_set_and_md5_once() {
        let dir = TempDir::new("matching");
        let wanted_bytes = b"osu file format v14\n[General]\nMode: 1\n".to_vec();
        let wanted_md5 = download::md5_hex(&wanted_bytes);
        let p1 = dir.path().join("wanted.osu");
        let p1_dup = dir.path().join("wanted_dup.osu");
        let p2 = dir.path().join("other.osu");
        std::fs::write(&p1, &wanted_bytes).unwrap();
        std::fs::write(&p1_dup, &wanted_bytes).unwrap();
        std::fs::write(&p2, b"osu file format v14\n[General]\nMode: 1\nother\n").unwrap();

        let (addr, received, handle) = spawn_mock_server(vec![(900_001, wanted_md5.clone())]);
        let candidates = vec![
            LocalCandidate {
                set_id: 999_999,
                path: p2,
            },
            LocalCandidate {
                set_id: 900_001,
                path: p1,
            },
            LocalCandidate {
                set_id: 900_001,
                path: p1_dup,
            },
        ];

        let uploaded = sync_once(&addr, "tok", &candidates);
        handle.join().unwrap();

        assert_eq!(uploaded, 1);
        let msgs = received.lock().unwrap();
        assert_eq!(msgs.len(), 2);
        assert!(msgs[0].contains("\"WantedCharts\""));
        assert!(msgs[1].contains("\"ContributeChart\""));
        assert!(msgs[1].contains(&wanted_md5));
        assert!(msgs[1].contains(&download::base64_encode(&wanted_bytes)));
    }

    #[test]
    fn sync_once_stops_quietly_when_server_wants_nothing() {
        let dir = TempDir::new("empty");
        let p1 = dir.path().join("map.osu");
        std::fs::write(&p1, b"osu file format v14\n").unwrap();

        let (addr, received, handle) = spawn_mock_server(Vec::new());
        let candidates = vec![LocalCandidate {
            set_id: 123,
            path: p1,
        }];

        let uploaded = sync_once(&addr, "tok", &candidates);
        handle.join().unwrap();

        assert_eq!(uploaded, 0);
        let msgs = received.lock().unwrap();
        assert_eq!(msgs.len(), 1);
        assert!(msgs[0].contains("\"WantedCharts\""));
    }

    #[test]
    fn sync_state_gates_on_feature_and_runs_once_per_session() {
        let mut sync = WantedChartsSync::default();
        assert!(!sync.maybe_start("127.0.0.1:1", "tok", &[], false));
        sync.set_supported(true);
        // Empty library or active scan must not mark started.
        assert!(!sync.maybe_start("127.0.0.1:1", "tok", &[], false));
        assert!(!sync.started);
        sync.reset();
        assert!(!sync.supported);
        assert!(!sync.started);
    }
}
