use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use anyhow::{bail, Context, Result};
use miiru_shared::{FlareSolverrConfig, FlareSolverrManageStatus, FlareSolverrTestResponse};
use serde::{Deserialize, Serialize};
use tokio::{io::AsyncWriteExt, process::Child, sync::Mutex};

const FLARESOLVERR_LINUX_X64_URL: &str =
    "https://github.com/FlareSolverr/FlareSolverr/releases/latest/download/flaresolverr_linux_x64.tar.gz";

#[derive(Serialize)]
struct FlareSolverrGetRequest<'a> {
    cmd: &'a str,
    url: &'a str,
    #[serde(rename = "maxTimeout")]
    max_timeout: u64,
}

#[derive(Serialize)]
struct FlareSolverrCmdOnly<'a> {
    cmd: &'a str,
}

#[derive(Deserialize)]
struct FlareSolverrResponse {
    status: String,
    message: Option<String>,
    version: Option<String>,
    solution: Option<FlareSolverrSolution>,
}

#[derive(Deserialize)]
pub struct FlareSolverrSolution {
    pub response: String,
}

/// Client for routing tracker HTTP requests through a FlareSolverr instance
/// when Cloudflare Turnstile / IUAM challenges block direct scraping.
#[derive(Clone)]
pub struct FlareSolverrClient {
    http: reqwest::Client,
    data_dir: Option<PathBuf>,
}

#[derive(Deserialize)]
struct DohResponse {
    #[serde(rename = "Answer", default)]
    answer: Vec<DohAnswer>,
}

#[derive(Deserialize)]
struct DohAnswer {
    #[serde(rename = "type")]
    rtype: u16,
    data: String,
}

/// Resolves `host` via OS DNS first, then falls back to Cloudflare / Google DNS-over-HTTPS
/// when local DNS (e.g. Warp/systemd-resolved) returns no answer.
pub async fn resolve_host_doh(http: &reqwest::Client, host: &str) -> Option<String> {
    if let Ok(addrs) = tokio::net::lookup_host((host, 443)).await {
        let mut fallback = None;
        for addr in addrs {
            let ip = addr.ip();
            if ip.is_ipv4() {
                return Some(ip.to_string());
            }
            if fallback.is_none() {
                fallback = Some(ip.to_string());
            }
        }
        if fallback.is_some() {
            return fallback;
        }
    }

    let encoded_host = urlencoding::encode(host);
    for endpoint in ["https://1.1.1.1/dns-query", "https://dns.google/resolve"] {
        let url = format!("{endpoint}?name={encoded_host}&type=A");
        let resp = match http
            .get(&url)
            .timeout(Duration::from_secs(6))
            .header(reqwest::header::ACCEPT, "application/dns-json")
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            _ => continue,
        };
        if let Ok(parsed) = resp.json::<DohResponse>().await {
            if let Some(ans) = parsed
                .answer
                .into_iter()
                .find(|a| a.rtype == 1 && a.data.parse::<std::net::Ipv4Addr>().is_ok())
            {
                return Some(ans.data);
            }
        }
    }
    None
}

fn host_rules_path(data_dir: &Path) -> PathBuf {
    data_dir
        .join("flaresolverr")
        .join("_internal")
        .join("chrome")
        .join("host_resolver_rules.txt")
}

/// Writes or updates `--host-resolver-rules` entries in the Chrome wrapper directory.
fn update_chrome_host_rules(data_dir: &Path, host: &str, ip: &str) {
    let path = host_rules_path(data_dir);
    let Some(parent) = path.parent() else {
        return;
    };
    if !parent.exists() {
        return;
    }

    let bare = host.strip_prefix("www.").unwrap_or(host);
    let www = format!("www.{bare}");
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut entries: Vec<String> = existing
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|entry| {
            let lower = entry.to_ascii_lowercase();
            !lower.starts_with(&format!("map {} ", bare.to_ascii_lowercase()))
                && !lower.starts_with(&format!("map {} ", www.to_ascii_lowercase()))
        })
        .map(ToString::to_string)
        .collect();
    entries.push(format!("MAP {bare} {ip}"));
    entries.push(format!("MAP {www} {ip}"));
    let _ = std::fs::write(&path, entries.join(", "));
}

