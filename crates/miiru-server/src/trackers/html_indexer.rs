use std::time::Duration;

use anyhow::{Context, Result};
use miiru_shared::{format_bytes, FlareSolverrConfig, TorrentSearchResult, TrackerConfig};
use scraper::{Html, Selector};
use serde::Deserialize;

use super::{
    fetch_with_fallback, flaresolverr::FlareSolverrClient, is_cloudflare_blocked,
    magnet::build_magnet,
};

#[derive(Deserialize)]
struct JsonIndexerRow {
    #[serde(default, deserialize_with = "de_string_or_u64")]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    info_hash: String,
    #[serde(default, deserialize_with = "de_string_or_u64")]
    leechers: String,
    #[serde(default, deserialize_with = "de_string_or_u64")]
    seeders: String,
    #[serde(default, deserialize_with = "de_string_or_u64")]
    size: String,
}

fn de_string_or_u64<'de, D>(deserializer: D) -> std::result::Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    Ok(match val {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}

fn looks_like_cloudflare_html(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    lower.contains("just a moment")
        || lower.contains("cf-browser-verification")
        || lower.contains("challenge-platform")
}

async fn fetch_endpoint(
    http: &reqwest::Client,
    flare: &FlareSolverrClient,
    flare_cfg: &FlareSolverrConfig,
    tracker: &TrackerConfig,
    url: &str,
    is_query_template: bool,
    per_endpoint_timeout: Option<Duration>,
) -> Result<String> {
    if is_query_template {
        let req_fut = async {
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
                    return flare.fetch_get(flare_cfg, url).await;
                }
                anyhow::bail!(
                    "Endpoint '{}' returned Cloudflare verification (HTTP {})",
                    tracker.name,
                    status.as_u16()
                );
            }
            if !status.is_success() {
                anyhow::bail!("Endpoint '{}' returned HTTP {}", tracker.name, status.as_u16());
            }
            Ok(body)
        };
        if let Some(limit) = per_endpoint_timeout {
            tokio::time::timeout(limit, req_fut)
                .await
                .map_err(|_| anyhow::anyhow!("Timed out querying endpoint for '{}'", tracker.name))?
        } else {
            req_fut.await
        }
    } else if let Some(limit) = per_endpoint_timeout {
        tokio::time::timeout(limit, fetch_with_fallback(http, flare, flare_cfg, tracker, url))
            .await
            .map_err(|_| anyhow::anyhow!("Timed out searching HTML indexer '{}'", tracker.name))?
    } else {
        fetch_with_fallback(http, flare, flare_cfg, tracker, url).await
    }
}

pub async fn search_html_indexer(
    http: &reqwest::Client,
    flare: &FlareSolverrClient,
    flare_cfg: &FlareSolverrConfig,
    tracker: &TrackerConfig,
    query: &str,
) -> Result<Vec<TorrentSearchResult>> {
    let encoded = urlencoding::encode(query.trim());
    let category = tracker
        .categories
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let endpoints: Vec<&str> = tracker
        .base_url
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if endpoints.is_empty() {
        anyhow::bail!("HTML indexer '{}' has no Base URL configured", tracker.name);
    }

    let per_endpoint_timeout = (endpoints.len() > 1).then(|| Duration::from_secs(25));
    let mut last_err: Option<anyhow::Error> = None;

    for (idx, raw_entry) in endpoints.iter().enumerate() {
        let is_query_template = raw_entry.contains("{query}");
        let url = if is_query_template {
            raw_entry.replace("{query}", &encoded)
        } else {
            let base = raw_entry.trim_end_matches('/');
            if let Some(cat) = category {
                format!("{base}/category-search/{encoded}/{cat}/1/")
            } else {
                format!("{base}/search/{encoded}/1/")
            }
        };

        let body = match fetch_endpoint(
            http,
            flare,
            flare_cfg,
            tracker,
            &url,
            is_query_template,
            per_endpoint_timeout,
        )
        .await
        {
            Ok(b) => b,
            Err(e) => {
                tracing::debug!(tracker = %tracker.name, url, error = %e, "Indexer endpoint failed");
                last_err = Some(e);
                continue;
            }
        };

        if let Some(json_items) = try_parse_json_indexer_results(tracker, &body) {
            return Ok(json_items);
        }

        let base = raw_entry.trim_end_matches('/');
        let parsed = parse_html_indexer_search(tracker, base, &body);
        let has_more = idx + 1 < endpoints.len();
        if !parsed.is_empty() || (!has_more && !looks_like_cloudflare_html(&body)) {
            return Ok(parsed);
        }
        if looks_like_cloudflare_html(&body) {
            last_err = Some(anyhow::anyhow!(
                "HTML indexer '{}' returned a Cloudflare challenge",
                tracker.name
            ));
        }
    }

    if let Some(err) = last_err {
        Err(err)
    } else {
        Ok(Vec::new())
    }
}

