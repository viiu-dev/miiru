use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::{Json, extract::State, http::StatusCode, response::{IntoResponse, Response}};
use chrono::Utc;
use miiru_shared::{DismissUpdateRequest, UpdateState, UpdateStatus};
use parking_lot::RwLock;
use serde::Deserialize;
use tokio::process::Command;

use crate::{AppState, json_error};

const CHECK_INTERVAL: Duration = Duration::from_secs(30 * 60);
const INITIAL_CHECK_DELAY: Duration = Duration::from_secs(12);

#[derive(Debug, Clone, Deserialize)]
struct InstallMeta {
    #[serde(default)]
    repo_dir: String,
    #[serde(default)]
    repo_slug: String,
    #[serde(default)]
    branch: String,
    #[serde(default)]
    installed_commit: String,
    #[serde(default)]
    installed_version: String,
}

#[derive(Clone)]
pub struct UpdateManager {
    inner: Arc<RwLock<UpdateStatus>>,
    repo_dir: Option<PathBuf>,
    update_lock: Arc<tokio::sync::Mutex<()>>,
}

impl UpdateManager {
    pub fn new(data_dir: &Path) -> Self {
        let meta = load_install_meta(data_dir);
        let build_commit = env!("MIIRU_BUILD_COMMIT").trim().to_string();
        let build_branch = {
            let b = env!("MIIRU_BUILD_BRANCH").trim();
            if b.is_empty() { "main" } else { b }.to_string()
        };
        let build_repo = {
            let r = env!("MIIRU_BUILD_REPO").trim();
            if r.is_empty() { "viiu-dev/miiru" } else { r }.to_string()
        };
        let build_version = env!("CARGO_PKG_VERSION").to_string();

        let is_installed_client = meta.is_some();
        let (current_version, current_commit, repo, branch, repo_dir) = if let Some(m) = meta {
            let ver = if m.installed_version.trim().is_empty() {
                build_version
            } else {
                m.installed_version.trim().to_string()
            };
            let commit = if !build_commit.is_empty() {
                build_commit
            } else {
                m.installed_commit.trim().to_string()
            };
            let slug = if m.repo_slug.trim().is_empty() {
                build_repo
            } else {
                m.repo_slug.trim().to_string()
            };
            let br = if m.branch.trim().is_empty() {
                build_branch
            } else {
                m.branch.trim().to_string()
            };
            let dir = PathBuf::from(m.repo_dir.trim());
            let valid_dir = (dir.is_dir() && dir.join("scripts/install.sh").is_file()).then_some(dir);
            (ver, commit, slug, br, valid_dir)
        } else {
            (build_version, build_commit, build_repo, build_branch, None)
        };

        let current_commit_short = short_sha(&current_commit);
        let can_auto_update = repo_dir.is_some();

        let status = UpdateStatus {
            current_version,
            current_commit,
            current_commit_short,
            repo,
            branch,
            is_installed_client,
            can_auto_update,
            update_available: false,
            update_kind: None,
            latest_version: None,
            latest_commit: None,
            latest_commit_short: None,
            latest_commit_message: None,
            latest_commit_date: None,
            release_url: None,
            compare_url: None,
            state: UpdateState::Idle,
            dismissed: false,
            last_checked_at: None,
            last_error: None,
            progress_message: None,
        };

        Self {
            inner: Arc::new(RwLock::new(status)),
            repo_dir,
            update_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn snapshot(&self, dismissed_ref: Option<&str>) -> UpdateStatus {
        let mut s = self.inner.read().clone();
        s.dismissed = is_ref_dismissed(&s, dismissed_ref);
        s
    }

    pub async fn check_now(
        &self,
        http: &reqwest::Client,
        dismissed_ref: Option<&str>,
    ) -> UpdateStatus {
        let (repo, branch, current_version, current_commit) = {
            let mut st = self.inner.write();
            if st.state == UpdateState::Updating {
                let mut snap = st.clone();
                snap.dismissed = is_ref_dismissed(&snap, dismissed_ref);
                return snap;
            }
            st.state = UpdateState::Checking;
            st.last_error = None;
            (
                st.repo.clone(),
                st.branch.clone(),
                st.current_version.clone(),
                st.current_commit.clone(),
            )
        };

        let ua = format!("miiru/{current_version}");
        let commit_url = format!("https://api.github.com/repos/{repo}/commits/{branch}");
        let release_url = format!("https://api.github.com/repos/{repo}/releases/latest");

        let (commit_res, release_res) = tokio::join!(
            http.get(&commit_url)
                .header(reqwest::header::USER_AGENT, &ua)
                .header(reqwest::header::ACCEPT, "application/vnd.github+json")
                .timeout(Duration::from_secs(12))
                .send(),
            http.get(&release_url)
                .header(reqwest::header::USER_AGENT, &ua)
                .header(reqwest::header::ACCEPT, "application/vnd.github+json")
                .timeout(Duration::from_secs(12))
                .send(),
        );

        let mut latest_commit: Option<String> = None;
        let mut latest_commit_message: Option<String> = None;
        let mut latest_commit_date: Option<String> = None;
        let mut fetch_error: Option<String> = None;

        match commit_res {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    latest_commit = val
                        .get("sha")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    latest_commit_message = val
                        .pointer("/commit/message")
                        .and_then(|v| v.as_str())
                        .and_then(|m| m.lines().next())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    latest_commit_date = val
                        .pointer("/commit/committer/date")
                        .or_else(|| val.pointer("/commit/author/date"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                }
            }
            Ok(resp) => {
                fetch_error = Some(format!("GitHub returned HTTP {}", resp.status()));
            }
            Err(err) => {
                fetch_error = Some(format!("Could not reach GitHub: {err}"));
            }
        }

        let mut latest_version: Option<String> = None;
        let mut html_release_url: Option<String> = None;
        if let Ok(resp) = release_res
            && resp.status().is_success()
            && let Ok(val) = resp.json::<serde_json::Value>().await
        {
            latest_version = val
                .get("tag_name")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().trim_start_matches('v').to_string())
                .filter(|s| !s.is_empty());
            html_release_url = val
                .get("html_url")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }

        let version_newer = latest_version
            .as_deref()
            .is_some_and(|lv| is_version_newer(&current_version, lv));
        let commit_newer = match (&current_commit, &latest_commit) {
            (cur, Some(lat)) if !cur.is_empty() && !lat.is_empty() => !cur.eq_ignore_ascii_case(lat),
            _ => false,
        };

        let update_available = version_newer || commit_newer;
        let update_kind = if version_newer {
            Some("release".to_string())
        } else if commit_newer {
            Some("commit".to_string())
        } else {
            None
        };

        let latest_commit_short = latest_commit.as_deref().map(short_sha);
        let compare_url = match (
            short_sha(&current_commit).as_str(),
            latest_commit_short.as_deref(),
        ) {
            (cur, Some(lat)) if !cur.is_empty() && !lat.is_empty() && cur != lat => {
                Some(format!("https://github.com/{repo}/compare/{cur}...{lat}"))
            }
            _ => html_release_url
                .clone()
                .or_else(|| Some(format!("https://github.com/{repo}/commits/{branch}"))),
        };

        let mut st = self.inner.write();
        st.last_checked_at = Some(Utc::now().to_rfc3339());
        if let Some(err) = fetch_error
            && latest_commit.is_none()
            && latest_version.is_none()
        {
            st.last_error = Some(err);
            st.state = UpdateState::Error;
        } else {
            st.latest_version = latest_version;
            st.latest_commit = latest_commit;
            st.latest_commit_short = latest_commit_short;
            st.latest_commit_message = latest_commit_message;
            st.latest_commit_date = latest_commit_date;
            st.release_url = html_release_url;
            st.compare_url = compare_url;
            st.update_available = update_available;
            st.update_kind = update_kind;
            st.last_error = None;
            if st.state != UpdateState::RestartRequired {
                st.state = UpdateState::Idle;
            }
        }
        let mut snap = st.clone();
        snap.dismissed = is_ref_dismissed(&snap, dismissed_ref);
        snap
    }

    pub fn start_install(&self) -> Result<UpdateStatus, String> {
        let Some(repo_dir) = self.repo_dir.clone() else {
            return Err(
                "Auto-update is only available for clients installed via scripts/install.sh."
                    .to_string(),
            );
        };
        let branch = {
            let mut st = self.inner.write();
            if st.state == UpdateState::Updating {
                return Ok(st.clone());
            }
            st.state = UpdateState::Updating;
            st.last_error = None;
            st.progress_message = Some("Fetching latest changes from GitHub…".to_string());
            st.branch.clone()
        };

        let manager = self.clone();
        tokio::spawn(async move {
            let _guard = manager.update_lock.lock().await;
            let result = run_source_update(&manager, &repo_dir, &branch).await;
            let mut st = manager.inner.write();
            match result {
                Ok(new_sha) => {
                    if !new_sha.is_empty() {
                        st.current_commit = new_sha.clone();
                        st.current_commit_short = short_sha(&new_sha);
                    }
                    st.update_available = false;
                    st.state = UpdateState::RestartRequired;
                    st.last_error = None;
                    st.progress_message = Some(
                        "Update installed! Restart Miiru to run the new version.".to_string(),
                    );
                }
                Err(err) => {
                    st.state = UpdateState::Error;
                    st.last_error = Some(err);
                    st.progress_message = None;
                }
            }
        });

        Ok(self.inner.read().clone())
    }
}

async fn run_source_update(
    manager: &UpdateManager,
    repo_dir: &Path,
    branch: &str,
) -> Result<String, String> {
    let fetch = Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(["fetch", "origin", branch])
        .output()
        .await
        .map_err(|e| format!("Could not run git fetch: {e}"))?;
    if !fetch.status.success() {
        return Err(format!(
            "git fetch failed: {}",
            String::from_utf8_lossy(&fetch.stderr).trim()
        ));
    }

    manager.inner.write().progress_message = Some("Pulling latest commits…".to_string());
    let pull = Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(["pull", "--ff-only", "origin", branch])
        .output()
        .await
        .map_err(|e| format!("Could not run git pull: {e}"))?;
    if !pull.status.success() {
        return Err(format!(
            "git pull --ff-only failed (local uncommitted changes or diverged branch?): {}",
            String::from_utf8_lossy(&pull.stderr).trim()
        ));
    }

    manager.inner.write().progress_message =
        Some("Building and installing updated Miiru binaries…".to_string());
    let install_script = repo_dir.join("scripts/install.sh");
    let install = Command::new("sh")
        .arg(&install_script)
        .current_dir(repo_dir)
        .output()
        .await
        .map_err(|e| format!("Could not run scripts/install.sh: {e}"))?;
    if !install.status.success() {
        let stderr = String::from_utf8_lossy(&install.stderr);
        let tail: String = stderr
            .lines()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(format!("Update build/install failed: {tail}"));
    }

    let head = Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .await
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    Ok(head)
}

fn load_install_meta(data_dir: &Path) -> Option<InstallMeta> {
    let mut candidates = vec![data_dir.join("install-meta.json")];
    if let Some(parent) = data_dir.parent() {
        candidates.push(parent.join("install-meta.json"));
    }
    if let Some(xdg) = crate::paths::xdg_data_dir() {
        candidates.push(xdg.join("install-meta.json"));
    }
    for path in candidates {
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(meta) = serde_json::from_str::<InstallMeta>(&raw)
        {
            return Some(meta);
        }
    }
    None
}

fn short_sha(sha: &str) -> String {
    sha.trim().chars().take(7).collect()
}

pub fn is_version_newer(current: &str, latest: &str) -> bool {
    let parse = |s: &str| -> Option<(u64, u64, u64)> {
        let clean = s.trim().trim_start_matches('v').split('-').next()?;
        let mut parts = clean.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next().unwrap_or("0").parse().ok()?;
        let patch = parts.next().unwrap_or("0").parse().ok()?;
        Some((major, minor, patch))
    };
    match (parse(current), parse(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

fn active_update_ref(status: &UpdateStatus) -> Option<&str> {
    status
        .latest_commit
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| status.latest_version.as_deref().filter(|s| !s.is_empty()))
}

fn is_ref_dismissed(status: &UpdateStatus, dismissed_ref: Option<&str>) -> bool {
    match (active_update_ref(status), dismissed_ref) {
        (Some(active), Some(dismissed)) => active.eq_ignore_ascii_case(dismissed.trim()),
        _ => false,
    }
}

pub async fn monitor(state: AppState) {
    tokio::time::sleep(INITIAL_CHECK_DELAY).await;
    loop {
        let settings = state.db.get_settings(None).ok();
        let enabled = settings
            .as_ref()
            .map(|s| s.general.auto_check_updates)
            .unwrap_or(true);
        if enabled {
            let dismissed = settings
                .as_ref()
                .and_then(|s| s.general.dismissed_update_ref.as_deref());
            let _ = state.updater.check_now(&state.http, dismissed).await;
        }
        tokio::time::sleep(CHECK_INTERVAL).await;
    }
}

pub async fn get_status(State(state): State<AppState>) -> Response {
    let dismissed = state
        .db
        .get_settings(None)
        .ok()
        .and_then(|s| s.general.dismissed_update_ref);
    Json(state.updater.snapshot(dismissed.as_deref())).into_response()
}

pub async fn check_updates(State(state): State<AppState>) -> Response {
    let dismissed = state
        .db
        .get_settings(None)
        .ok()
        .and_then(|s| s.general.dismissed_update_ref);
    let status = state
        .updater
        .check_now(&state.http, dismissed.as_deref())
        .await;
    Json(status).into_response()
}

pub async fn install_update(State(state): State<AppState>) -> Response {
    match state.updater.start_install() {
        Ok(status) => Json(status).into_response(),
        Err(msg) => json_error(StatusCode::BAD_REQUEST, msg),
    }
}

pub async fn dismiss_update(
    State(state): State<AppState>,
    Json(req): Json<DismissUpdateRequest>,
) -> Response {
    let trimmed = req.update_ref.trim().to_string();
    let mut settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    settings.general.dismissed_update_ref = (!trimmed.is_empty()).then_some(trimmed.clone());
    if let Err(e) = state.db.save_settings(None, settings, None, None) {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, e);
    }
    Json(state.updater.snapshot(Some(&trimmed))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions_correctly() {
        assert!(is_version_newer("0.1.0", "0.2.0"));
        assert!(is_version_newer("0.1.0", "v0.1.1"));
        assert!(is_version_newer("1.2.3", "2.0.0"));
        assert!(!is_version_newer("0.2.0", "0.2.0"));
        assert!(!is_version_newer("0.2.0", "0.1.9"));
    }
}
