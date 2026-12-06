use std::{
    io::{Cursor, Read, Seek},
    path::PathBuf,
    time::Duration,
};

use anyhow::{Context, bail, ensure};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use miiru_shared::plugins::{AIRPLANE_ID, InstalledPlugin};
use serde::Deserialize;
use tokio_util::io::ReaderStream;
use url::Url;
use zip::ZipArchive;

use crate::{AppState, json_error};

const MIB: usize = 1024 * 1024;
const PACKAGE_LIMIT: usize = 8 * MIB;
const MODEL_LIMIT: usize = 128 * MIB;
const PACKAGE: &str = "miiru-plugin.zip";
const MANIFEST: &str = "miiru-plugin.json";
const MODULE: &str = "airplane-player.js";
const STYLESHEET: &str = "airplane-player.css";
const MODEL: &str = "cockpit.glb";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/plugins", get(list))
        .route("/api/plugins/{id}", delete(uninstall))
        .route("/api/plugins/github", post(install_github))
        .route(
            "/api/plugins/package",
            post(install_package).layer(DefaultBodyLimit::max(PACKAGE_LIMIT)),
        )
        .route(
            "/api/plugins/airplane-player/model",
            put(upload_model).layer(DefaultBodyLimit::max(MODEL_LIMIT)),
        )
        .route("/plugins/airplane-player/{asset}", get(asset))
        .route_layer(axum::middleware::from_fn(crate::local_origin))
}

#[derive(Deserialize)]
struct Manifest {
    id: String,
    api_version: u32,
    version: String,
}

fn read_entry<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    name: &str,
    limit: usize,
) -> anyhow::Result<Vec<u8>> {
    let entry = zip
        .by_name(name)
        .with_context(|| format!("Missing {name}"))?;
    ensure!(
        entry.is_file() && entry.size() <= limit as u64,
        "Invalid size for {name}"
    );
    let mut data = Vec::new();
    entry.take(limit as u64 + 1).read_to_end(&mut data)?;
    ensure!(
        !data.is_empty() && data.len() <= limit,
        "Invalid size for {name}"
    );
    Ok(data)
}

fn read_manifest<R: Read + Seek>(zip: &mut ZipArchive<R>) -> anyhow::Result<Manifest> {
    let manifest: Manifest = serde_json::from_slice(&read_entry(zip, MANIFEST, 4096)?)?;
    ensure!(
        manifest.id == AIRPLANE_ID && manifest.api_version == 1,
        "Unsupported Miiru plugin or API version"
    );
    ensure!(
        !manifest.version.is_empty()
            && manifest.version.len() <= 64
            && manifest
                .version
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".-+".contains(&byte)),
        "Invalid plugin version"
    );
    Ok(manifest)
}

fn installed_package(state: &AppState) -> PathBuf {
    state.data_dir.join("plugins").join(AIRPLANE_ID)
}

fn status(dir: &std::path::Path, bytes: &[u8]) -> anyhow::Result<InstalledPlugin> {
    let manifest = read_manifest(&mut ZipArchive::new(Cursor::new(bytes))?)?;
    Ok(InstalledPlugin {
        id: manifest.id,
        version: manifest.version,
        configured: dir.join(MODEL).is_file(),
    })
}

async fn list(State(state): State<AppState>) -> Response {
    let dir = installed_package(&state);
    let bytes = match tokio::fs::read(dir.join(PACKAGE)).await {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Json(Vec::<InstalledPlugin>::new()).into_response();
        }
        Err(err) => return storage_error(err),
    };
    match status(&dir, &bytes) {
        Ok(plugin) => Json(vec![plugin]).into_response(),
        Err(err) => storage_error(err),
    }
}

async fn uninstall(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    if id != AIRPLANE_ID {
        return json_error(StatusCode::NOT_FOUND, "Unknown plugin.");
    }
    let _guard = state.plugin_write.lock().await;
    let dir = installed_package(&state);
    if let Err(err) = tokio::fs::remove_dir_all(&dir).await
        && err.kind() != std::io::ErrorKind::NotFound
    {
        return storage_error(err);
    }
    if let Ok(mut settings) = state.db.get_settings(None)
        && settings.general.player_kind == miiru_shared::PlayerKind::Airplane
    {
        settings.general.player_kind = miiru_shared::PlayerKind::Aikyatchi;
        let _ = state.db.save_settings(None, settings, None, None);
    }
    StatusCode::NO_CONTENT.into_response()
}

fn storage_error(err: impl std::fmt::Display) -> Response {
    tracing::error!("Miiru plugin storage error: {err}");
    json_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not read or write Miiru plugin data.",
    )
}

