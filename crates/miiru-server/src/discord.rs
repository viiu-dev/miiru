use std::{
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Notify,
};

// Default Discord Application ID (overridable via MIIRU_DISCORD_CLIENT_ID).
const DEFAULT_DISCORD_CLIENT_ID: &str = "1315725418802274304";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresenceSnapshot {
    pub title: Option<String>,
    pub total_words_mined: usize,
    pub latest_mined_word: Option<String>,
    pub start_timestamp: Option<u64>,
}

/// Manages optional Discord Rich Presence updates over the local Discord IPC socket.
#[derive(Clone)]
pub struct DiscordRpc {
    state: Arc<Mutex<PresenceSnapshot>>,
    notify: Arc<Notify>,
    client_id: String,
}

impl DiscordRpc {
    pub fn start(total_words_mined: usize, latest_mined_word: Option<String>) -> Self {
        let client_id = std::env::var("MIIRU_DISCORD_CLIENT_ID")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_DISCORD_CLIENT_ID.to_string());

        let snapshot = PresenceSnapshot {
            title: None,
            total_words_mined,
            latest_mined_word,
            start_timestamp: None,
        };

        let mgr = Self {
            state: Arc::new(Mutex::new(snapshot)),
            notify: Arc::new(Notify::new()),
            client_id,
        };

        let bg = mgr.clone();
        tokio::spawn(async move {
            bg.run_loop().await;
        });

        mgr
    }

    pub fn set_watching(&self, title: Option<String>) {
        let now_sec = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        {
            let mut st = self.state.lock();
            let clean = title
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty());
            if st.title != clean {
                st.start_timestamp = clean.as_ref().map(|_| now_sec);
                st.title = clean;
            } else if st.title.is_some() && st.start_timestamp.is_none() {
                st.start_timestamp = Some(now_sec);
            }
        }
        self.notify.notify_one();
    }

    pub fn record_mined_word(&self, total_words_mined: usize, latest_word: Option<String>) {
        {
            let mut st = self.state.lock();
            st.total_words_mined = total_words_mined;
            if let Some(w) = latest_word.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                st.latest_mined_word = Some(w);
            }
        }
        self.notify.notify_one();
    }

    pub fn snapshot(&self) -> PresenceSnapshot {
        self.state.lock().clone()
    }

    async fn run_loop(&self) {
        loop {
            let snap = self.snapshot();
            #[cfg(unix)]
            {
                if let Err(err) = self.push_once(&snap).await {
                    tracing::debug!(error = %err, "Discord Rich Presence IPC skipped");
                }
            }
            self.notify.notified().await;
        }
    }

    #[cfg(unix)]
    async fn push_once(&self, snap: &PresenceSnapshot) -> anyhow::Result<()> {
        let Some(socket_path) = find_discord_ipc_socket() else {
            return Ok(());
        };
        send_presence_to_socket(&socket_path, &self.client_id, snap, std::process::id()).await
    }
}

pub fn encode_ipc_frame(opcode: u32, payload: &Value) -> anyhow::Result<Vec<u8>> {
    let body = serde_json::to_vec(payload)?;
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend_from_slice(&opcode.to_le_bytes());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

pub fn build_activity_payload(snap: &PresenceSnapshot, pid: u32) -> Value {
    let details = match snap.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(title) => format!("Miiru · {title}"),
        None => "Miiru · Idle".to_string(),
    };
    let latest_part = snap
        .latest_mined_word
        .as_deref()
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .unwrap_or("None");
    let state = format!(
        "Words mined: {} · Latest: {}",
        snap.total_words_mined, latest_part
    );

    let mut activity = json!({
        "name": "Miiru",
        "type": 3,
        "details": details,
        "state": state,
        "assets": {
            "large_text": "Miiru"
        }
    });
    if let Some(ts) = snap.start_timestamp {
        activity["timestamps"] = json!({ "start": ts });
    }

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .to_string();

    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": activity,
        },
        "nonce": nonce,
    })
}