fn clean_flaresolverr_error(raw: &str) -> String {
    let trimmed = raw
        .split("\nStacktrace:")
        .next()
        .unwrap_or(raw)
        .split("Stacktrace:")
        .next()
        .unwrap_or(raw)
        .split("\n  (Session info:")
        .next()
        .unwrap_or(raw)
        .trim();
    if trimmed.is_empty() {
        raw.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

impl FlareSolverrClient {
    #[allow(dead_code)]
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            data_dir: None,
        }
    }

    pub fn with_data_dir(http: reqwest::Client, data_dir: PathBuf) -> Self {
        Self {
            http,
            data_dir: Some(data_dir),
        }
    }

    async fn pre_seed_host_dns(&self, target_url: &str, force_doh: bool) -> bool {
        let Some(data_dir) = &self.data_dir else {
            return false;
        };
        let Ok(parsed) = url::Url::parse(target_url) else {
            return false;
        };
        let Some(host) = parsed.host_str() else {
            return false;
        };
        if !force_doh && tokio::net::lookup_host((host, 443)).await.is_ok() {
            return false;
        }
        if let Some(ip) = resolve_host_doh(&self.http, host).await {
            update_chrome_host_rules(data_dir, host, &ip);
            tracing::info!(host, ip = %ip, "Seeded FlareSolverr Chrome host resolver rule via DoH");
            return true;
        }
        false
    }

    async fn send_fetch_get(&self, cfg: &FlareSolverrConfig, target_url: &str) -> Result<String> {
        let payload = FlareSolverrGetRequest {
            cmd: "request.get",
            url: target_url,
            max_timeout: cfg.max_timeout_ms,
        };
        let resp = self
            .http
            .post(&cfg.url)
            .json(&payload)
            .send()
            .await
            .with_context(|| format!("connecting to FlareSolverr at {}", cfg.url))?;

        let status = resp.status();
        let body: FlareSolverrResponse = resp
            .json()
            .await
            .with_context(|| format!("invalid FlareSolverr JSON (HTTP {status})"))?;

        if body.status != "ok" {
            let msg = body.message.unwrap_or_else(|| body.status.clone());
            bail!("FlareSolverr error: {}", clean_flaresolverr_error(&msg));
        }

        let solution = body.solution.context("FlareSolverr returned no solution")?;
        Ok(solution.response)
    }

    pub async fn fetch_get(&self, cfg: &FlareSolverrConfig, target_url: &str) -> Result<String> {
        self.pre_seed_host_dns(target_url, false).await;
        match self.send_fetch_get(cfg, target_url).await {
            Ok(html) => Ok(html),
            Err(err) => {
                let err_str = err.to_string();
                if err_str.contains("ERR_NAME_NOT_RESOLVED")
                    && self.pre_seed_host_dns(target_url, true).await
                {
                    return self.send_fetch_get(cfg, target_url).await;
                }
                Err(err)
            }
        }
    }

    pub async fn test_connection(&self, cfg: &FlareSolverrConfig) -> FlareSolverrTestResponse {
        let resp = match self
            .http
            .post(&cfg.url)
            .json(&FlareSolverrCmdOnly {
                cmd: "sessions.list",
            })
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                return FlareSolverrTestResponse {
                    ok: false,
                    message: format!("Could not reach FlareSolverr at {}: {e}", cfg.url),
                    version: None,
                };
            }
        };

        let status = resp.status();
        match resp.json::<FlareSolverrResponse>().await {
            Ok(parsed) if parsed.status == "ok" => FlareSolverrTestResponse {
                ok: true,
                message: format!(
                    "Connected to FlareSolverr{}",
                    parsed
                        .version
                        .as_deref()
                        .map(|v| format!(" v{v}"))
                        .unwrap_or_default()
                ),
                version: parsed.version,
            },
            Ok(parsed) => FlareSolverrTestResponse {
                ok: false,
                message: parsed
                    .message
                    .unwrap_or_else(|| format!("Unexpected status: {}", parsed.status)),
                version: parsed.version,
            },
            Err(e) => FlareSolverrTestResponse {
                ok: false,
                message: format!("HTTP {status} from FlareSolverr (parse error: {e})"),
                version: None,
            },
        }
    }
}

