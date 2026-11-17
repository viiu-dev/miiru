use anyhow::Result;
use miiru_shared::{FlareSolverrConfig, TorrentSearchResult, TrackerConfig};
use quick_xml::{events::Event, Reader};

use super::{fetch_with_fallback, flaresolverr::FlareSolverrClient};

pub async fn search_rss_indexer(
    http: &reqwest::Client,
    flare: &FlareSolverrClient,
    flare_cfg: &FlareSolverrConfig,
    tracker: &TrackerConfig,
    query: &str,
) -> Result<Vec<TorrentSearchResult>> {
    let base = tracker.base_url.trim_end_matches('/');
    let category = tracker
        .categories
        .as_deref()
        .filter(|c| !c.trim().is_empty())
        .unwrap_or("1_0");
    let url = format!(
        "{base}/?page=rss&q={}&c={}&f=0",
        urlencoding::encode(query.trim()),
        urlencoding::encode(category)
    );

    let xml = fetch_with_fallback(http, flare, flare_cfg, tracker, &url).await?;
    parse_indexer_rss(tracker, &xml)
}

pub fn parse_indexer_rss(tracker: &TrackerConfig, xml: &str) -> Result<Vec<TorrentSearchResult>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut results = Vec::new();
    let mut in_item = false;
    let mut current_tag = String::new();

    let mut title = String::new();
    let mut link = String::new();
    let mut guid = String::new();
    let mut pub_date = String::new();
    let mut info_hash = String::new();
    let mut seeders: Option<u32> = None;
    let mut leechers: Option<u32> = None;
    let mut size_formatted = String::new();

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if tag == "item" {
                    in_item = true;
                    title.clear();
                    link.clear();
                    guid.clear();
                    pub_date.clear();
                    info_hash.clear();
                    seeders = None;
                    leechers = None;
                    size_formatted.clear();
                } else if in_item {
                    current_tag = tag;
                }
            }
            Ok(Event::Text(e)) if in_item => {
                let text = e.unescape().map(|c| c.into_owned()).unwrap_or_default();
                match current_tag.as_str() {
                    "title" => title.push_str(&text),
                    "link" => link.push_str(&text),
                    "guid" => guid.push_str(&text),
                    "pubDate" => pub_date.push_str(&text),
                    t if t == "infoHash" || t.ends_with(":infoHash") => info_hash.push_str(&text),
                    t if t == "seeders" || t.ends_with(":seeders") => {
                        seeders = text.trim().parse().ok()
                    }
                    t if t == "leechers" || t.ends_with(":leechers") => {
                        leechers = text.trim().parse().ok()
                    }
                    t if t == "size" || t.ends_with(":size") => size_formatted.push_str(&text),
                    _ => {}
                }
            }
            Ok(Event::CData(e)) if in_item => {
                let text = String::from_utf8_lossy(e.as_ref()).to_string();
                match current_tag.as_str() {
                    "title" => title.push_str(&text),
                    "link" => link.push_str(&text),
                    _ => {}
                }
            }
            Ok(Event::End(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if tag == "item" && in_item {
                    in_item = false;
                    if !title.is_empty() {
                        let clean_hash = info_hash.trim().to_ascii_lowercase();
                        let magnet_or_url = if !clean_hash.is_empty() {
                            build_magnet(&clean_hash, &title)
                        } else {
                            link.trim().to_string()
                        };
                        let id_suffix = if !clean_hash.is_empty() {
                            clean_hash.clone()
                        } else {
                            format!("{}", results.len())
                        };
                        results.push(TorrentSearchResult {
                            id: format!("{}-{}", tracker.id, id_suffix),
                            title: title.trim().to_string(),
                            tracker_id: tracker.id.clone(),
                            tracker_name: tracker.name.clone(),
                            size_bytes: None,
                            size_formatted: if size_formatted.is_empty() {
                                "-".to_string()
                            } else {
                                size_formatted.trim().to_string()
                            },
                            seeders,
                            leechers,
                            published_at: if pub_date.is_empty() {
                                None
                            } else {
                                Some(shorten_pubdate(&pub_date))
                            },
                            magnet_or_url,
                            info_hash: if clean_hash.is_empty() {
                                None
                            } else {
                                Some(clean_hash)
                            },
                            page_url: if guid.is_empty() {
                                None
                            } else {
                                Some(guid.trim().to_string())
                            },
                        });
                    }
                }
                current_tag.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow::anyhow!("XML parse error on indexer RSS: {e}")),
            _ => {}
        }
        buf.clear();
    }

    Ok(results)
}

fn build_magnet(info_hash: &str, title: &str) -> String {
    let mut uri = format!(
        "magnet:?xt=urn:btih:{info_hash}&dn={}",
        urlencoding::encode(title.trim())
    );
    if let Ok(extra) = std::env::var("MIIRU_ANNOUNCE_TRACKERS") {
        for tr in extra.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            uri.push_str("&tr=");
            uri.push_str(&urlencoding::encode(tr));
        }
    }
    uri
}

fn shorten_pubdate(raw: &str) -> String {
    // e.g. "Mon, 16 Nov 2026 12:34:56 -0000" -> "16 Nov 2026"
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() >= 4 {
        format!("{} {} {}", parts[1], parts[2], parts[3])
    } else {
        raw.trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miiru_shared::TrackerKind;

    #[test]
    fn parses_indexer_rss_items() {
        let tracker = TrackerConfig {
            id: "rss-indexer".into(),
            name: "Example RSS".into(),
            kind: TrackerKind::RssIndexer,
            base_url: "https://tracker.example.com".into(),
            enabled: true,
            use_flaresolverr: false,
            api_key: None,
            categories: Some("1_0".into()),
            is_builtin: false,
        };
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss xmlns:idx="https://tracker.example.com/xmlns" version="2.0">
  <channel>
    <item>
      <title>[Studio] Sample Series - 01 (1080p).mkv</title>
      <link>https://tracker.example.com/download/12345.torrent</link>
      <guid>https://tracker.example.com/view/12345</guid>
      <pubDate>Fri, 29 Sep 2023 14:15:00 -0000</pubDate>
      <idx:seeders>420</idx:seeders>
      <idx:leechers>12</idx:leechers>
      <idx:infoHash>abcdef0123456789abcdef0123456789abcdef01</idx:infoHash>
      <idx:size>1.4 GiB</idx:size>
    </item>
  </channel>
</rss>"#;

        let items = parse_indexer_rss(&tracker, xml).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "[Studio] Sample Series - 01 (1080p).mkv");
        assert_eq!(items[0].seeders, Some(420));
        assert_eq!(items[0].leechers, Some(12));
        assert_eq!(items[0].size_formatted, "1.4 GiB");
        assert!(items[0]
            .magnet_or_url
            .starts_with("magnet:?xt=urn:btih:abcdef0123456789"));
    }
}