async fn write_atomic(dir: &std::path::Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    let pending = dir.join(format!(".{name}.pending"));
    let result = async {
        tokio::fs::write(&pending, bytes).await?;
        tokio::fs::rename(&pending, dir.join(name)).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(pending).await;
    }
    result
}

async fn install(state: AppState, bytes: Bytes) -> Response {
    let dir = installed_package(&state);
    let validated = tokio::task::spawn_blocking(move || {
        let mut archive = ZipArchive::new(Cursor::new(&bytes))?;
        ensure!(
            archive.len() == 3,
            "Expected a manifest, JavaScript module, and stylesheet"
        );
        let manifest = read_manifest(&mut archive)?;
        for name in [MODULE, STYLESHEET] {
            String::from_utf8(read_entry(&mut archive, name, PACKAGE_LIMIT)?)
                .with_context(|| format!("{name} must contain UTF-8 text"))?;
        }
        Ok::<_, anyhow::Error>((manifest, bytes))
    })
    .await;
    let (manifest, bytes) = match validated {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            return json_error(
                StatusCode::BAD_REQUEST,
                format!("Invalid plugin package. {err}"),
            );
        }
        Err(err) => return storage_error(err),
    };
    let _lock = state.plugin_write.lock().await;
    match tokio::fs::read(dir.join(PACKAGE)).await {
        Ok(previous) if previous.as_slice() != bytes.as_ref() => match status(&dir, &previous) {
            Ok(plugin) if plugin.version == manifest.version => {
                return json_error(
                    StatusCode::CONFLICT,
                    "A different package already uses this version. Build with a new version.",
                );
            }
            Ok(_) => {}
            Err(err) => return storage_error(err),
        },
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return storage_error(err),
    }
    if let Err(err) = write_atomic(&dir, PACKAGE, &bytes).await {
        return storage_error(err);
    }
    Json(InstalledPlugin {
        id: manifest.id,
        version: manifest.version,
        configured: dir.join(MODEL).is_file(),
    })
    .into_response()
}

async fn install_package(State(state): State<AppState>, bytes: Bytes) -> Response {
    install(state, bytes).await
}

#[derive(Deserialize)]
struct GitHubInstall {
    repository: String,
}

#[derive(Deserialize)]
struct Release {
    assets: Vec<ReleaseAsset>,
}

#[derive(Deserialize)]
struct ReleaseAsset {
    id: u64,
    name: String,
    size: usize,
}

fn github_repository(input: &str) -> anyhow::Result<(String, String)> {
    let url = Url::parse(input.trim())?;
    ensure!(
        url.scheme() == "https"
            && url.host_str() == Some("github.com")
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Expected an HTTPS GitHub repository URL"
    );
    let parts: Vec<_> = url.path().trim_end_matches('/').split('/').collect();
    let ["", owner, repo] = parts.as_slice() else {
        bail!("Expected a GitHub owner and repository");
    };
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    for part in [*owner, repo] {
        ensure!(
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte)),
            "Invalid GitHub repository name"
        );
    }
    Ok((owner.to_string(), repo.to_string()))
}

async fn bounded_download(
    mut response: reqwest::Response,
    limit: usize,
) -> anyhow::Result<Vec<u8>> {
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        bail!(
            "GitHub could not find the release or asset. For a private repository, check MIIRU_GITHUB_TOKEN and its repository access."
        );
    }
    ensure!(
        response.status().is_success(),
        "GitHub returned HTTP {}",
        response.status()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            chunk.len() <= limit - bytes.len(),
            "GitHub download exceeds the size limit"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn fetch_release(owner: &str, repo: &str) -> anyhow::Result<Bytes> {
    let client = reqwest::Client::builder()
        .user_agent("Miiru plugins")
        .timeout(Duration::from_secs(45))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 5
                && attempt.url().scheme() == "https"
                && matches!(
                    attempt.url().host_str(),
                    Some(
                        "api.github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                )
            {
                attempt.follow()
            } else {
                attempt.error("Unexpected GitHub release redirect")
            }
        }))
        .build()?;
    let token = std::env::var("MIIRU_GITHUB_TOKEN")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let base = format!("https://api.github.com/repos/{owner}/{repo}/releases");
    let request = |url: String, accept: &'static str| {
        let request = client.get(url).header(reqwest::header::ACCEPT, accept);
        if let Some(token) = &token {
            request.bearer_auth(token)
        } else {
            request
        }
    };
    let metadata = request(format!("{base}/latest"), "application/vnd.github+json")
        .send()
        .await?;
    let release: Release = serde_json::from_slice(&bounded_download(metadata, 2 * MIB).await?)?;
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == PACKAGE)
        .context("The latest GitHub release has no miiru-plugin.zip asset")?;
    ensure!(
        asset.size > 0 && asset.size <= PACKAGE_LIMIT,
        "Invalid plugin download size"
    );
    let response = request(
        format!("{base}/assets/{}", asset.id),
        "application/octet-stream",
    )
    .send()
    .await?;
    let bytes = bounded_download(response, PACKAGE_LIMIT).await?;
    ensure!(
        bytes.len() == asset.size,
        "The plugin download size differs from the GitHub release"
    );
    Ok(Bytes::from(bytes))
}