/// Manages local installation and lifecycle of FlareSolverr alongside `miiru-server`.
#[derive(Clone)]
pub struct FlareSolverrProcessManager {
    data_dir: PathBuf,
    child: Arc<Mutex<Option<Child>>>,
    op_lock: Arc<Mutex<()>>,
}

impl FlareSolverrProcessManager {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            child: Arc::new(Mutex::new(None)),
            op_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn binary_path(&self) -> PathBuf {
        self.data_dir.join("flaresolverr/flaresolverr")
    }

    pub fn parse_port_from_url(url_str: &str) -> u16 {
        url::Url::parse(url_str)
            .ok()
            .and_then(|u| u.port_or_known_default())
            .unwrap_or(8191)
    }

    async fn is_managed_running(&self) -> bool {
        let mut guard = self.child.lock().await;
        if let Some(ch) = guard.as_mut() {
            match ch.try_wait() {
                Ok(None) => return true,
                Ok(Some(_)) | Err(_) => {
                    *guard = None;
                }
            }
        }
        false
    }

    async fn is_port_reachable(port: u16) -> bool {
        tokio::time::timeout(
            Duration::from_millis(350),
            tokio::net::TcpStream::connect(("127.0.0.1", port)),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false)
    }

    pub async fn status(&self, cfg: &FlareSolverrConfig) -> FlareSolverrManageStatus {
        let bin = self.binary_path();
        let installed = bin.exists();
        let port = Self::parse_port_from_url(&cfg.url);
        let managed_running = self.is_managed_running().await;
        let running = managed_running || Self::is_port_reachable(port).await;

        let message = match (installed, managed_running, running) {
            (true, true, _) => format!("Installed and running alongside Miiru on port {port}."),
            (true, false, true) => {
                format!("Installed; external FlareSolverr detected on port {port}.")
            }
            (true, false, false) => "Installed locally (currently stopped).".to_string(),
            (false, _, true) => {
                format!("Not installed in Miiru, but FlareSolverr is reachable on port {port}.")
            }
            (false, _, false) => "Not installed locally yet.".to_string(),
        };

        FlareSolverrManageStatus {
            installed,
            running,
            binary_path: bin.display().to_string(),
            message,
        }
    }

    pub async fn install_and_start(&self, cfg: &FlareSolverrConfig) -> Result<FlareSolverrManageStatus> {
        let _op_guard = self.op_lock.lock().await;
        let bin = self.binary_path();
        if !bin.exists() {
            tokio::fs::create_dir_all(&self.data_dir)
                .await
                .with_context(|| format!("creating {}", self.data_dir.display()))?;

            let dl_client = reqwest::Client::builder()
                .timeout(Duration::from_secs(300))
                .build()?;

            tracing::info!(url = FLARESOLVERR_LINUX_X64_URL, "Downloading FlareSolverr release");
            let mut resp = dl_client
                .get(FLARESOLVERR_LINUX_X64_URL)
                .header(reqwest::header::USER_AGENT, "miiru-server/0.1")
                .send()
                .await
                .context("downloading FlareSolverr archive")?;

            if !resp.status().is_success() {
                bail!("GitHub download returned HTTP {}", resp.status().as_u16());
            }

            let archive_path = self.data_dir.join("flaresolverr_linux_x64.tar.gz");
            {
                let mut file = tokio::fs::File::create(&archive_path)
                    .await
                    .context("creating temporary FlareSolverr archive")?;
                while let Some(chunk) = resp.chunk().await? {
                    file.write_all(&chunk).await?;
                }
                file.flush().await?;
            }

            let extract_out = tokio::process::Command::new("tar")
                .args([
                    "-xzf",
                    archive_path.to_str().context("invalid archive path")?,
                    "-C",
                    self.data_dir.to_str().context("invalid data_dir path")?,
                ])
                .output()
                .await
                .context("running tar to extract FlareSolverr")?;

            let _ = tokio::fs::remove_file(&archive_path).await;

            if !extract_out.status.success() {
                let stderr = String::from_utf8_lossy(&extract_out.stderr);
                bail!("tar extraction failed: {stderr}");
            }

            if !bin.exists() {
                bail!(
                    "Extracted archive did not contain expected binary at {}",
                    bin.display()
                );
            }

            ensure_executable(&bin)?;
            patch_bundled_libs(&bin);
            ensure_chrome_wrapper(&bin)?;
        }

        self.start_locked(cfg).await
    }

