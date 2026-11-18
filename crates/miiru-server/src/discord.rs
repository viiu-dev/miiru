use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use miiru_shared::{DiscordRpcConfig, DiscordStatusResponse};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Notify,
};

// Default Discord Application ID (overridable in Settings → Discord or via MIIRU_DISCORD_CLIENT_ID).
const DEFAULT_DISCORD_CLIENT_ID: &str = "1315725418802274304";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresenceSnapshot {
    pub title: Option<String>,
    pub episode: Option<u32>,
    pub is_paused: bool,
    pub total_words_mined: usize,
    pub latest_mined_word: Option<String>,
    pub start_timestamp: Option<u64>,
    pub config: DiscordRpcConfig,
}

#[derive(Debug, Clone, Default)]
struct ConnectionDiag {
    connected: bool,
    socket_path: Option<String>,
    last_error: Option<String>,
}

/// Manages persistent Discord Rich Presence updates over the local Discord IPC socket.
#[derive(Clone)]
pub struct DiscordRpc {
    state: Arc<Mutex<PresenceSnapshot>>,
    diag: Arc<Mutex<ConnectionDiag>>,
    notify: Arc<Notify>,
    env_client_id: Option<String>,
}

impl DiscordRpc {
    pub fn start(
        config: DiscordRpcConfig,
        total_words_mined: usize,
        latest_mined_word: Option<String>,
    ) -> Self {
        let env_client_id = std::env::var("MIIRU_DISCORD_CLIENT_ID")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let snapshot = PresenceSnapshot {
            title: None,
            episode: None,
            is_paused: false,
            total_words_mined,
            latest_mined_word,
            start_timestamp: None,
            config,
        };

        let mgr = Self {
            state: Arc::new(Mutex::new(snapshot)),
            diag: Arc::new(Mutex::new(ConnectionDiag::default())),
            notify: Arc::new(Notify::new()),
            env_client_id,
        };

        let bg = mgr.clone();
        tokio::spawn(async move {
            bg.run_loop().await;
        });

        mgr
    }

    pub fn update_config(&self, config: DiscordRpcConfig) {
        {
            let mut st = self.state.lock();
            st.config = config;
        }
        self.notify.notify_one();
    }

