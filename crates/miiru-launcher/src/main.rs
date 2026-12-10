mod instance;
mod notify;
mod paths;
mod server;
mod tray;

use std::time::Duration;

use anyhow::{Result, bail};
use tokio::sync::mpsc::unbounded_channel;

use instance::{AcquireOutcome, InstanceInfo, InstanceLock};
use server::ManagedServer;
use tray::{MiiruTray, TrayAction};

struct CliArgs {
    port: Option<u16>,
    no_browser: bool,
    show_help: bool,
    show_version: bool,
    mcp_stdio: bool,
    mcp_token: Option<String>,
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<CliArgs> {
    let mut parsed = CliArgs {
        port: None,
        no_browser: false,
        show_help: false,
        show_version: false,
        mcp_stdio: false,
        mcp_token: None,
    };

    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "mcp" => parsed.mcp_stdio = true,
            "--no-browser" | "--background" => parsed.no_browser = true,
            "-h" | "--help" => parsed.show_help = true,
            "-V" | "--version" => parsed.show_version = true,
            "--port" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--port requires a numeric port"))?;
                parsed.port = Some(
                    raw.parse::<u16>()
                        .map_err(|_| anyhow::anyhow!("invalid port: {raw}"))?,
                );
            }
            "--token" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--token requires a value"))?;
                parsed.mcp_token = Some(raw);
            }
            _ if arg.starts_with("--port=") => {
                let raw = &arg["--port=".len()..];
                parsed.port = Some(
                    raw.parse::<u16>()
                        .map_err(|_| anyhow::anyhow!("invalid port: {raw}"))?,
                );
            }
            _ if arg.starts_with("--token=") => {
                parsed.mcp_token = Some(arg["--token=".len()..].to_string());
            }
            other => bail!("unknown argument: {other} (try --help)"),
        }
    }
    Ok(parsed)
}

fn print_help() {
    println!(
        "Miiru Launcher {}

USAGE:
    miiru [OPTIONS]
    miiru mcp [--port <PORT>] [--token <TOKEN>]

OPTIONS:
    --no-browser, --background   Start Miiru in the system tray without opening a browser tab
    --port <PORT>                Override the local HTTP port (default: 3000 or MIIRU_PORT)
    --token <TOKEN>              Bearer token for `miiru mcp` (or MIIRU_MCP_TOKEN)
    -V, --version                Print version information
    -h, --help                   Print help information",
        env!("CARGO_PKG_VERSION")
    );
}