    pub async fn start(&self, cfg: &FlareSolverrConfig) -> Result<FlareSolverrManageStatus> {
        let _op_guard = self.op_lock.lock().await;
        self.start_locked(cfg).await
    }

    async fn start_locked(&self, cfg: &FlareSolverrConfig) -> Result<FlareSolverrManageStatus> {
        let bin = self.binary_path();
        if !bin.exists() {
            bail!(
                "FlareSolverr is not installed at {}. Click Install first.",
                bin.display()
            );
        }
        ensure_executable(&bin)?;
        patch_bundled_libs(&bin);
        ensure_chrome_wrapper(&bin)?;

        let abs_bin = std::fs::canonicalize(&bin)
            .with_context(|| format!("canonicalizing {}", bin.display()))?;

        let port = Self::parse_port_from_url(&cfg.url);
        if self.is_managed_running().await {
            return Ok(self.status(cfg).await);
        }

        // Terminate stale orphaned instances from earlier server runs so fixed libs/wrapper take effect.
        kill_orphaned_flaresolverr(&abs_bin).await;

        if Self::is_port_reachable(port).await {
            return Ok(self.status(cfg).await);
        }

        let mut cmd = tokio::process::Command::new(&abs_bin);
        if let Some(parent) = abs_bin.parent() {
            cmd.current_dir(parent);
        }
        cmd.env("PORT", port.to_string())
            .env("HOST", "127.0.0.1")
            .env("LOG_LEVEL", "info")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        // Own process group so the whole tree (chromedriver + chrome-bin) can be killed together.
        #[cfg(unix)]
        cmd.process_group(0);

        if !has_binary_in_path("Xvfb") {
            cmd.env("HEADLESS", "false");
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("spawning FlareSolverr from {}", abs_bin.display()))?;

        // FlareSolverr runs a browser/chromedriver self-test (~4-15s on first launch) before binding its HTTP port.
        let mut port_ready = false;
        for _ in 0..120 {
            if let Ok(Some(exit)) = child.try_wait() {
                let mut err_txt = String::new();
                if let Some(mut se) = child.stderr.take() {
                    use tokio::io::AsyncReadExt;
                    let _ = se.read_to_string(&mut err_txt).await;
                }
                bail!("FlareSolverr exited immediately ({exit}): {err_txt}");
            }
            if Self::is_port_reachable(port).await {
                port_ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        if !port_ready {
            kill_process_tree(&mut child).await;
            kill_orphaned_flaresolverr(&abs_bin).await;
            bail!("FlareSolverr did not start listening on port {port} within 30s");
        }

        // Drain stderr once running so the pipe buffer never blocks long-lived sessions.
        if let Some(mut se) = child.stderr.take() {
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut se, &mut tokio::io::sink()).await;
            });
        }