    pub fn set_watching_state(&self, title: Option<String>, episode: Option<u32>, is_paused: bool) {
        let now_sec = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        {
            let mut st = self.state.lock();
            let clean = title
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty());
            if st.title != clean || st.episode != episode {
                st.start_timestamp = clean.as_ref().map(|_| now_sec);
                st.title = clean;
                st.episode = episode;
            } else if st.title.is_some() && st.start_timestamp.is_none() {
                st.start_timestamp = Some(now_sec);
            }
            st.is_paused = is_paused;
        }
        self.notify.notify_one();
    }

    pub fn set_watching(&self, title: Option<String>) {
        self.set_watching_state(title, None, false);
    }

    pub fn record_mined_word(&self, total_words_mined: usize, latest_word: Option<String>) {
        {
            let mut st = self.state.lock();
            st.total_words_mined = total_words_mined;
            if let Some(w) = latest_word
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                st.latest_mined_word = Some(w);
            }
        }
        self.notify.notify_one();
    }

    pub fn snapshot(&self) -> PresenceSnapshot {
        self.state.lock().clone()
    }

    pub fn effective_client_id(&self, cfg: &DiscordRpcConfig) -> String {
        let custom = cfg.client_id.trim();
        if !custom.is_empty() {
            return custom.to_string();
        }
        if let Some(env_id) = &self.env_client_id {
            return env_id.clone();
        }
        DEFAULT_DISCORD_CLIENT_ID.to_string()
    }

    pub fn status(&self) -> DiscordStatusResponse {
        let snap = self.snapshot();
        let diag = self.diag.lock().clone();
        let (details, state) = format_presence_lines(&snap);
        DiscordStatusResponse {
            enabled: snap.config.enabled,
            connected: diag.connected,
            socket_path: diag.socket_path,
            client_id: self.effective_client_id(&snap.config),
            last_error: diag.last_error,
            current_details: details,
            current_state: state,
        }
    }

    #[cfg(unix)]
    pub async fn test_connection(&self) -> DiscordStatusResponse {
        let snap = self.snapshot();
        let client_id = self.effective_client_id(&snap.config);
        let Some(socket_path) = find_discord_ipc_socket() else {
            let mut diag = self.diag.lock();
            diag.connected = false;
            diag.socket_path = None;
            diag.last_error = Some(
                "No local Discord IPC socket found (searched XDG_RUNTIME_DIR, Flatpak, Vesktop, Snap, and /tmp)."
                    .to_string(),
            );
            drop(diag);
            return self.status();
        };

        match connect_and_handshake(&socket_path, &client_id).await {
            Ok(mut stream) => {
                let mut sent_ok = Ok(());
                if snap.config.enabled {
                    if let Ok(frame) =
                        encode_ipc_frame(1, &build_activity_payload(&snap, std::process::id()))
                    {
                        sent_ok = stream.write_all(&frame).await.map_err(anyhow::Error::from);
                    }
                }
                let mut diag = self.diag.lock();
                diag.socket_path = Some(socket_path.to_string_lossy().into_owned());
                match sent_ok {
                    Ok(()) => {
                        diag.connected = true;
                        diag.last_error = None;
                    }
                    Err(err) => {
                        diag.connected = false;
                        diag.last_error = Some(format!("{err:#}"));
                    }
                }
            }
            Err(err) => {
                let mut diag = self.diag.lock();
                diag.connected = false;
                diag.socket_path = Some(socket_path.to_string_lossy().into_owned());
                diag.last_error = Some(format!("{err:#}"));
            }
        }
        self.notify.notify_one();
        self.status()
    }

    #[cfg(not(unix))]
    pub async fn test_connection(&self) -> DiscordStatusResponse {
        self.status()
    }

    #[cfg(unix)]
    async fn run_loop(&self) {
        let mut active: Option<(PathBuf, String, tokio::net::UnixStream)> = None;
        let pid = std::process::id();

        loop {
            let snap = self.snapshot();
            let client_id = self.effective_client_id(&snap.config);

            if !snap.config.enabled {
                if let Some((_, _, mut stream)) = active.take() {
                    if let Ok(clear_frame) = encode_ipc_frame(1, &build_clear_payload(pid)) {
                        let _ = stream.write_all(&clear_frame).await;
                    }
                }
                {
                    let mut diag = self.diag.lock();
                    diag.connected = false;
                    diag.last_error = None;
                }
                self.notify.notified().await;
                continue;
            }

            let Some(socket_path) = find_discord_ipc_socket() else {
                active = None;
                {
                    let mut diag = self.diag.lock();
                    diag.connected = false;
                    diag.socket_path = None;
                    diag.last_error = Some("Waiting for running Discord client IPC socket.".into());
                }
                tokio::select! {
                    _ = self.notify.notified() => {}
                    _ = tokio::time::sleep(Duration::from_secs(10)) => {}
                }
                continue;
            };

            let need_reconnect = match &active {
                Some((path, cid, _)) => path != &socket_path || cid != &client_id,
                None => true,
            };

            if need_reconnect {
                active = None;
                match connect_and_handshake(&socket_path, &client_id).await {
                    Ok(stream) => {
                        active = Some((socket_path.clone(), client_id.clone(), stream));
                        let mut diag = self.diag.lock();
                        diag.connected = true;
                        diag.socket_path = Some(socket_path.to_string_lossy().into_owned());
                        diag.last_error = None;
                    }
                    Err(err) => {
                        {
                            let mut diag = self.diag.lock();
                            diag.connected = false;
                            diag.socket_path = Some(socket_path.to_string_lossy().into_owned());
                            diag.last_error = Some(format!("{err:#}"));
                        }
                        tokio::select! {
                            _ = self.notify.notified() => {}
                            _ = tokio::time::sleep(Duration::from_secs(10)) => {}
                        }
                        continue;
                    }
                }
            }

            if let Some((_, _, ref mut stream)) = active {
                let payload = if snap.title.is_none() && !snap.config.show_when_idle {
                    build_clear_payload(pid)
                } else {
                    build_activity_payload(&snap, pid)
                };
                match encode_ipc_frame(1, &payload) {
                    Ok(frame) => {
                        if let Err(err) = stream.write_all(&frame).await {
                            tracing::debug!(error = %err, "Discord IPC write failed; reconnecting");
                            active = None;
                            let mut diag = self.diag.lock();
                            diag.connected = false;
                            diag.last_error = Some(format!("IPC write error: {err}"));
                        } else {
                            let _ = stream.flush().await;
                            // Drain any non-blocking ACK/error frame from Discord so buffer stays clear
                            drain_ipc_reply(stream).await;
                        }
                    }
                    Err(err) => {
                        tracing::debug!(error = %err, "Discord IPC payload encode failed");
                    }
                }
            }

            tokio::select! {
                _ = self.notify.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(15)) => {}
            }
        }
    }

    #[cfg(not(unix))]
    async fn run_loop(&self) {
        loop {
            self.notify.notified().await;
        }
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

fn expand_template(template: &str, snap: &PresenceSnapshot) -> String {
    let title = snap
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or("Miiru");
    let episode_str = if snap.config.show_episode {
        snap.episode
            .map(|ep| format!(" · Ep {ep}"))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let latest = if snap.config.show_latest_word {
        snap.latest_mined_word
            .as_deref()
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .unwrap_or("None")
    } else {
        "Hidden"
    };
    let paused_tag = if snap.is_paused && snap.config.show_pause_indicator {
        " (Paused)"
    } else {
        ""
    };
    let count_str = if snap.config.show_words_mined {
        snap.total_words_mined.to_string()
    } else {
        "—".to_string()
    };

    template
        .replace("{title}", title)
        .replace("{episode}", &episode_str)
        .replace("{count}", &count_str)
        .replace("{latest}", latest)
        .replace("{paused}", paused_tag)
        .trim()
        .to_string()
}

pub fn format_presence_lines(snap: &PresenceSnapshot) -> (Option<String>, Option<String>) {
    let cfg = &snap.config;
    let is_watching = snap
        .title
        .as_deref()
        .map(str::trim)
        .is_some_and(|t| !t.is_empty());

    let details_raw = if is_watching {
        if !cfg.show_title {
            "Miiru".to_string()
        } else {
            let mut rendered = expand_template(&cfg.details_template, snap);
            if snap.is_paused
                && cfg.show_pause_indicator
                && !cfg.details_template.contains("{paused}")
            {
                rendered.push_str(" (Paused)");
            }
            rendered
        }
    } else {
        expand_template(&cfg.idle_details, snap)
    };

    let mut state_parts = Vec::new();
    let template = if is_watching {
        &cfg.state_template
    } else {
        &cfg.idle_state
    };
    if cfg.show_words_mined || cfg.show_latest_word {
        let rendered = expand_template(template, snap);
        if !rendered.is_empty() {
            state_parts.push(rendered);
        }
    }
    let state = if state_parts.is_empty() {
        None
    } else {
        Some(state_parts.join(" · "))
    };
    let details = (!details_raw.is_empty()).then_some(details_raw);
    (details, state)
}

pub fn build_clear_payload(pid: u32) -> Value {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .to_string();
    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": null,
        },
        "nonce": nonce,
    })
}

