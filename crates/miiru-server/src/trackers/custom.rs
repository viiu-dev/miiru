use anyhow::Result;
use miiru_shared::{
    format_bytes, FlareSolverrConfig, TorrentSearchResult, TrackerConfig, TrackerKind,
};
use quick_xml::{events::Event, Reader};

use super::{
    fetch_with_fallback, flaresolverr::FlareSolverrClient, magnet::extract_info_hash,
};

pub async fn search_custom(
    http: &reqwest::Client,
    flare: &FlareSolverrClient,
    flare_cfg: &FlareSolverrConfig,
    tracker: &TrackerConfig,
    query: &str,
) -> Result<Vec<TorrentSearchResult>> {
    let encoded = urlencoding::encode(query.trim());
    let url = match tracker.kind {
        TrackerKind::CustomTorznab => {
            let base = tracker.base_url.trim_end_matches('?');
            let sep = if base.contains('?') { '&' } else { '?' };
            let mut u = format!("{base}{sep}t=search&q={encoded}");
            if let Some(key) = tracker.api_key.as_deref().filter(|k| !k.is_empty()) {
                u.push_str(&format!("&apikey={}", urlencoding::encode(key)));
            }
            if let Some(cat) = tracker.categories.as_deref().filter(|c| !c.is_empty()) {
                u.push_str(&format!("&cat={}", urlencoding::encode(cat)));
            }
            u
        }
        _ => {
            if tracker.base_url.contains("{query}") {
                tracker.base_url.replace("{query}", &encoded)
            } else {
                let sep = if tracker.base_url.contains('?') { '&' } else { '?' };
                format!("{}{}q={encoded}", tracker.base_url, sep)
            }
        }
    };

    let xml = fetch_with_fallback(http, flare, flare_cfg, tracker, &url).await?;
    let is_plain_custom_rss = tracker.kind != TrackerKind::CustomTorznab
        && !tracker.base_url.contains("{query}")
        && !tracker.base_url.contains("page=rss");
    if is_plain_custom_rss && looks_like_html(&xml) {
        return super::rss_indexer::search_rss_indexer(http, flare, flare_cfg, tracker, query).await;
    }

    match parse_generic_rss_or_torznab(tracker, &xml, query) {
        Ok(items) => Ok(items),
        Err(err) if is_plain_custom_rss => {
            if let Ok(items) =
                super::rss_indexer::search_rss_indexer(http, flare, flare_cfg, tracker, query).await
            {
                Ok(items)
            } else {
                Err(err)
            }
        }
        Err(err) => Err(err),
    }
}

pub fn looks_like_html(body: &str) -> bool {
    let trimmed = body.trim_start().to_ascii_lowercase();
    trimmed.starts_with("<!doctype html") || trimmed.starts_with("<html")
}