        {
            let mut guard = self.child.lock().await;
            *guard = Some(child);
        }
        Ok(self.status(cfg).await)
    }

    pub async fn stop(&self, cfg: &FlareSolverrConfig) -> Result<FlareSolverrManageStatus> {
        let _op_guard = self.op_lock.lock().await;
        self.terminate_all().await;
        Ok(self.status(cfg).await)
    }

    /// Kills the managed FlareSolverr process tree plus any leftover chrome/chromedriver
    /// processes from earlier runs. Called on stop, and when Miiru itself shuts down.
    pub async fn terminate_all(&self) {
        let mut guard = self.child.lock().await;
        if let Some(mut ch) = guard.take() {
            kill_process_tree(&mut ch).await;
        }
        drop(guard);

        let bin = self.binary_path();
        if bin.exists() {
            let abs_or_bin = std::fs::canonicalize(&bin).unwrap_or(bin);
            kill_orphaned_flaresolverr(&abs_or_bin).await;
        }
    }
}

fn ensure_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(path)?;
        let mut perms = meta.permissions();
        let mode = perms.mode();
        if mode & 0o111 == 0 {
            perms.set_mode(mode | 0o755);
            std::fs::set_permissions(path, perms)?;
        }
    }
    Ok(())
}

fn host_has_lib(lib_name: &str) -> bool {
    ["/usr/lib", "/lib/x86_64-linux-gnu", "/usr/lib64"]
        .iter()
        .any(|dir| Path::new(dir).join(lib_name).exists())
}

