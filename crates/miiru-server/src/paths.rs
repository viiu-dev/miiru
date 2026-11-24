use std::path::{Path, PathBuf};

const APP_DIR_NAME: &str = "miiru";

fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn env_abs_path(key: &str) -> Option<PathBuf> {
    env_non_empty(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub fn xdg_data_home() -> Option<PathBuf> {
    if let Some(dir) = env_abs_path("XDG_DATA_HOME") {
        return Some(dir);
    }
    env_abs_path("HOME").map(|home| home.join(".local/share"))
}

#[cfg(not(test))]
pub fn xdg_config_home() -> Option<PathBuf> {
    if let Some(dir) = env_abs_path("XDG_CONFIG_HOME") {
        return Some(dir);
    }
    env_abs_path("HOME").map(|home| home.join(".config"))
}

pub fn xdg_data_dir() -> Option<PathBuf> {
    xdg_data_home().map(|dir| dir.join(APP_DIR_NAME))
}

#[cfg(not(test))]
pub fn xdg_config_dir() -> Option<PathBuf> {
    xdg_config_home().map(|dir| dir.join(APP_DIR_NAME))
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

fn is_valid_assets_dir(dir: &Path) -> bool {
    dir.join("index.html").is_file()
}

pub fn resolve_assets_dir() -> PathBuf {
    resolve_assets_dir_with(
        env_non_empty("MIIRU_ASSETS_DIR").map(PathBuf::from),
        std::env::current_exe().ok(),
        std::env::var_os("CARGO").is_some(),
        xdg_data_dir(),
        xdg_data_dirs(),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets"),
    )
}

fn resolve_assets_dir_with(
    env_override: Option<PathBuf>,
    current_exe: Option<PathBuf>,
    under_cargo: bool,
    xdg_data: Option<PathBuf>,
    system_data_dirs: Vec<PathBuf>,
    manifest_assets: PathBuf,
) -> PathBuf {
    if let Some(dir) = env_override {
        return dir;
    }

    if let Some(exe_dir) = current_exe.as_deref().and_then(Path::parent) {
        if let Some(prefix) = exe_dir.parent() {
            let installed = prefix.join("share").join(APP_DIR_NAME).join("assets");
            if is_valid_assets_dir(&installed) {
                return installed;
            }
        }
        let sibling = exe_dir.join("assets");
        if is_valid_assets_dir(&sibling) {
            return sibling;
        }
    }

    if under_cargo {
        let cwd_assets = PathBuf::from("crates/miiru-server/assets");
        if is_valid_assets_dir(&cwd_assets) {
            return cwd_assets;
        }
        if is_valid_assets_dir(&manifest_assets) {
            return manifest_assets;
        }
    }

    if let Some(data_dir) = xdg_data {
        let xdg_assets = data_dir.join("assets");
        if is_valid_assets_dir(&xdg_assets) {
            return xdg_assets;
        }
    }

    for sys_dir in system_data_dirs {
        let candidate = sys_dir.join(APP_DIR_NAME).join("assets");
        if is_valid_assets_dir(&candidate) {
            return candidate;
        }
    }

    let cwd_assets = PathBuf::from("crates/miiru-server/assets");
    if is_valid_assets_dir(&cwd_assets) {
        return cwd_assets;
    }
    let local_assets = PathBuf::from("assets");
    if is_valid_assets_dir(&local_assets) {
        return local_assets;
    }
    if is_valid_assets_dir(&manifest_assets) {
        return manifest_assets;
    }
    local_assets
}

pub fn resolve_db_path() -> PathBuf {
    resolve_db_path_with(
        env_non_empty("MIIRU_DB_PATH").map(PathBuf::from),
        std::env::current_dir().ok(),
        xdg_data_dir(),
    )
}

fn resolve_db_path_with(
    env_override: Option<PathBuf>,
    cwd: Option<PathBuf>,
    xdg_data: Option<PathBuf>,
) -> PathBuf {
    if let Some(path) = env_override {
        return path;
    }

    // Preserve local developer workflow when launched from a source checkout
    // that already has a local miiru.db alongside Cargo.toml.
    if let Some(cwd) = cwd {
        let local_db = cwd.join("miiru.db");
        if cwd.join("Cargo.toml").is_file() && local_db.is_file() {
            return local_db;
        }
    }

    if let Some(data_dir) = xdg_data {
        return data_dir.join("miiru.db");
    }

    PathBuf::from("miiru.db")
}

pub fn resolve_data_dir(db_path: &Path) -> PathBuf {
    resolve_data_dir_with(
        env_non_empty("MIIRU_DATA_DIR").map(PathBuf::from),
        db_path,
        xdg_data_dir(),
    )
}

fn resolve_data_dir_with(
    env_override: Option<PathBuf>,
    db_path: &Path,
    xdg_data: Option<PathBuf>,
) -> PathBuf {
    if let Some(dir) = env_override {
        return dir;
    }

    if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        let legacy = parent.join(".miiru-data");
        if legacy.exists() {
            return legacy;
        }
        let modern = parent.join("data");
        if modern.exists() {
            return modern;
        }
        if xdg_data.as_deref() == Some(parent) {
            return modern;
        }
        return legacy;
    }

    PathBuf::from(".miiru-data")
}

pub fn resolve_trackers_file() -> PathBuf {
    #[cfg(test)]
    let (xdg_config, xdg_data) = (None, None);
    #[cfg(not(test))]
    let (xdg_config, xdg_data) = (xdg_config_dir(), xdg_data_dir());

    resolve_trackers_file_with(
        env_non_empty("MIIRU_TRACKERS_FILE").map(PathBuf::from),
        xdg_config,
        xdg_data,
    )
}

fn resolve_trackers_file_with(
    env_override: Option<PathBuf>,
    xdg_config: Option<PathBuf>,
    xdg_data: Option<PathBuf>,
) -> PathBuf {
    if let Some(path) = env_override {
        return path;
    }
    if let Some(cfg_dir) = xdg_config {
        let candidate = cfg_dir.join("trackers.json");
        if candidate.is_file() {
            return candidate;
        }
    }
    if let Some(data_dir) = xdg_data {
        let candidate = data_dir.join(".miiru-trackers.json");
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(".miiru-trackers.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "miiru-paths-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn assets_resolution_prefers_installed_prefix_over_manifest() {
        let root = make_temp_dir("assets-prefix");
        let bin_exe = root.join("bin/miiru-server");
        let installed_assets = root.join("share/miiru/assets");
        let manifest_assets = root.join("src/assets");
        fs::create_dir_all(bin_exe.parent().unwrap()).unwrap();
        fs::create_dir_all(&installed_assets).unwrap();
        fs::create_dir_all(&manifest_assets).unwrap();
        fs::write(installed_assets.join("index.html"), "<html>installed</html>").unwrap();
        fs::write(manifest_assets.join("index.html"), "<html>manifest</html>").unwrap();

        let resolved = resolve_assets_dir_with(
            None,
            Some(bin_exe),
            false,
            None,
            vec![],
            manifest_assets,
        );
        assert_eq!(resolved, installed_assets);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn assets_resolution_uses_xdg_data_dir_from_unrelated_cwd() {
        let root = make_temp_dir("assets-xdg");
        let xdg_miiru = root.join("xdg/miiru");
        let xdg_assets = xdg_miiru.join("assets");
        fs::create_dir_all(&xdg_assets).unwrap();
        fs::write(xdg_assets.join("index.html"), "<html>xdg</html>").unwrap();

        let resolved = resolve_assets_dir_with(
            None,
            Some(root.join("elsewhere/miiru-server")),
            false,
            Some(xdg_miiru),
            vec![],
            root.join("missing/assets"),
        );
        assert_eq!(resolved, xdg_assets);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn db_path_uses_xdg_outside_repo_and_preserves_repo_checkout() {
        let root = make_temp_dir("db-path");
        let repo = root.join("repo");
        let xdg = root.join("xdg/miiru");
        fs::create_dir_all(&repo).unwrap();
        fs::write(repo.join("Cargo.toml"), "[workspace]\n").unwrap();
        fs::write(repo.join("miiru.db"), b"sqlite").unwrap();

        let from_repo = resolve_db_path_with(None, Some(repo.clone()), Some(xdg.clone()));
        assert_eq!(from_repo, repo.join("miiru.db"));

        let from_tmp = resolve_db_path_with(None, Some(PathBuf::from("/tmp")), Some(xdg.clone()));
        assert_eq!(from_tmp, xdg.join("miiru.db"));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn data_dir_respects_existing_legacy_and_xdg_layout() {
        let root = make_temp_dir("data-dir");
        let xdg = root.join("xdg/miiru");
        fs::create_dir_all(&xdg).unwrap();
        let db = xdg.join("miiru.db");

        // Fresh XDG dir uses `data`
        assert_eq!(
            resolve_data_dir_with(None, &db, Some(xdg.clone())),
            xdg.join("data")
        );

        // If `.miiru-data` exists next to db, preserve it
        fs::create_dir_all(xdg.join(".miiru-data")).unwrap();
        assert_eq!(
            resolve_data_dir_with(None, &db, Some(xdg.clone())),
            xdg.join(".miiru-data")
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn trackers_file_prefers_xdg_config_over_cwd() {
        let root = make_temp_dir("trackers");
        let cfg = root.join("config/miiru");
        fs::create_dir_all(&cfg).unwrap();
        let trackers = cfg.join("trackers.json");
        fs::write(&trackers, "[]").unwrap();

        assert_eq!(
            resolve_trackers_file_with(None, Some(cfg), None),
            trackers
        );
        let _ = fs::remove_dir_all(root);
    }
}