async fn run_mcp_stdio_bridge(port: u16, token: Option<String>) -> Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpStream;

    let token = token.or_else(|| std::env::var("MIIRU_MCP_TOKEN").ok());
    let mut stdin = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();

    while let Some(line) = stdin.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let body = trimmed.as_bytes();
        let auth_header = token
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n{auth_header}Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let mut stream = match TcpStream::connect(("127.0.0.1", port)).await {
            Ok(s) => s,
            Err(err) => {
                let err_resp = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": serde_json::Value::Null,
                    "error": { "code": -32000, "message": format!("Miiru server unavailable on 127.0.0.1:{port}: {err}") }
                });
                stdout.write_all(err_resp.to_string().as_bytes()).await?;
                stdout.write_all(b"\n").await?;
                stdout.flush().await?;
                continue;
            }
        };
        stream.write_all(req.as_bytes()).await?;
        stream.write_all(body).await?;
        stream.flush().await?;

        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await?;
        if let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            let payload = &raw[split + 4..];
            if !payload.is_empty() {
                stdout.write_all(payload).await?;
                if !payload.ends_with(b"\n") {
                    stdout.write_all(b"\n").await?;
                }
                stdout.flush().await?;
            }
        }
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let cli = parse_args(std::env::args())?;
    if cli.show_help {
        print_help();
        return Ok(());
    }
    if cli.show_version {
        println!("miiru {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let paths = paths::resolve_all(cli.port, cli.no_browser);
    if cli.mcp_stdio {
        return run_mcp_stdio_bridge(paths.port, cli.mcp_token).await;
    }

    let mut lock = match InstanceLock::try_acquire(&paths.lock_file)? {
        AcquireOutcome::Acquired(lock) => lock,
        AcquireOutcome::AlreadyRunning(existing) => {
            let port = existing.as_ref().map(|i| i.port).unwrap_or(paths.port);
            let url = existing
                .map(|i| i.url)
                .unwrap_or_else(|| paths.url.clone());
            let _ = server::wait_for_existing_instance(port, Duration::from_secs(3)).await;
            if !cli.no_browser {
                let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
                server::open_in_browser(&url, token);
            }
            if paths.notify_on_start {
                notify::send(
                    "Miiru is already running",
                    &format!("Opening {url} in your browser."),
                )
                .await;
            }
            return Ok(());
        }
    };

    // If a standalone miiru-server is already listening on this port, open it cleanly
    // instead of failing with address-in-use.
    if server::is_miiru_healthy(paths.port).await {
        if !cli.no_browser {
            let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
            server::open_in_browser(&paths.url, token);
        }
        if paths.notify_on_start {
            notify::send(
                "Miiru is already running",
                &format!("Serving locally at {}", paths.url),
            )
            .await;
        }
        return Ok(());
    }

    lock.write_info(&InstanceInfo {
        pid: std::process::id(),
        port: paths.port,
        url: paths.url.clone(),
    })?;

    server::append_launcher_log(
        &paths,
        &format!(
            "starting miiru-server ({}) on {} (db={}, data={})",
            paths.server_bin.display(),
            paths.url,
            paths.db_path.display(),
            paths.data_dir.display()
        ),
    );

    let mut managed_server = ManagedServer::spawn(&paths)?;
    if let Err(err) = managed_server.wait_until_ready(paths.port).await {
        server::append_launcher_log(&paths, &format!("startup failed: {err:#}"));
        managed_server.stop_gracefully().await;
        notify::send(
            "Miiru failed to start",
            &format!("See log: {}", paths.log_file.display()),
        )
        .await;
        return Err(err);
    }

    let (action_tx, mut action_rx) = unbounded_channel();
    let tray = MiiruTray::new(action_tx, &paths.url, paths.icon_theme_path.clone());
    let tray_handle = match tray.spawn_tray().await {
        Ok(handle) => Some(handle),
        Err(err) => {
            server::append_launcher_log(
                &paths,
                &format!("system tray unavailable (continuing headless): {err}"),
            );
            None
        }
    };

    if paths.notify_on_start {
        notify::send(
            "Miiru is running",
            &format!("Serving locally at {}", paths.url),
        )
        .await;
    }

    if paths.open_browser_on_start {
        let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
        server::open_in_browser(&paths.url, token);
    }

    // Periodically notify desktop users when a new Miiru commit or release is pushed to GitHub.
    {
        let update_port = paths.port;
        let update_url = paths.url.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(20)).await;
            let mut last_notified_ref = String::new();
            loop {
                if let Some((ref_id, summary)) = poll_local_update_status(update_port).await
                    && ref_id != last_notified_ref
                {
                    last_notified_ref = ref_id;
                    notify::send(
                        "Miiru update available",
                        &format!("{summary} Open {update_url} to update."),
                    )
                    .await;
                }
                tokio::time::sleep(Duration::from_secs(60 * 60)).await;
            }
        });
    }

    let mut tray_active = tray_handle.is_some();
    let mut exit_result: Result<()> = Ok(());

    #[cfg(unix)]
    let (mut sigterm, mut sighup) = {
        use tokio::signal::unix::{SignalKind, signal};
        (
            signal(SignalKind::terminate()).ok(),
            signal(SignalKind::hangup()).ok(),
        )
    };

    loop {
        enum LoopEvent {
            Tray(Option<TrayAction>),
            ShutdownSignal,
            ServerExited(std::io::Result<std::process::ExitStatus>),
        }

        let event = tokio::select! {
            action = async {
                if tray_active {
                    action_rx.recv().await
                } else {
                    std::future::pending().await
                }
            } => LoopEvent::Tray(action),
            _ = tokio::signal::ctrl_c() => LoopEvent::ShutdownSignal,
            _ = async {
                #[cfg(unix)]
                match sigterm.as_mut() {
                    Some(s) => { s.recv().await; }
                    None => std::future::pending::<()>().await,
                }
                #[cfg(not(unix))]
                std::future::pending::<()>().await
            } => LoopEvent::ShutdownSignal,
            _ = async {
                #[cfg(unix)]
                match sighup.as_mut() {
                    Some(s) => { s.recv().await; }
                    None => std::future::pending::<()>().await,
                }
                #[cfg(not(unix))]
                std::future::pending::<()>().await
            } => LoopEvent::ShutdownSignal,
            status = managed_server.wait_exit() => LoopEvent::ServerExited(status),
        };

        match event {
            LoopEvent::Tray(Some(TrayAction::Open(token))) => {
                server::open_in_browser(&paths.url, token);
            }
            LoopEvent::Tray(Some(TrayAction::Restart)) => {
                server::append_launcher_log(&paths, "restarting miiru-server via tray action");
                if let Some(handle) = &tray_handle {
                    handle
                        .update(|t| t.set_status_label("Restarting…"))
                        .await;
                }
                managed_server.stop_gracefully().await;
                match ManagedServer::spawn(&paths) {
                    Ok(mut next_server) => {
                        match next_server.wait_until_ready(paths.port).await {
                            Ok(()) => {
                                managed_server = next_server;
                                if let Some(handle) = &tray_handle {
                                    let label = format!("Running — {}", paths.url);
                                    handle.update(|t| t.set_status_label(label)).await;
                                }
                                if paths.notify_on_start {
                                    notify::send(
                                        "Miiru restarted",
                                        &format!("Serving locally at {}", paths.url),
                                    )
                                    .await;
                                }
                            }
                            Err(err) => {
                                next_server.stop_gracefully().await;
                                server::append_launcher_log(
                                    &paths,
                                    &format!("restart failed: {err:#}"),
                                );
                                notify::send(
                                    "Miiru failed to restart",
                                    &format!("See log: {}", paths.log_file.display()),
                                )
                                .await;
                                exit_result = Err(err);
                                break;
                            }
                        }
                    }
                    Err(err) => {
                        server::append_launcher_log(&paths, &format!("respawn failed: {err:#}"));
                        notify::send(
                            "Miiru failed to restart",
                            &format!("See log: {}", paths.log_file.display()),
                        )
                        .await;
                        exit_result = Err(err);
                        break;
                    }
                }
            }
            LoopEvent::Tray(None) => {
                tray_active = false;
                server::append_launcher_log(
                    &paths,
                    "system tray channel closed; keeping server running until signal",
                );
            }
            LoopEvent::Tray(Some(TrayAction::Quit)) | LoopEvent::ShutdownSignal => {
                server::append_launcher_log(&paths, "shutting down cleanly");
                break;
            }
            LoopEvent::ServerExited(status) => {
                let detail = match status {
                    Ok(s) => format!("miiru-server exited unexpectedly with {s}"),
                    Err(e) => format!("failed waiting on miiru-server: {e}"),
                };
                server::append_launcher_log(&paths, &detail);
                notify::send(
                    "Miiru stopped unexpectedly",
                    &format!("See log: {}", paths.log_file.display()),
                )
                .await;
                exit_result = Err(anyhow::anyhow!(detail));
                break;
            }
        }
    }

    if let Some(handle) = tray_handle {
        handle.shutdown().await;
    }
    managed_server.stop_gracefully().await;
    drop(lock);
    exit_result
}