/// Removes PyInstaller-bundled shared libraries that conflict with host libraries
/// (readline/tinfo for `/bin/sh`, and NSS/NSPR where Chromium loads host `libsoftokn3.so`).
fn patch_bundled_libs(bin_path: &Path) {
    let Some(internal_dir) = bin_path.parent().map(|p| p.join("_internal")) else {
        return;
    };

    let groups: &[(&str, &[&str])] = &[
        ("libreadline.so.8", &["libreadline.so.8", "libtinfo.so.6"]),
        (
            "libnss3.so",
            &[
                "libnss3.so",
                "libnssutil3.so",
                "libsmime3.so",
                "libnspr4.so",
                "libplc4.so",
                "libplds4.so",
            ],
        ),
    ];

    for (host_probe, bundled) in groups {
        if !host_has_lib(host_probe) {
            continue;
        }
        for lib in *bundled {
            let p = internal_dir.join(lib);
            if p.exists() {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

/// Wraps `_internal/chrome/chrome` so Chrome runs in headless mode with clean host
/// `LD_LIBRARY_PATH` instead of inheriting PyInstaller's `_internal` library path.
fn ensure_chrome_wrapper(bin_path: &Path) -> Result<()> {
    let Some(parent) = bin_path.parent() else {
        return Ok(());
    };
    let chrome_dir = parent.join("_internal").join("chrome");
    let chrome_path = chrome_dir.join("chrome");
    let chrome_bin = chrome_dir.join("chrome-bin");

    if !chrome_path.exists() && !chrome_bin.exists() {
        return Ok(());
    }

    if chrome_path.exists() && !chrome_bin.exists() {
        let mut magic = [0u8; 4];
        let is_elf = std::fs::File::open(&chrome_path)
            .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic))
            .map(|_| magic == *b"\x7fELF")
            .unwrap_or(false);
        if is_elf {
            std::fs::rename(&chrome_path, &chrome_bin)
                .context("renaming bundled chrome to chrome-bin")?;
        }
    }

    if !chrome_bin.exists() {
        return Ok(());
    }
    ensure_executable(&chrome_bin)?;

    const WRAPPER_SCRIPT: &str = r#"#!/usr/bin/env sh
DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
if [ -n "${LD_LIBRARY_PATH_ORIG+x}" ]; then
    export LD_LIBRARY_PATH="$LD_LIBRARY_PATH_ORIG"
else
    unset LD_LIBRARY_PATH
fi
for arg in "$@"; do
    case "$arg" in
        --version|-v|--help|-h)
            exec "$DIR/chrome-bin" "$@"
            ;;
    esac
done
RULES_ARG=""
if [ -s "$DIR/host_resolver_rules.txt" ]; then
    RULES_ARG="--host-resolver-rules=$(cat "$DIR/host_resolver_rules.txt")"
fi
if [ -n "$RULES_ARG" ]; then
    exec "$DIR/chrome-bin" --headless=new --disable-gpu --no-sandbox --disable-dev-shm-usage --disable-blink-features=AutomationControlled "$RULES_ARG" "$@"
else
    exec "$DIR/chrome-bin" --headless=new --disable-gpu --no-sandbox --disable-dev-shm-usage --disable-blink-features=AutomationControlled "$@"
fi
"#;

    std::fs::write(&chrome_path, WRAPPER_SCRIPT)
        .with_context(|| format!("writing Chrome wrapper at {}", chrome_path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&chrome_path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Kills a spawned FlareSolverr and its whole process group (chromedriver, chrome-bin, ...).
async fn kill_process_tree(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        // The child leads its own process group (`process_group(0)`), so `-pid` hits every descendant.
        let _ = tokio::process::Command::new("kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

/// Kills every process whose command line lives under the FlareSolverr install directory
/// (FlareSolverr itself, chromedriver and the bundled `chrome-bin` browsers). Matching on the
/// install directory, not just the main binary, is what catches orphaned Chrome processes.
async fn kill_orphaned_flaresolverr(abs_bin: &Path) {
    let Some(target) = abs_bin.parent().and_then(|p| p.to_str()) else {
        return;
    };
    // Trailing slash avoids matching sibling directories with the same prefix.
    let pattern = format!("{target}/");

    for signal in ["-TERM", "-KILL"] {
        let killed = tokio::process::Command::new("pkill")
            .arg(signal)
            .arg("-f")
            .arg(&pattern)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .map(|s| s.success())
            .unwrap_or(false);
        if !killed {
            return;
        }
        for _ in 0..15 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let still_up = tokio::process::Command::new("pgrep")
                .arg("-f")
                .arg(&pattern)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await
                .map(|s| s.success())
                .unwrap_or(false);
            if !still_up {
                return;
            }
        }
    }
}

fn has_binary_in_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                let candidate = dir.join(name);
                candidate.is_file()
            })
        })
        .unwrap_or(false)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn alive(pid: i32) -> bool {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
            && std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .map(|s| !s.contains(") Z "))
                .unwrap_or(false)
    }

    async fn wait_pid(file: &Path) -> i32 {
        for _ in 0..50 {
            if let Ok(s) = std::fs::read_to_string(file)
                && let Ok(pid) = s.trim().parse()
            {
                return pid;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("grandchild pid file never appeared");
    }

    #[tokio::test]
    async fn kill_process_tree_also_kills_grandchildren() {
        let dir = std::env::temp_dir().join(format!("miiru-fs-tree-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pid_file = dir.join("grandchild.pid");
        let script = format!("sleep 300 & echo $! > {}; wait", pid_file.display());
        let mut cmd = tokio::process::Command::new("sh");
        cmd.arg("-c").arg(script).process_group(0).kill_on_drop(true);
        let mut child = cmd.spawn().unwrap();
        let grandchild = wait_pid(&pid_file).await;
        assert!(alive(grandchild));

        kill_process_tree(&mut child).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!alive(grandchild), "grandchild survived kill_process_tree");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn kill_orphaned_matches_processes_in_the_install_directory() {
        let dir = std::env::temp_dir().join(format!("miiru-fs-orphan-{}", std::process::id()));
        let chrome_dir = dir.join("flaresolverr/_internal/chrome");
        std::fs::create_dir_all(&chrome_dir).unwrap();
        // A stand-in for a leaked `chrome-bin`: a copy of `sleep` living under the install dir.
        let fake_chrome = chrome_dir.join("chrome-bin");
        std::fs::copy("/bin/sleep", &fake_chrome).unwrap();
        let mut orphan = std::process::Command::new(&fake_chrome)
            .arg("300")
            .spawn()
            .unwrap();
        let pid = orphan.id() as i32;
        assert!(alive(pid));

        kill_orphaned_flaresolverr(&dir.join("flaresolverr/flaresolverr")).await;
        let _ = orphan.wait();
        assert!(!alive(pid), "orphaned chrome-bin survived cleanup");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
