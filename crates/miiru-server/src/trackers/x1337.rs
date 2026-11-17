use anyhow::{Context, Result};
use miiru_shared::{FlareSolverrConfig, TorrentSearchResult, TrackerConfig};
use scraper::{Html, Selector};

use super::{fetch_with_fallback, flaresolverr::FlareSolverrClient};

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

    let html = fetch_with_fallback(http, flare, flare_cfg, tracker, &url).await?;
    Ok(parse_1337x_search_html(tracker, base, &html))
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