pub fn try_parse_json_indexer_results(
    tracker: &TrackerConfig,
    raw: &str,
) -> Option<Vec<TorrentSearchResult>> {
    let trimmed = raw.trim();
    let json_slice = if trimmed.starts_with('[') {
        trimmed
    } else if let Some(start) = trimmed.find("<pre") {
        let after_gt = trimmed[start..].find('>')? + start + 1;
        let end = trimmed[after_gt..].find("</pre>")? + after_gt;
        trimmed[after_gt..end].trim()
    } else {
        return None;
    };

    let rows: Vec<JsonIndexerRow> = serde_json::from_str(json_slice).ok()?;
    let mut out = Vec::new();
    for row in rows.into_iter().take(40) {
        let hash = row.info_hash.trim();
        if row.id == "0" || hash.is_empty() || hash.bytes().all(|b| b == b'0') {
            continue;
        }
        let clean_hash = hash.to_ascii_lowercase();
        let size_bytes = row.size.trim().parse::<u64>().ok();
        let size_formatted = size_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "-".to_string());
        let seeders = row.seeders.trim().parse::<u32>().ok();
        let leechers = row.leechers.trim().parse::<u32>().ok();
        let magnet = build_magnet(&clean_hash, &row.name);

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
    Some(out)
}

pub async fn resolve_html_indexer_magnet(
    http: &reqwest::Client,
    flare: &FlareSolverrClient,
    flare_cfg: &FlareSolverrConfig,
    tracker: &TrackerConfig,
    page_url: &str,
) -> Result<String> {
    let html = fetch_with_fallback(http, flare, flare_cfg, tracker, page_url).await?;
    extract_magnet_from_detail_html(&html)
        .context("Could not find magnet link on indexer detail page")
}

pub fn parse_html_indexer_search(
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

pub fn extract_magnet_from_detail_html(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("a[href^='magnet:?']").ok()?;
    doc.select(&sel)
        .next()
        .and_then(|el| el.value().attr("href").map(|s| s.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use miiru_shared::TrackerKind;

    #[test]
    fn parses_html_indexer_table_and_detail_magnet() {
        let tracker = TrackerConfig {
            id: "html-idx".into(),
            name: "Example HTML Indexer".into(),
            kind: TrackerKind::HtmlIndexer,
            base_url: "https://indexer.example.com".into(),
            enabled: true,
            use_flaresolverr: false,
            api_key: None,
            categories: Some("Video".into()),
            is_builtin: false,
        };
        let search_html = r#"
        <html><body>
          <table class="table-list"><tbody>
            <tr>
              <td class="name">
                <a href="/cat/1"></a>
                <a href="/torrent/42/sample-series-01/">[Studio] Sample Series - 01.mkv</a>
              </td>
              <td class="seeds">85</td>
              <td class="leeches">7</td>
              <td class="coll-date">Nov. 17th</td>
              <td class="size">1.2 GB <span class="seeds">85</span></td>
            </tr>
          </tbody></table>
        </body></html>"#;

        let items = parse_html_indexer_search(&tracker, "https://indexer.example.com", search_html);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "[Studio] Sample Series - 01.mkv");
        assert_eq!(items[0].seeders, Some(85));
        assert_eq!(items[0].leechers, Some(7));
        assert_eq!(items[0].size_formatted, "1.2 GB");
        assert_eq!(
            items[0].page_url.as_deref(),
            Some("https://indexer.example.com/torrent/42/sample-series-01/")
        );

        let detail_html = r#"
        <html><body>
          <a href="magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Sample">Download</a>
        </body></html>"#;
        let magnet = extract_magnet_from_detail_html(detail_html).unwrap();
        assert!(magnet.starts_with("magnet:?xt=urn:btih:0123456789abcdef"));

        let json_payload = r#"[
          {"id":"9","name":"Sample JSON Release","info_hash":"ABCDEF0123456789ABCDEF0123456789ABCDEF01","seeders":"42","leechers":"3","size":"1073741824"},
          {"id":"0","name":"No results","info_hash":"0000000000000000000000000000000000000000","seeders":"0","leechers":"0","size":"0"}
        ]"#;
        let json_items = try_parse_json_indexer_results(&tracker, json_payload).unwrap();
        assert_eq!(json_items.len(), 1);
        assert_eq!(json_items[0].title, "Sample JSON Release");
        assert_eq!(json_items[0].seeders, Some(42));
        assert_eq!(json_items[0].size_formatted, "1.00 GiB");
        assert!(json_items[0]
            .magnet_or_url
            .starts_with("magnet:?xt=urn:btih:abcdef0123456789abcdef"));
    }
}
