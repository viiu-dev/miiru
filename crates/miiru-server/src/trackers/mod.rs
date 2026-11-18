pub mod custom;
pub mod flaresolverr;
pub mod html_indexer;
pub mod magnet;
pub mod rss_indexer;

use anyhow::{bail, Context, Result};
use futures::future::join_all;
use miiru_shared::{
    AppSettings, StartStreamRequest, TorrentSearchResponse, TorrentSearchResult, TrackerConfig,
    TrackerKind,
};

use flaresolverr::FlareSolverrClient;

/// Checks HTTP status and response text for Cloudflare challenge markers.
pub fn is_cloudflare_blocked(status: reqwest::StatusCode, headers: &reqwest::header::HeaderMap, body: &str) -> bool {
    if headers.contains_key("cf-mitigated") {
        return true;
    }
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::SERVICE_UNAVAILABLE {
        let lower = body.to_ascii_lowercase();
        if lower.contains("just a moment")
            || lower.contains("cf-browser-verification")
            || lower.contains("challenge-platform")
            || headers.contains_key("cf-ray")
        {
            return true;
        }
    }
    false
}

/// Fetches a URL directly, or routes through FlareSolverr when `tracker.use_flaresolverr`
/// is enabled OR a Cloudflare challenge is encountered while FlareSolverr is enabled.
pub async fn fetch_with_fallback(
    http: &reqwest::Client,
    flare: &FlareSolverrClient,
    flare_cfg: &miiru_shared::FlareSolverrConfig,
    tracker: &TrackerConfig,
    url: &str,
) -> Result<String> {
    if tracker.use_flaresolverr {
        if !flare_cfg.enabled {
            bail!(
                "Tracker '{}' is set to use FlareSolverr, but FlareSolverr is disabled in Settings.",
                tracker.name
            );
        }
        return flare.fetch_get(flare_cfg, url).await;
    }

    let resp = http
        .get(url)
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
        )
        .send()
        .await
        .with_context(|| format!("GET {url}"))?;

    let status = resp.status();
    let headers = resp.headers().clone();
    let body = resp.text().await.with_context(|| format!("read {url}"))?;

    if is_cloudflare_blocked(status, &headers, &body) {
        if flare_cfg.enabled {
            tracing::info!(tracker = %tracker.name, url, "Cloudflare challenge detected; retrying via FlareSolverr");
            return flare.fetch_get(flare_cfg, url).await;
        }
        bail!(
            "Tracker '{}' returned Cloudflare verification (HTTP {}). Enable FlareSolverr in Settings -> Trackers.",
            tracker.name,
            status.as_u16()
        );
    }

    if !status.is_success() {
        bail!("Tracker '{}' returned HTTP {}", tracker.name, status.as_u16());
    }

    Ok(body)
}

pub async fn search_across_trackers(
    http: &reqwest::Client,
    flare: &FlareSolverrClient,
    settings: &AppSettings,
    query: &str,
    tracker_filter: Option<&str>,
) -> TorrentSearchResponse {
    let selected: Vec<&TrackerConfig> = settings
        .trackers
        .iter()
        .filter(|t| match tracker_filter {
            Some(id) if !id.is_empty() && id != "all" => t.id == id,
            _ => t.enabled,
        })
        .collect();

    if selected.is_empty() {
        return TorrentSearchResponse {
            results: Vec::new(),
            warnings: vec!["No matching trackers are enabled. Check Settings -> Trackers.".into()],
        };
    }

    let futs = selected.into_iter().map(|tracker| {
        let http = http.clone();
        let flare = flare.clone();
        let flare_cfg = settings.flaresolverr.clone();
        let tracker = tracker.clone();
        let q = query.to_string();

        async move {
            let res = match tracker.kind {
                TrackerKind::Magnet => Ok(magnet::search_magnet(&tracker, &q)),
                TrackerKind::RssIndexer => {
                    rss_indexer::search_rss_indexer(&http, &flare, &flare_cfg, &tracker, &q).await
                }
                TrackerKind::HtmlIndexer => {
                    html_indexer::search_html_indexer(&http, &flare, &flare_cfg, &tracker, &q).await
                }
                TrackerKind::CustomRss | TrackerKind::CustomTorznab => {
                    custom::search_custom(&http, &flare, &flare_cfg, &tracker, &q).await
                }
            };
            (tracker.name, res)
        }
    });

    let outcomes = join_all(futs).await;
    let mut results: Vec<TorrentSearchResult> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    for (name, outcome) in outcomes {
        match outcome {
            Ok(mut items) => results.append(&mut items),
            Err(e) => warnings.push(format!("{name}: {e:#}")),
        }
    }

    // Sort highest seeders first
    results.sort_by(|a, b| b.seeders.unwrap_or(0).cmp(&a.seeders.unwrap_or(0)));

    TorrentSearchResponse { results, warnings }
}

/// Resolves a `StartStreamRequest` into a direct `magnet:?` or `.torrent` URL suitable for `librqbit`.
pub async fn resolve_playable_url(
    http: &reqwest::Client,
    flare: &FlareSolverrClient,
    settings: &AppSettings,
    req: &StartStreamRequest,
) -> Result<String> {
    let raw = req.magnet_or_url.trim();
    if raw.starts_with("magnet:?") || raw.ends_with(".torrent") {
        return Ok(raw.to_string());
    }
    if raw.len() == 40 && raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(format!("magnet:?xt=urn:btih:{}", raw.to_ascii_lowercase()));
    }

    // If it's an HTML indexer detail page URL, scrape the magnet link now (using FlareSolverr if needed)
    if let Some(tracker) = settings
        .trackers
        .iter()
        .find(|t| req.tracker_id.as_deref() == Some(t.id.as_str()) && t.kind == TrackerKind::HtmlIndexer)
    {
        let page = req.page_url.as_deref().unwrap_or(raw);
        return html_indexer::resolve_html_indexer_magnet(http, flare, &settings.flaresolverr, tracker, page).await;
    }

    if raw.starts_with("http://") || raw.starts_with("https://") {
        return Ok(raw.to_string());
    }

    bail!("Unsupported torrent link format: {raw}")
}
