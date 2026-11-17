use std::time::Duration;

use anyhow::{Context, Result};
use miiru_shared::{FlareSolverrConfig, TorrentSearchResult, TrackerConfig};
use scraper::{Html, Selector};

use super::{fetch_with_fallback, flaresolverr::FlareSolverrClient};

pub async fn search_html_indexer(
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

    let html = tokio::time::timeout(
        Duration::from_secs(20),
        fetch_with_fallback(http, flare, flare_cfg, tracker, &url),
    )
    .await
    .map_err(|_| anyhow::anyhow!("Timed out searching HTML indexer '{}'", tracker.name))??;

    Ok(parse_html_indexer_search(tracker, base, &html))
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
    }
}
