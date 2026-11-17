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
    parse_generic_rss_or_torznab(tracker, &xml, query)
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