pub fn build_activity_payload(snap: &PresenceSnapshot, pid: u32) -> Value {
    let (details, state) = format_presence_lines(snap);
    let cfg = &snap.config;

    let mut assets = json!({});
    let large_text = cfg.large_image_text.trim();
    if !large_text.is_empty() {
        assets["large_text"] = json!(large_text);
    } else {
        assets["large_text"] = json!("Miiru");
    }
    let large_key = cfg.large_image_key.trim();
    if !large_key.is_empty() {
        assets["large_image"] = json!(large_key);
    }
    let small_key = cfg.small_image_key.trim();
    if !small_key.is_empty() {
        assets["small_image"] = json!(small_key);
    }
    let small_text = cfg.small_image_text.trim();
    if !small_text.is_empty() {
        assets["small_text"] = json!(small_text);
    }

    let mut activity = json!({
        "name": "Miiru",
        "type": cfg.activity_type.as_ipc_type(),
        "assets": assets,
    });
    if let Some(d) = details {
        activity["details"] = json!(d);
    }
    if let Some(s) = state {
        activity["state"] = json!(s);
    }
    if cfg.show_elapsed_time && !snap.is_paused {
        if let Some(ts) = snap.start_timestamp {
            activity["timestamps"] = json!({ "start": ts });
        }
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
fn candidate_ipc_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut bases: Vec<PathBuf> = Vec::new();

    for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                bases.push(PathBuf::from(trimmed));
            }
        }
    }

    // Fallback to /run/user/<uid> if launched without XDG_RUNTIME_DIR
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                if let Some(uid) = rest.split_whitespace().next() {
                    let run_dir = PathBuf::from(format!("/run/user/{uid}"));
                    if !bases.contains(&run_dir) {
                        bases.push(run_dir);
                    }
                }
                break;
            }
        }
    }

    for base in bases {
        dirs.push(base.clone());
        dirs.push(base.join("app/com.discordapp.Discord"));
        dirs.push(base.join(".flatpak/com.discordapp.Discord/xdg-run"));
        dirs.push(base.join("app/dev.vencord.Vesktop"));
        dirs.push(base.join(".flatpak/dev.vencord.Vesktop/xdg-run"));
        dirs.push(base.join("snap.discord"));
    }
    dirs.push(PathBuf::from("/tmp"));
    dirs
}