pub fn parse_generic_rss_or_torznab(
    tracker: &TrackerConfig,
    xml: &str,
    query: &str,
) -> Result<Vec<TorrentSearchResult>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut results = Vec::new();
    let mut in_item = false;
    let mut current_tag = String::new();

    let mut title = String::new();
    let mut link = String::new();
    let mut magnet_url = String::new();
    let mut enclosure_url = String::new();
    let mut pub_date = String::new();
    let mut size_bytes: Option<u64> = None;
    let mut seeders: Option<u32> = None;
    let mut leechers: Option<u32> = None;

    let needle = query.trim().to_ascii_lowercase();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if tag == "item" {
                    in_item = true;
                    title.clear();
                    link.clear();
                    magnet_url.clear();
                    enclosure_url.clear();
                    pub_date.clear();
                    size_bytes = None;
                    seeders = None;
                    leechers = None;
                } else if in_item {
                    if tag == "torznab:attr" || tag == "newznab:attr" {
                        handle_torznab_attrs(
                            e,
                            &mut seeders,
                            &mut leechers,
                            &mut magnet_url,
                            &mut size_bytes,
                        );
                    } else if tag == "enclosure" {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"url" {
                                enclosure_url =
                                    String::from_utf8_lossy(&attr.value).to_string();
                            } else if attr.key.as_ref() == b"length" {
                                size_bytes = String::from_utf8_lossy(&attr.value)
                                    .parse::<u64>()
                                    .ok();
                            }
                        }
                    }
                    current_tag = tag;
                }
            }
            Ok(Event::Empty(ref e)) if in_item => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if tag == "torznab:attr" || tag == "newznab:attr" {
                    handle_torznab_attrs(
                        e,
                        &mut seeders,
                        &mut leechers,
                        &mut magnet_url,
                        &mut size_bytes,
                    );
                } else if tag == "enclosure" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"url" {
                            enclosure_url = String::from_utf8_lossy(&attr.value).to_string();
                        } else if attr.key.as_ref() == b"length" {
                            size_bytes = String::from_utf8_lossy(&attr.value)
                                .parse::<u64>()
                                .ok();
                        }
                    }
                }
            }
            Ok(Event::Text(e)) if in_item => {
                let text = e.unescape().map(|c| c.into_owned()).unwrap_or_default();
                match current_tag.as_str() {
                    "title" => title.push_str(&text),
                    "link" => link.push_str(&text),
                    "pubDate" => pub_date.push_str(&text),
                    "size" => size_bytes = text.trim().parse().ok(),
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
                    let matches_query = needle.is_empty()
                        || tracker.kind == TrackerKind::CustomTorznab
                        || tracker.base_url.contains("{query}")
                        || title.to_ascii_lowercase().contains(&needle);

                    let target = if !magnet_url.is_empty() {
                        magnet_url.trim().to_string()
                    } else if !enclosure_url.is_empty() {
                        enclosure_url.trim().to_string()
                    } else {
                        link.trim().to_string()
                    };

                    if matches_query && !title.is_empty() && !target.is_empty() {
                        let info_hash = extract_info_hash(&target);
                        let size_formatted = size_bytes
                            .map(format_bytes)
                            .unwrap_or_else(|| "-".to_string());
                        results.push(TorrentSearchResult {
                            id: format!("{}-{}", tracker.id, results.len()),
                            title: title.trim().to_string(),
                            tracker_id: tracker.id.clone(),
                            tracker_name: tracker.name.clone(),
                            size_bytes,
                            size_formatted,
                            seeders,
                            leechers,
                            published_at: if pub_date.is_empty() {
                                None
                            } else {
                                Some(pub_date.trim().to_string())
                            },
                            magnet_or_url: target,
                            info_hash,
                            page_url: if link.is_empty() { None } else { Some(link.clone()) },
                        });
                    }
                }
                current_tag.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow::anyhow!("Custom feed XML parse error: {e}")),
            _ => {}
        }
        buf.clear();
    }

    Ok(results)
}

fn handle_torznab_attrs(
    e: &quick_xml::events::BytesStart<'_>,
    seeders: &mut Option<u32>,
    leechers: &mut Option<u32>,
    magnet_url: &mut String,
    size_bytes: &mut Option<u64>,
) {
    let mut name = String::new();
    let mut value = String::new();
    for attr in e.attributes().flatten() {
        match attr.key.as_ref() {
            b"name" => name = String::from_utf8_lossy(&attr.value).to_string(),
            b"value" => value = String::from_utf8_lossy(&attr.value).to_string(),
            _ => {}
        }
    }
    match name.as_str() {
        "seeders" => *seeders = value.parse().ok(),
        "peers" | "leechers" => *leechers = value.parse().ok(),
        "magneturl" => *magnet_url = value,
        "size" => *size_bytes = value.parse().ok(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_html_and_parses_custom_torznab_xml() {
        assert!(looks_like_html("<!DOCTYPE html><html><head></head></html>"));
        assert!(!looks_like_html(r#"<?xml version="1.0"?><rss></rss>"#));

        let tracker = TrackerConfig {
            id: "custom-torz".into(),
            name: "Local Torznab".into(),
            kind: TrackerKind::CustomTorznab,
            base_url: "http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab".into(),
            enabled: true,
            use_flaresolverr: false,
            api_key: None,
            categories: None,
            is_builtin: false,
        };
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed">
  <channel>
    <item>
      <title>[Studio] Sample Series - 01.mkv</title>
      <enclosure url="magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&amp;dn=Sample" length="1073741824" type="application/x-bittorrent" />
      <torznab:attr name="seeders" value="18" />
      <torznab:attr name="peers" value="22" />
    </item>
  </channel>
</rss>"#;
        let items = parse_generic_rss_or_torznab(&tracker, xml, "sample").unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "[Studio] Sample Series - 01.mkv");
        assert_eq!(items[0].seeders, Some(18));
        assert_eq!(items[0].leechers, Some(22));
        assert_eq!(items[0].size_formatted, "1.00 GiB");
    }
}