#[cfg(unix)]
fn find_discord_ipc_socket() -> Option<PathBuf> {
    let mut dirs = Vec::new();
    for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Ok(val) = std::env::var(var) {
            if !val.trim().is_empty() {
                let base = PathBuf::from(&val);
                dirs.push(base.clone());
                dirs.push(base.join("app/com.discordapp.Discord"));
                dirs.push(base.join("snap.discord"));
            }
        }
    }
    dirs.push(PathBuf::from("/tmp"));

    for dir in dirs {
        for i in 0..10 {
            let candidate = dir.join(format!("discord-ipc-{i}"));
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(unix)]
async fn send_presence_to_socket(
    socket_path: &std::path::Path,
    client_id: &str,
    snap: &PresenceSnapshot,
    pid: u32,
) -> anyhow::Result<()> {
    let mut stream = tokio::net::UnixStream::connect(socket_path).await?;
    let handshake = encode_ipc_frame(
        0,
        &json!({
            "v": 1,
            "client_id": client_id,
        }),
    )?;
    stream.write_all(&handshake).await?;

    // Read handshake reply frame header + body (best-effort short timeout).
    let mut header_buf = [0u8; 8];
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        stream.read_exact(&mut header_buf),
    )
    .await??;
    let op = u32::from_le_bytes(header_buf[0..4].try_into()?);
    let len = u32::from_le_bytes(header_buf[4..8].try_into()?) as usize;
    anyhow::ensure!(len <= 1024 * 1024, "Oversized Discord IPC reply");
    let mut reply_buf = vec![0u8; len];
    stream.read_exact(&mut reply_buf).await?;
    anyhow::ensure!(op != 2, "Discord rejected IPC handshake");

    let activity_frame = encode_ipc_frame(1, &build_activity_payload(snap, pid))?;
    stream.write_all(&activity_frame).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_payload_contains_miiru_title_count_and_latest_word() {
        let snap = PresenceSnapshot {
            title: Some("Sample Title".to_string()),
            total_words_mined: 42,
            latest_mined_word: Some("練習".to_string()),
            start_timestamp: Some(1_700_000_000),
        };
        let payload = build_activity_payload(&snap, 1234);
        assert_eq!(payload["cmd"], "SET_ACTIVITY");
        let activity = &payload["args"]["activity"];
        assert_eq!(activity["name"], "Miiru");
        assert!(activity["details"].as_str().unwrap().contains("Sample Title"));
        assert!(activity["details"].as_str().unwrap().contains("Miiru"));
        let state = activity["state"].as_str().unwrap();
        assert!(state.contains("42"));
        assert!(state.contains("練習"));
        assert_eq!(activity["timestamps"]["start"], 1_700_000_000);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unix_ipc_sends_handshake_and_activity_frames() {
        let sock_path = std::env::temp_dir().join(format!(
            "miiru-discord-ipc-test-{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&sock_path);
        let listener = tokio::net::UnixListener::bind(&sock_path).unwrap();

        let server_task = tokio::spawn(async move {
            let (mut conn, _) = listener.accept().await.unwrap();
            let mut hdr = [0u8; 8];
            conn.read_exact(&mut hdr).await.unwrap();
            let op0 = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
            let len0 = u32::from_le_bytes(hdr[4..8].try_into().unwrap()) as usize;
            let mut body0 = vec![0u8; len0];
            conn.read_exact(&mut body0).await.unwrap();
            assert_eq!(op0, 0);

            let ready = encode_ipc_frame(1, &json!({ "evt": "READY" })).unwrap();
            conn.write_all(&ready).await.unwrap();

            conn.read_exact(&mut hdr).await.unwrap();
            let op1 = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
            let len1 = u32::from_le_bytes(hdr[4..8].try_into().unwrap()) as usize;
            let mut body1 = vec![0u8; len1];
            conn.read_exact(&mut body1).await.unwrap();
            assert_eq!(op1, 1);
            let parsed: Value = serde_json::from_slice(&body1).unwrap();
            assert_eq!(parsed["args"]["activity"]["name"], "Miiru");
            parsed
        });

        let snap = PresenceSnapshot {
            title: Some("Sample Series".into()),
            total_words_mined: 7,
            latest_mined_word: Some("覚悟".into()),
            start_timestamp: Some(123),
        };
        send_presence_to_socket(&sock_path, "1315725418802274304", &snap, 99)
            .await
            .unwrap();
        let received = server_task.await.unwrap();
        assert!(received["args"]["activity"]["state"].as_str().unwrap().contains("覚悟"));
        let _ = std::fs::remove_file(&sock_path);
    }
}