#[cfg(unix)]
pub fn find_discord_ipc_socket() -> Option<PathBuf> {
    for dir in candidate_ipc_dirs() {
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
async fn read_ipc_frame(stream: &mut tokio::net::UnixStream) -> anyhow::Result<(u32, Value)> {
    let mut header_buf = [0u8; 8];
    tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut header_buf)).await??;
    let op = u32::from_le_bytes(header_buf[0..4].try_into()?);
    let len = u32::from_le_bytes(header_buf[4..8].try_into()?) as usize;
    anyhow::ensure!(len <= 1024 * 1024, "Oversized Discord IPC reply");
    let mut reply_buf = vec![0u8; len];
    tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut reply_buf)).await??;
    let val = serde_json::from_slice(&reply_buf).unwrap_or(Value::Null);
    Ok((op, val))
}

#[cfg(unix)]
async fn drain_ipc_reply(stream: &mut tokio::net::UnixStream) {
    let mut header_buf = [0u8; 8];
    if let Ok(Ok(_)) =
        tokio::time::timeout(Duration::from_millis(60), stream.read_exact(&mut header_buf)).await
    {
        if let Ok(len_bytes) = <[u8; 4]>::try_from(&header_buf[4..8]) {
            let len = (u32::from_le_bytes(len_bytes) as usize).min(1024 * 1024);
            let mut reply = vec![0u8; len];
            let _ = tokio::time::timeout(Duration::from_millis(60), stream.read_exact(&mut reply))
                .await;
        }
    }
}

