use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::Deserialize;

const APP_DIR_NAME: &str = "miiru";
const DEFAULT_PORT: u16 = 3000;
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    pub port: u16,
    pub open_browser_on_start: bool,
    pub notify_on_start: bool,
    pub db_path: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub assets_dir: Option<PathBuf>,
    pub trackers_file: Option<PathBuf>,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            open_browser_on_start: true,
            notify_on_start: true,
            db_path: None,
            data_dir: None,
            assets_dir: None,
            trackers_file: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedPaths {
    pub port: u16,
    pub url: String,
    pub open_browser_on_start: bool,
    pub notify_on_start: bool,
    pub db_path: PathBuf,
    pub data_dir: PathBuf,
    pub assets_dir: Option<PathBuf>,
    pub trackers_file: Option<PathBuf>,
    pub log_file: PathBuf,
    pub lock_file: PathBuf,
    pub icon_theme_path: Option<PathBuf>,
    pub server_bin: PathBuf,
}

fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn env_abs_path(key: &str) -> Option<PathBuf> {
    env_non_empty(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub fn xdg_data_home() -> PathBuf {
    if let Some(dir) = env_abs_path("XDG_DATA_HOME") {
        return dir;
    }
    if let Some(home) = env_abs_path("HOME") {
        return home.join(".local/share");
    }
    PathBuf::from(".local/share")
}

pub fn xdg_config_home() -> PathBuf {
    if let Some(dir) = env_abs_path("XDG_CONFIG_HOME") {
        return dir;
    }
    if let Some(home) = env_abs_path("HOME") {
        return home.join(".config");
    }
    PathBuf::from(".config")
}

fn xdg_data_dirs() -> Vec<PathBuf> {
    match env_non_empty("XDG_DATA_DIRS") {
        Some(raw) => {
            let dirs: Vec<PathBuf> = raw
                .split(':')
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .collect();
            if !dirs.is_empty() {
                return dirs;
            }
            vec![PathBuf::from("/usr/local/share"), PathBuf::from("/usr/share")]
        }
        None => vec![PathBuf::from("/usr/local/share"), PathBuf::from("/usr/share")],
    }
}

fn load_config(config_dir: &Path) -> LauncherConfig {
    let path = config_dir.join("config.json");
    let Ok(raw) = fs::read_to_string(&path) else {
        return LauncherConfig::default();
    };
    match serde_json::from_str::<LauncherConfig>(&raw) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!(
                "miiru: ignoring invalid config at {}: {err}",
                path.display()
            );
            LauncherConfig::default()
        }
    }
}

fn is_valid_assets_dir(dir: &Path) -> bool {
    dir.join("index.html").is_file()
}

fn resolve_server_bin(current_exe: Option<&Path>) -> PathBuf {
    if let Some(env_bin) = env_non_empty("MIIRU_SERVER_BIN") {
        return PathBuf::from(env_bin);
    }
    if let Some(exe_dir) = current_exe.and_then(Path::parent) {
        let sibling = exe_dir.join("miiru-server");
        if sibling.is_file() {
            return sibling;
        }
    }
    PathBuf::from("miiru-server")
}

