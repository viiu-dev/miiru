use std::time::Duration;

use anyhow::{Context, Result};
use miiru_shared::{format_bytes, FlareSolverrConfig, TorrentSearchResult, TrackerConfig};
use scraper::{Html, Selector};
use serde::Deserialize;

use super::{fetch_with_fallback, flaresolverr::FlareSolverrClient};

const APIBAY_TRACKERS: &[&str] = &[
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://exodus.desync.com:6969/announce",
];

#[derive(Deserialize)]
struct ApiBayRow {
    id: String,
    name: String,
    info_hash: String,
    leechers: String,
    seeders: String,
    size: String,
}

pub async fn search_1337x(
    http: &reqwest::Client,
    flare: &FlareSolverrClient,
    flare_cfg: &FlareSolverrConfig,
    tracker: &TrackerConfig,
    query: &str,
) -> Result<Vec<TorrentSearchResult>> {
    let base = tracker.base_url.trim_end_matches('/');
    let encoded = urlencoding::encode(query.trim());
    let category = tracker
        .categories
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let url = if let Some(cat) = category {
        format!("{base}/category-search/{encoded}/{cat}/1/")
    } else {
        format!("{base}/search/{encoded}/1/")
    };

    let primary = tokio::time::timeout(
        Duration::from_secs(20),
        fetch_with_fallback(http, flare, flare_cfg, tracker, &url),
    )
    .await;

    if let Ok(Ok(html)) = primary {
        let parsed = parse_1337x_search_html(tracker, base, &html);
        if !parsed.is_empty() || !html.contains("Just a moment") {
            return Ok(parsed);
        }
    } else if let Ok(Err(ref err)) = primary {
        tracing::debug!(tracker = %tracker.name, error = %err, "1337x primary scrape failed; falling back to apibay");
    } else {
        tracing::debug!(tracker = %tracker.name, "1337x primary scrape timed out; falling back to apibay");
    }

    search_apibay_fallback(http, tracker, query).await
}

async fn search_apibay_fallback(
    http: &reqwest::Client,
    tracker: &TrackerConfig,
    query: &str,
) -> Result<Vec<TorrentSearchResult>> {
    let encoded = urlencoding::encode(query.trim());
    let url = format!("https://apibay.org/q.php?q={encoded}&cat=200");
    let resp = http
        .get(&url)
        .timeout(Duration::from_secs(12))
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
        )
        .send()
        .await
        .with_context(|| format!("GET {url}"))?;
    if !resp.status().is_success() {
        anyhow::bail!("1337x fallback returned HTTP {}", resp.status().as_u16());
    }
    let rows: Vec<ApiBayRow> = resp
        .json()
        .await
        .context("parsing apibay fallback JSON")?;

    let mut out = Vec::new();
    for row in rows.into_iter().take(40) {
        if row.id == "0"
            || row.info_hash.trim().is_empty()
            || row.info_hash.bytes().all(|b| b == b'0')
        {
            continue;
        }
        let clean_hash = row.info_hash.trim().to_ascii_lowercase();
        let size_bytes = row.size.trim().parse::<u64>().ok();
        let size_formatted = size_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "-".to_string());
        let seeders = row.seeders.trim().parse::<u32>().ok();
        let leechers = row.leechers.trim().parse::<u32>().ok();

        let mut magnet = format!(
            "magnet:?xt=urn:btih:{clean_hash}&dn={}",
            urlencoding::encode(row.name.trim())
        );
        for tr in APIBAY_TRACKERS {
            magnet.push_str("&tr=");
            magnet.push_str(&urlencoding::encode(tr));
        }

        out.push(TorrentSearchResult {
            id: format!("{}-{}", tracker.id, row.id),
            title: row.name.trim().to_string(),
            tracker_id: tracker.id.clone(),
            tracker_name: tracker.name.clone(),
            size_bytes,
            size_formatted,
            seeders,
            leechers,
            published_at: None,
            magnet_or_url: magnet,
            info_hash: Some(clean_hash),
            page_url: None,
        });
    }
    Ok(out)
}

pub async fn resolve_1337x_magnet(
    http: &reqwest::Client,
    flare: &FlareSolverrClient,
    flare_cfg: &FlareSolverrConfig,
    tracker: &TrackerConfig,
    page_url: &str,
) -> Result<String> {
    let html = fetch_with_fallback(http, flare, flare_cfg, tracker, page_url).await?;
    extract_magnet_from_1337x_detail(&html)
        .context("Could not find magnet link on 1337x torrent page")
}

pub fn parse_1337x_search_html(
    tracker: &TrackerConfig,
    base_url: &str,
    html: &str,
) -> Vec<TorrentSearchResult> {
    let doc = Html::parse_document(html);
    let Ok(row_sel) = Selector::parse("table.table-list tbody tr") else {
        return Vec::new();
    };
    let Ok(name_link_sel) = Selector::parse("td.name a:nth-of-type(2)") else {
        return Vec::new();
    };
    let Ok(seeds_sel) = Selector::parse("td.seeds") else {
        return Vec::new();
    };
    let Ok(leeches_sel) = Selector::parse("td.leeches") else {
        return Vec::new();
    };
    let Ok(size_sel) = Selector::parse("td.size") else {
        return Vec::new();
    };
    let Ok(date_sel) = Selector::parse("td.coll-date") else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, row) in doc.select(&row_sel).enumerate().take(40) {
        let Some(link_el) = row.select(&name_link_sel).next() else {
            continue;
        };
        let title = link_el.text().collect::<String>().trim().to_string();
        let Some(href) = link_el.value().attr("href") else {
            continue;
        };
        let page_url = if href.starts_with("http") {
            href.to_string()
        } else {
            format!("{base_url}{href}")
        };

        let seeders = row
            .select(&seeds_sel)
            .next()
            .and_then(|e| e.text().collect::<String>().trim().parse::<u32>().ok());
        let leechers = row
            .select(&leeches_sel)
            .next()
            .and_then(|e| e.text().collect::<String>().trim().parse::<u32>().ok());
        let size_raw = row
            .select(&size_sel)
            .next()
            .map(|e| e.text().collect::<String>())
            .unwrap_or_default();
        // Size cell often contains trailing uploader/seeds text; keep first 2 tokens like "1.4 GB"
        let size_formatted = {
            let parts: Vec<&str> = size_raw.split_whitespace().take(2).collect();
            if parts.is_empty() {
                "-".to_string()
            } else {
                parts.join(" ")
            }
        };
        let published_at = row
            .select(&date_sel)
            .next()
            .map(|e| e.text().collect::<String>().trim().to_string())
            .filter(|s| !s.is_empty());

        out.push(TorrentSearchResult {
            id: format!("{}-{idx}-{}", tracker.id, title.len()),
            title,
            tracker_id: tracker.id.clone(),
            tracker_name: tracker.name.clone(),
            size_bytes: None,
            size_formatted,
            seeders,
            leechers,
            published_at,
            // Store page_url in magnet_or_url as well; server resolves magnet on Play
            magnet_or_url: page_url.clone(),
            info_hash: None,
            page_url: Some(page_url),
        });
    }
    out
}

pub fn extract_magnet_from_1337x_detail(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("a[href^='magnet:?']").ok()?;
    doc.select(&sel)
        .next()
        .and_then(|el| el.value().attr("href").map(|s| s.to_string()))
}