#[cfg(unix)]
pub async fn connect_and_handshake(
    socket_path: &std::path::Path,
    client_id: &str,
) -> anyhow::Result<tokio::net::UnixStream> {
    let mut stream = tokio::net::UnixStream::connect(socket_path).await?;
    let handshake = encode_ipc_frame(
        0,
        &json!({
            "v": 1,
            "client_id": client_id,
        }),
    )?;
    stream.write_all(&handshake).await?;
    stream.flush().await?;

    let (op, body) = read_ipc_frame(&mut stream).await?;
    if op == 2 || body.get("evt").and_then(|v| v.as_str()) == Some("ERROR") {
        let msg = body
            .get("data")
            .and_then(|d| d.get("message"))
            .and_then(|m| m.as_str())
            .or_else(|| body.get("message").and_then(|m| m.as_str()))
            .unwrap_or("Discord rejected IPC handshake (check Application Client ID)");
        anyhow::bail!("{msg}");
    }
    Ok(stream)
}

/// Sends a single update over a socket path and keeps the connection open while `read_ack` waits.
/// Used in tests and one-shot probes.
#[cfg(all(unix, test))]
pub async fn send_presence_to_socket(
    socket_path: &std::path::Path,
    client_id: &str,
    snap: &PresenceSnapshot,
    pid: u32,
) -> anyhow::Result<()> {
    let mut stream = connect_and_handshake(socket_path, client_id).await?;
    let activity_frame = encode_ipc_frame(1, &build_activity_payload(snap, pid))?;
    stream.write_all(&activity_frame).await?;
    stream.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_payload_contains_miiru_title_count_and_latest_word() {
        let snap = PresenceSnapshot {
            title: Some("Sample Title".to_string()),
            episode: Some(3),
            is_paused: false,
            total_words_mined: 42,
            latest_mined_word: Some("練習".to_string()),
            start_timestamp: Some(1_700_000_000),
            config: DiscordRpcConfig::default(),
        };
        let payload = build_activity_payload(&snap, 1234);
        assert_eq!(payload["cmd"], "SET_ACTIVITY");
        let activity = &payload["args"]["activity"];
        assert_eq!(activity["name"], "Miiru");
        assert!(activity["details"].as_str().unwrap().contains("Sample Title"));
        assert!(activity["details"].as_str().unwrap().contains("Ep 3"));
        let state = activity["state"].as_str().unwrap();
        assert!(state.contains("42"));
        assert!(state.contains("練習"));
        assert_eq!(activity["timestamps"]["start"], 1_700_000_000);
    }

    #[test]
    fn activity_payload_respects_custom_templates_and_pause_indicator() {
        let mut cfg = DiscordRpcConfig::default();
        cfg.activity_type = miiru_shared::DiscordActivityType::Playing;
        cfg.show_pause_indicator = true;
        cfg.show_elapsed_time = true;
        cfg.details_template = "Studying {title}{episode}".into();
        cfg.state_template = "Count {count} | Word {latest}".into();
        let snap = PresenceSnapshot {
            title: Some("Lesson One".to_string()),
            episode: Some(4),
            is_paused: true,
            total_words_mined: 12,
            latest_mined_word: Some("継続".to_string()),
            start_timestamp: Some(1_700_000_000),
            config: cfg,
        };
        let payload = build_activity_payload(&snap, 5678);
        let activity = &payload["args"]["activity"];
        assert_eq!(activity["type"], 0);
        assert_eq!(
            activity["details"].as_str().unwrap(),
            "Studying Lesson One · Ep 4 (Paused)"
        );
        assert_eq!(
            activity["state"].as_str().unwrap(),
            "Count 12 | Word 継続"
        );
        // Paused state hides running elapsed timer so Discord doesn't count up while paused
        assert!(activity.get("timestamps").is_none());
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
            episode: Some(1),
            is_paused: false,
            total_words_mined: 7,
            latest_mined_word: Some("覚悟".into()),
            start_timestamp: Some(123),
            config: DiscordRpcConfig::default(),
        };
        send_presence_to_socket(&sock_path, "1315725418802274304", &snap, 99)
            .await
            .unwrap();
        let received = server_task.await.unwrap();
        assert!(received["args"]["activity"]["state"]
            .as_str()
            .unwrap()
            .contains("覚悟"));
        let _ = std::fs::remove_file(&sock_path);
    }
}
