use std::{
    fs,
    io::Write,
    process::Stdio,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    process::{Child, Command},
};

use crate::paths::{ResolvedPaths, open_log_file};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
const HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(50);
const HEALTH_IO_TIMEOUT: Duration = Duration::from_millis(400);
const GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_secs(5);

pub struct ManagedServer {
    child: Child,
}

impl ManagedServer {
    pub fn spawn(paths: &ResolvedPaths) -> Result<Self> {
        if let Some(parent) = paths.db_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .with_context(|| format!("create db directory {}", parent.display()))?;
        }
        fs::create_dir_all(&paths.data_dir)
            .with_context(|| format!("create data directory {}", paths.data_dir.display()))?;

        let log_stdout = open_log_file(&paths.log_file)?;
        let log_stderr = log_stdout.try_clone().context("clone log file handle")?;

        let mut cmd = Command::new(&paths.server_bin);
        cmd.current_dir(&paths.data_dir)
            .env("MIIRU_PORT", paths.port.to_string())
            .env("MIIRU_DB_PATH", &paths.db_path)
            .env("MIIRU_DATA_DIR", &paths.data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log_stdout))
            .stderr(Stdio::from(log_stderr))
            .kill_on_drop(true);

        if let Some(assets_dir) = &paths.assets_dir {
            cmd.env("MIIRU_ASSETS_DIR", assets_dir);
        }
        if let Some(trackers_file) = &paths.trackers_file {
            cmd.env("MIIRU_TRACKERS_FILE", trackers_file);
        }

        // Ensure the Linux kernel delivers SIGTERM to miiru-server if the launcher
        // ever dies unexpectedly, preventing orphaned server or FlareSolverr children.
        #[cfg(target_os = "linux")]
        unsafe {
            cmd.pre_exec(|| {
                let rc = libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                if rc != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }

        let child = cmd.spawn().with_context(|| {
            format!(
                "failed to launch miiru-server ({})",
                paths.server_bin.display()
            )
        })?;
        Ok(Self { child })
    }

    pub async fn wait_until_ready(&mut self, port: u16) -> Result<()> {
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait()? {
                bail!("miiru-server exited prematurely with {status}");
            }
            if is_miiru_healthy(port).await {
                return Ok(());
            }
            tokio::time::sleep(HEALTH_POLL_INTERVAL).await;
        }
        bail!("timed out waiting for miiru-server on 127.0.0.1:{port}");
    }

    pub async fn wait_exit(&mut self) -> std::io::Result<std::process::ExitStatus> {
        self.child.wait().await
    }

    pub async fn stop_gracefully(&mut self) {
        if let Ok(Some(_)) = self.child.try_wait() {
            return;
        }

        #[cfg(unix)]
        if let Some(pid) = self.child.id() {
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGTERM);
            }
        }

        match tokio::time::timeout(GRACEFUL_STOP_TIMEOUT, self.child.wait()).await {
            Ok(_) => {}
            Err(_) => {
                let _ = self.child.kill().await;
                let _ = self.child.wait().await;
            }
        }
    }
}

/// Probes `http://127.0.0.1:<port>/api/health` and returns true only if Miiru responds.
pub async fn is_miiru_healthy(port: u16) -> bool {
    let probe = async {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        let req = format!(
            "GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).await.ok()?;
        let mut buf = Vec::with_capacity(512);
        let mut chunk = [0u8; 512];
        loop {
            let n = stream.read(&mut chunk).await.ok()?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() >= 4096 {
                break;
            }
        }
        let text = std::str::from_utf8(&buf).ok()?;
        let (headers, body) = text.split_once("\r\n\r\n")?;
        let status_line = headers.lines().next()?;
        if !status_line.contains(" 200") {
            return Some(false);
        }
        let json: serde_json::Value = serde_json::from_str(body.trim()).ok()?;
        Some(json.get("app").and_then(|v| v.as_str()) == Some("miiru"))
    };

    tokio::time::timeout(HEALTH_IO_TIMEOUT, probe)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

/// Waits briefly for an already-starting Miiru instance to finish binding.
pub async fn wait_for_existing_instance(port: u16, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if is_miiru_healthy(port).await {
            return true;
        }
        tokio::time::sleep(HEALTH_POLL_INTERVAL).await;
    }
    false
}

/// Opens `url` in the user's default browser using standard `xdg-open`,
/// reaping the helper process asynchronously so no zombies remain.
pub fn open_in_browser(url: &str, activation_token: Option<String>) {
    let mut cmd = Command::new("xdg-open");
    cmd.arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(token) = activation_token
        && !token.is_empty()
    {
        cmd.env("XDG_ACTIVATION_TOKEN", token);
    }

    match cmd.spawn() {
        Ok(mut child) => {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
        Err(err) => {
            eprintln!("miiru: failed to launch xdg-open for {url}: {err}");
        }
    }
}

pub fn append_launcher_log(paths: &ResolvedPaths, message: &str) {
    if let Ok(mut file) = open_log_file(&paths.log_file) {
        let _ = writeln!(file, "[miiru-launcher] {message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn health_probe_accepts_miiru_and_rejects_other_services() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = tokio::spawn(async move {
            // First request: valid Miiru health JSON
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 256];
            let _ = sock.read(&mut buf).await;
            let body = r#"{"status":"ok","app":"miiru","version":"0.1.0"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
            drop(sock);

            // Second request: unrelated service
            let (mut sock, _) = listener.accept().await.unwrap();
            let _ = sock.read(&mut buf).await;
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            sock.write_all(resp.as_bytes()).await.unwrap();
        });

        assert!(is_miiru_healthy(port).await);
        assert!(!is_miiru_healthy(port).await);
        server.await.unwrap();
    }
}