async fn poll_local_update_status(port: u16) -> Option<(String, String)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    let mut stream = tokio::time::timeout(
        Duration::from_secs(3),
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .ok()?
    .ok()?;
    let req = format!(
        "GET /api/updates/status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).await.ok()?;
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut raw))
        .await
        .ok()?
        .ok()?;
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let val: serde_json::Value = serde_json::from_slice(&raw[split + 4..]).ok()?;
    if val.get("update_available").and_then(|v| v.as_bool()) != Some(true) {
        return None;
    }
    if val.get("dismissed").and_then(|v| v.as_bool()) == Some(true) {
        return None;
    }
    let ref_id = val
        .get("latest_commit")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| val.get("latest_version").and_then(|v| v.as_str()))?
        .to_string();
    let summary = if val.get("update_kind").and_then(|v| v.as_str()) == Some("release") {
        let ver = val.get("latest_version").and_then(|v| v.as_str()).unwrap_or("new");
        format!("Version v{ver} is now on GitHub.")
    } else {
        let short = val
            .get("latest_commit_short")
            .and_then(|v| v.as_str())
            .unwrap_or("new");
        let msg = val
            .get("latest_commit_message")
            .and_then(|v| v.as_str())
            .unwrap_or("New commits pushed to GitHub.");
        format!("New commit ({short}): {msg}.")
    };
    Some((ref_id, summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags() {
        let cli = parse_args([
            "miiru".to_string(),
            "--no-browser".to_string(),
            "--port".to_string(),
            "4040".to_string(),
        ])
        .unwrap();
        assert!(cli.no_browser);
        assert_eq!(cli.port, Some(4040));
        assert!(!cli.show_help);

        let cli2 = parse_args(["miiru".to_string(), "--port=3123".to_string()]).unwrap();
        assert!(!cli2.no_browser);
        assert_eq!(cli2.port, Some(3123));
    }
}