fn resolve_assets_dir(
    override_dir: Option<PathBuf>,
    current_exe: Option<&Path>,
    app_data_dir: &Path,
) -> Option<PathBuf> {
    if let Some(dir) = override_dir {
        return Some(dir);
    }
    if let Some(exe_dir) = current_exe.and_then(Path::parent) {
        if let Some(prefix) = exe_dir.parent() {
            let installed = prefix.join("share").join(APP_DIR_NAME).join("assets");
            if is_valid_assets_dir(&installed) {
                return Some(installed);
            }
        }
        let sibling = exe_dir.join("assets");
        if is_valid_assets_dir(&sibling) {
            return Some(sibling);
        }
    }
    let xdg_assets = app_data_dir.join("assets");
    if is_valid_assets_dir(&xdg_assets) {
        return Some(xdg_assets);
    }
    for sys_dir in xdg_data_dirs() {
        let candidate = sys_dir.join(APP_DIR_NAME).join("assets");
        if is_valid_assets_dir(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn resolve_data_dir(override_dir: Option<PathBuf>, db_path: &Path, app_data_dir: &Path) -> PathBuf {
    if let Some(dir) = override_dir {
        return dir;
    }
    let parent = db_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(app_data_dir);
    let legacy = parent.join(".miiru-data");
    if legacy.exists() {
        return legacy;
    }
    let modern = parent.join("data");
    if modern.exists() || parent == app_data_dir {
        return modern;
    }
    legacy
}

fn resolve_trackers_file(
    override_file: Option<PathBuf>,
    config_dir: &Path,
    app_data_dir: &Path,
) -> Option<PathBuf> {
    if let Some(file) = override_file {
        return Some(file);
    }
    let cfg_trackers = config_dir.join("trackers.json");
    if cfg_trackers.is_file() {
        return Some(cfg_trackers);
    }
    let legacy_trackers = app_data_dir.join(".miiru-trackers.json");
    if legacy_trackers.is_file() {
        return Some(legacy_trackers);
    }
    None
}

fn resolve_log_dir(app_data_dir: &Path) -> PathBuf {
    if let Some(dir) = env_non_empty("MIIRU_LOG_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(state_home) = env_abs_path("XDG_STATE_HOME") {
        return state_home.join(APP_DIR_NAME);
    }
    app_data_dir.join("logs")
}

fn short_path_hash(path: &Path) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn resolve_lock_file(app_data_dir: &Path, port: u16) -> PathBuf {
    let key = format!("instance-{port}-{:016x}.lock", short_path_hash(app_data_dir));
    if let Some(runtime_dir) = env_abs_path("XDG_RUNTIME_DIR") {
        let dir = runtime_dir.join(APP_DIR_NAME);
        if fs::create_dir_all(&dir).is_ok() {
            return dir.join(key);
        }
    }
    app_data_dir.join(key)
}

pub fn resolve_all(port_cli: Option<u16>, no_browser_cli: bool) -> ResolvedPaths {
    let data_home = xdg_data_home();
    let config_home = xdg_config_home();
    let app_data_dir = data_home.join(APP_DIR_NAME);
    let config_dir = config_home.join(APP_DIR_NAME);
    let config = load_config(&config_dir);

    let port = port_cli
        .or_else(|| env_non_empty("MIIRU_PORT").and_then(|v| v.parse().ok()))
        .unwrap_or(config.port);

    let db_path = env_non_empty("MIIRU_DB_PATH")
        .map(PathBuf::from)
        .or(config.db_path)
        .unwrap_or_else(|| app_data_dir.join("miiru.db"));

    let data_dir = resolve_data_dir(
        env_non_empty("MIIRU_DATA_DIR")
            .map(PathBuf::from)
            .or(config.data_dir),
        &db_path,
        &app_data_dir,
    );

    let current_exe = std::env::current_exe().ok();
    let assets_dir = resolve_assets_dir(
        env_non_empty("MIIRU_ASSETS_DIR")
            .map(PathBuf::from)
            .or(config.assets_dir),
        current_exe.as_deref(),
        &app_data_dir,
    );

    let trackers_file = resolve_trackers_file(
        env_non_empty("MIIRU_TRACKERS_FILE")
            .map(PathBuf::from)
            .or(config.trackers_file),
        &config_dir,
        &app_data_dir,
    );

    let log_dir = resolve_log_dir(&app_data_dir);
    let log_file = log_dir.join("miiru.log");
    let lock_file = resolve_lock_file(&app_data_dir, port);
    let icons_dir = data_home.join("icons");
    let icon_theme_path = icons_dir.is_dir().then_some(icons_dir);
    let server_bin = resolve_server_bin(current_exe.as_deref());

    ResolvedPaths {
        port,
        url: format!("http://127.0.0.1:{port}"),
        open_browser_on_start: config.open_browser_on_start && !no_browser_cli,
        notify_on_start: config.notify_on_start,
        db_path,
        data_dir,
        assets_dir,
        trackers_file,
        log_file,
        lock_file,
        icon_theme_path,
        server_bin,
    }
}

pub fn open_log_file(log_path: &Path) -> Result<File> {
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create log directory {}", parent.display()))?;
    }
    if let Ok(meta) = fs::metadata(log_path)
        && meta.len() >= MAX_LOG_BYTES
    {
        let rotated = log_path.with_extension("log.1");
        let _ = fs::rename(log_path, rotated);
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .with_context(|| format!("open log file {}", log_path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "miiru-launcher-paths-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loads_partial_config_with_defaults() {
        let dir = make_temp_dir("cfg");
        fs::write(dir.join("config.json"), r#"{"port": 4123}"#).unwrap();
        let cfg = load_config(&dir);
        assert_eq!(cfg.port, 4123);
        assert!(cfg.open_browser_on_start);
        assert!(cfg.notify_on_start);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn resolves_installed_assets_from_prefix() {
        let root = make_temp_dir("prefix");
        let exe = root.join("bin/miiru");
        let assets = root.join("share/miiru/assets");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::create_dir_all(&assets).unwrap();
        fs::write(assets.join("index.html"), "<html>ok</html>").unwrap();

        let resolved = resolve_assets_dir(None, Some(&exe), &root.join("other/miiru"));
        assert_eq!(resolved, Some(assets));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn preserves_legacy_dot_miiru_data_when_present() {
        let root = make_temp_dir("data");
        let app_data = root.join("miiru");
        let legacy = app_data.join(".miiru-data");
        fs::create_dir_all(&legacy).unwrap();
        let db = app_data.join("miiru.db");
        assert_eq!(resolve_data_dir(None, &db, &app_data), legacy);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rotates_oversized_log_file() {
        let root = make_temp_dir("log-rotate");
        let log_path = root.join("miiru.log");
        fs::write(&log_path, vec![b'x'; (MAX_LOG_BYTES + 16) as usize]).unwrap();

        let _file = open_log_file(&log_path).unwrap();
        assert!(log_path.with_extension("log.1").is_file());
        assert_eq!(fs::metadata(&log_path).unwrap().len(), 0);
        let _ = fs::remove_dir_all(root);
    }
}