async fn install_github(
    State(state): State<AppState>,
    Json(input): Json<GitHubInstall>,
) -> Response {
    let Ok((owner, repo)) = github_repository(&input.repository) else {
        return json_error(
            StatusCode::BAD_REQUEST,
            "Enter a GitHub repository URL such as https://github.com/owner/repository.",
        );
    };
    match fetch_release(&owner, &repo).await {
        Ok(bytes) => install(state, bytes).await,
        Err(err) => json_error(StatusCode::BAD_GATEWAY, err),
    }
}

fn valid_glb(bytes: &[u8]) -> bool {
    if bytes.len() < 20 || &bytes[..8] != b"glTF\x02\0\0\0" {
        return false;
    }
    let number =
        |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
    let json_len = number(12);
    if number(8) != bytes.len() || json_len > bytes.len() - 20 || &bytes[16..20] != b"JSON" {
        return false;
    }
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes[20..20 + json_len]) else {
        return false;
    };
    json.pointer("/asset/version")
        .and_then(|value| value.as_str())
        == Some("2.0")
        && json
            .get("meshes")
            .and_then(|value| value.as_array())
            .is_some_and(|meshes| !meshes.is_empty())
        && ["buffers", "images"].iter().all(|key| {
            json.get(key)
                .and_then(|value| value.as_array())
                .is_none_or(|entries| {
                    entries.iter().all(|entry| {
                        entry.get("uri").is_none_or(|uri| {
                            uri.as_str().is_some_and(|uri| uri.starts_with("data:"))
                        })
                    })
                })
        })
}

async fn upload_model(State(state): State<AppState>, bytes: Bytes) -> Response {
    let checked = tokio::task::spawn_blocking(move || (valid_glb(&bytes), bytes)).await;
    let bytes = match checked {
        Ok((true, bytes)) => bytes,
        Ok((false, _)) => {
            return json_error(
                StatusCode::BAD_REQUEST,
                "Select a self-contained glTF 2.0 cockpit model (.glb).",
            );
        }
        Err(err) => return storage_error(err),
    };
    let dir = installed_package(&state);
    let _lock = state.plugin_write.lock().await;
    let package = match tokio::fs::read(dir.join(PACKAGE)).await {
        Ok(package) => package,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return json_error(StatusCode::NOT_FOUND, "Install Airplane Player first.");
        }
        Err(err) => return storage_error(err),
    };
    let mut plugin = match status(&dir, &package) {
        Ok(plugin) => plugin,
        Err(err) => return storage_error(err),
    };
    if let Err(err) = write_atomic(&dir, MODEL, &bytes).await {
        return storage_error(err);
    }
    plugin.configured = true;
    Json(plugin).into_response()
}

async fn asset(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let dir = installed_package(&state);
    let headers = [
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    if name == MODEL {
        return match tokio::fs::File::open(dir.join(MODEL)).await {
            Ok(file) => {
                let Ok(metadata) = file.metadata().await else {
                    return StatusCode::NOT_FOUND.into_response();
                };
                (
                    headers,
                    [(header::CONTENT_TYPE, "model/gltf-binary")],
                    [(header::CONTENT_LENGTH, metadata.len().to_string())],
                    Body::from_stream(ReaderStream::new(file)),
                )
                    .into_response()
            }
            Err(_) => StatusCode::NOT_FOUND.into_response(),
        };
    }
    let content_type = match name.as_str() {
        MODULE => "text/javascript; charset=utf-8",
        STYLESHEET => "text/css; charset=utf-8",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let result = tokio::task::spawn_blocking(move || {
        let file = std::fs::File::open(dir.join(PACKAGE))?;
        read_entry(&mut ZipArchive::new(file)?, &name, PACKAGE_LIMIT)
    })
    .await;
    match result {
        Ok(Ok(bytes)) => (headers, [(header::CONTENT_TYPE, content_type)], bytes).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
