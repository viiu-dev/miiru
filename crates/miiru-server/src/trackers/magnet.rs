use miiru_shared::{TorrentSearchResult, TrackerConfig};

/// Extracts an info_hash from a `magnet:?xt=urn:btih:...` URI if present.
pub fn extract_info_hash(magnet: &str) -> Option<String> {
    let lower = magnet.to_ascii_lowercase();
    let idx = lower.find("xt=urn:btih:")?;
    let rest = &magnet[idx + "xt=urn:btih:".len()..];
    let hash_part = rest.split('&').next()?.trim();
    if hash_part.is_empty() {
        None
    } else {
        Some(hash_part.to_ascii_lowercase())
    }
}

/// Extracts `dn=` display name from a magnet URI if present.
pub fn extract_magnet_name(magnet: &str) -> Option<String> {
    let (_, query) = magnet.split_once('?')?;
    for pair in query.split('&') {
        if let Some(val) = pair.strip_prefix("dn=") {
            if let Ok(decoded) = urlencoding::decode(val.replace('+', " ").as_str()) {
                let trimmed = decoded.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

/// Builds a playable search result when the user enters a magnet URI or 40-char hex info hash.
pub fn search_magnet(tracker: &TrackerConfig, query: &str) -> Vec<TorrentSearchResult> {
    let trimmed = query.trim();
    if trimmed.starts_with("magnet:?") {
        let info_hash = extract_info_hash(trimmed);
        let title = extract_magnet_name(trimmed)
            .or_else(|| info_hash.clone())
            .unwrap_or_else(|| "Magnet Stream".to_string());
        return vec![TorrentSearchResult {
            id: format!("magnet-{}", info_hash.as_deref().unwrap_or("direct")),
            title,
            tracker_id: tracker.id.clone(),
            tracker_name: tracker.name.clone(),
            size_bytes: None,
            size_formatted: "Stream".to_string(),
            seeders: None,
            leechers: None,
            published_at: None,
            magnet_or_url: trimmed.to_string(),
            info_hash,
            page_url: None,
        }];
    }

    // Bare 40-char hex SHA-1 info hash
    if trimmed.len() == 40 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        let hash = trimmed.to_ascii_lowercase();
        let magnet = format!("magnet:?xt=urn:btih:{hash}");
        return vec![TorrentSearchResult {
            id: format!("magnet-{hash}"),
            title: format!("InfoHash {hash}"),
            tracker_id: tracker.id.clone(),
            tracker_name: tracker.name.clone(),
            size_bytes: None,
            size_formatted: "Stream".to_string(),
            seeders: None,
            leechers: None,
            published_at: None,
            magnet_or_url: magnet,
            info_hash: Some(hash),
            page_url: None,
        }];
    }

    Vec::new()
}

/// Builds a `magnet:?` URI from an `info_hash`, display name, and optional `MIIRU_ANNOUNCE_TRACKERS`.
pub fn build_magnet(info_hash: &str, title: &str) -> String {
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
