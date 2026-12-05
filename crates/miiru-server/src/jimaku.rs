use std::{
    io::{Cursor, Read},
    sync::Arc,
};

use anyhow::{Context, Result, bail};
use bytes::Bytes;
use miiru_shared::{
    is_archive_filename, is_subtitle_filename, natural_cmp, parse_episode_number,
    parse_season_number, rank_subtitle_archive_entries,
    subtitles::{parse_subtitle_content, SubtitleTrack},
    JimakuEntry, JimakuFile, JimakuTestResponse, SubtitleArchiveEntry, SubtitleProviderConfig,
};
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct JimakuClient {
    http: reqwest::Client,
    zip_cache: Arc<Mutex<Vec<(String, Bytes)>>>,
}

impl JimakuClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            zip_cache: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub async fn search_entries(
        &self,
        cfg: &SubtitleProviderConfig,
        query: &str,
    ) -> Result<Vec<JimakuEntry>> {
        if !cfg.jimaku_enabled {
            bail!("Jimaku.cc provider is disabled in Settings -> Subtitles.");
        }
        if cfg.jimaku_api_key.trim().is_empty() {
            bail!("Jimaku.cc API key is missing. Add it in Settings -> Subtitles.");
        }
        let base = cfg.jimaku_base_url.trim_end_matches('/');
        let url = format!("{base}/entries/search?query={}", urlencoding::encode(query.trim()));
        let resp = self
            .http
            .get(&url)
            .header(reqwest::header::AUTHORIZATION, cfg.jimaku_api_key.trim())
            .send()
            .await
            .with_context(|| format!("requesting Jimaku search: {url}"))?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            bail!("Jimaku API HTTP {}: {text}", status.as_u16());
        }

        let entries: Vec<JimakuEntry> = resp.json().await.context("decoding Jimaku entries")?;
        Ok(entries)
    }

    pub async fn list_files(
        &self,
        cfg: &SubtitleProviderConfig,
        entry_id: u64,
        episode: Option<u32>,
    ) -> Result<Vec<JimakuFile>> {
        if !cfg.jimaku_enabled {
            bail!("Jimaku.cc provider is disabled in Settings -> Subtitles.");
        }
        if cfg.jimaku_api_key.trim().is_empty() {
            bail!("Jimaku.cc API key is missing. Add it in Settings -> Subtitles.");
        }
        let base = cfg.jimaku_base_url.trim_end_matches('/');
        let mut url = format!("{base}/entries/{entry_id}/files");
        if let Some(ep) = episode {
            url.push_str(&format!("?episode={ep}"));
        }
        let resp = self
            .http
            .get(&url)
            .header(reqwest::header::AUTHORIZATION, cfg.jimaku_api_key.trim())
            .send()
            .await
            .with_context(|| format!("requesting Jimaku files: {url}"))?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            bail!("Jimaku API HTTP {}: {text}", status.as_u16());
        }

        let files: Vec<JimakuFile> = resp.json().await.context("decoding Jimaku files")?;
        Ok(files)
    }

    async fn fetch_file_bytes(
        &self,
        cfg: &SubtitleProviderConfig,
        file_url: &str,
        use_cache: bool,
    ) -> Result<Bytes> {
        if use_cache {
            let guard = self.zip_cache.lock().await;
            if let Some((_, bytes)) = guard.iter().find(|(u, _)| u == file_url) {
                return Ok(bytes.clone());
            }
        }

        let url = reqwest::Url::parse(file_url).context("invalid subtitle URL")?;
        let send_key = url.scheme() == "https"
            && url.host_str() == Some("jimaku.cc")
            && url.port_or_known_default() == Some(443);
        let mut req = self.http.get(url);
        if send_key && !cfg.jimaku_api_key.trim().is_empty() {
            req = req.header(reqwest::header::AUTHORIZATION, cfg.jimaku_api_key.trim());
        }

        let resp = req
            .send()
            .await
            .with_context(|| format!("downloading subtitle {file_url}"))?;

        let status = resp.status();
        if !status.is_success() {
            bail!("Failed downloading subtitle (HTTP {})", status.as_u16());
        }

        let bytes = resp.bytes().await.context("reading subtitle bytes")?;
        if use_cache && bytes.len() <= 25 * 1024 * 1024 {
            let mut guard = self.zip_cache.lock().await;
            guard.retain(|(u, _)| u != file_url);
            guard.push((file_url.to_string(), bytes.clone()));
            if guard.len() > 4 {
                guard.remove(0);
            }
        }
        Ok(bytes)
    }

    pub async fn list_archive_entries(
        &self,
        cfg: &SubtitleProviderConfig,
        file_url: &str,
        filename: &str,
    ) -> Result<Vec<SubtitleArchiveEntry>> {
        let bytes = self.fetch_file_bytes(cfg, file_url, true).await?;
        let entries = list_zip_subtitle_entries(&bytes)
            .with_context(|| format!("opening subtitle archive {filename}"))?;
        if entries.is_empty() {
            bail!("Archive {filename} did not contain any .srt/.ass/.ssa/.vtt subtitle files.");
        }
        Ok(entries)
    }

    pub async fn download_subtitle(
        &self,
        cfg: &SubtitleProviderConfig,
        file_url: &str,
        filename: &str,
        archive_path: Option<&str>,
        episode: Option<u32>,
        season: Option<u32>,
        context: Option<&str>,
    ) -> Result<SubtitleTrack> {
        let is_zip_name = is_archive_filename(filename);
        let bytes = self.fetch_file_bytes(cfg, file_url, is_zip_name).await?;
        let looks_like_zip = is_zip_name || bytes.starts_with(b"PK\x03\x04");

        if looks_like_zip {
            let entries = list_zip_subtitle_entries(&bytes)
                .with_context(|| format!("reading subtitle archive {filename}"))?;
            if entries.is_empty() {
                bail!("Archive {filename} did not contain any .srt/.ass/.ssa/.vtt files.");
            }
            let chosen_path = if let Some(explicit) = archive_path.filter(|s| !s.trim().is_empty()) {
                explicit.to_string()
            } else {
                rank_subtitle_archive_entries(
                    &entries,
                    season,
                    episode,
                    context.unwrap_or(filename),
                )
                .into_iter()
                .next()
                .map(|e| e.path.clone())
                .context("No matching subtitle found inside archive")?
            };
            let entry_bytes = extract_zip_entry_bytes(&bytes, &chosen_path)
                .with_context(|| format!("extracting {chosen_path} from {filename}"))?;
            let content = decode_subtitle_bytes(&entry_bytes);
            let entry_name = chosen_path
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&chosen_path);
            return Ok(parse_subtitle_content(
                format!("jimaku-{filename}::{chosen_path}"),
                format!("Jimaku: {entry_name}"),
                Some("ja".to_string()),
                entry_name,
                &content,
                cfg.strip_ass_tags,
            ));
        }

        let content = decode_subtitle_bytes(&bytes);
        Ok(parse_subtitle_content(
            format!("jimaku-{filename}"),
            format!("Jimaku: {filename}"),
            Some("ja".to_string()),
            filename,
            &content,
            cfg.strip_ass_tags,
        ))
    }

    pub async fn test_connection(&self, base_url: &str, api_key: &str) -> JimakuTestResponse {
        if api_key.trim().is_empty() {
            return JimakuTestResponse {
                ok: false,
                message: "Enter a Jimaku.cc API key before testing.".to_string(),
            };
        }
        let base = base_url.trim_end_matches('/');
        let url = format!("{base}/entries/search?query=test");
        match self
            .http
            .get(&url)
            .header(reqwest::header::AUTHORIZATION, api_key.trim())
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => JimakuTestResponse {
                ok: true,
                message: "Jimaku.cc API key verified successfully.".to_string(),
            },
            Ok(resp) => JimakuTestResponse {
                ok: false,
                message: format!("Jimaku returned HTTP {}", resp.status().as_u16()),
            },
            Err(e) => JimakuTestResponse {
                ok: false,
                message: format!("Network error reaching Jimaku.cc: {e}"),
            },
        }
    }
}

pub fn decode_subtitle_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (cow, _, _) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        return cow.into_owned();
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (cow, _, _) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        return cow.into_owned();
    }
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        return utf8.to_string();
    }
    let (sjis, _, had_errors) = encoding_rs::SHIFT_JIS.decode(bytes);
    if !had_errors {
        return sjis.into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

pub fn list_zip_subtitle_entries(bytes: &[u8]) -> Result<Vec<SubtitleArchiveEntry>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut out = Vec::new();
    for i in 0..archive.len() {
        let file = archive.by_index(i)?;
        if file.is_dir() {
            continue;
        }
        let Ok(name_cow) = file.name() else {
            continue;
        };
        let path = name_cow.into_owned();
        let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
        if path.starts_with("__MACOSX/") || name.starts_with("._") {
            continue;
        }
        if !is_subtitle_filename(&name) {
            continue;
        }
        let season = parse_season_number(&path);
        let episode = parse_episode_number(&name).or_else(|| parse_episode_number(&path));
        out.push(SubtitleArchiveEntry {
            path,
            name,
            size: file.size(),
            season,
            episode,
        });
    }
    out.sort_by(|a, b| {
        a.season
            .unwrap_or(1)
            .cmp(&b.season.unwrap_or(1))
            .then_with(|| a.episode.unwrap_or(u32::MAX).cmp(&b.episode.unwrap_or(u32::MAX)))
            .then_with(|| natural_cmp(&a.path, &b.path))
    });
    Ok(out)
}

pub fn extract_zip_entry_bytes(zip_bytes: &[u8], entry_path: &str) -> Result<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))?;
    let mut file = archive.by_name(entry_path)?;
    let mut out = Vec::with_capacity(file.size().min(16 * 1024 * 1024) as usize);
    file.read_to_end(&mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[tokio::test]
    async fn cached_archive_reuses_the_download_buffer() {
        let client = JimakuClient::new(reqwest::Client::new());
        let bytes = Bytes::from(vec![1; 1024]);
        let url = "https://jimaku.cc/subtitles.zip";
        client
            .zip_cache
            .lock()
            .await
            .push((url.into(), bytes.clone()));
        let cached = client
            .fetch_file_bytes(&Default::default(), url, true)
            .await
            .unwrap();
        assert_eq!(cached.as_ptr(), bytes.as_ptr());
    }

    #[test]
    fn lists_and_extracts_matching_season_episode_from_zip_pack() {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();

            writer.start_file("__MACOSX/._S01E01.srt", opts).unwrap();
            writer.write_all(b"junk").unwrap();

            writer
                .start_file("Season 1/Sample S01E01.srt", opts)
                .unwrap();
            writer
                .write_all(b"1\n00:00:01,000 --> 00:00:03,000\nSeason 1 line\n")
                .unwrap();

            writer
                .start_file("Season 2/Sample S02E01.srt", opts)
                .unwrap();
            writer
                .write_all(b"1\n00:00:01,000 --> 00:00:03,000\nSeason 2 line\n")
                .unwrap();

            writer.finish().unwrap();
        }
        let zip_bytes = buf.into_inner();

        let entries = list_zip_subtitle_entries(&zip_bytes).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].season, Some(1));
        assert_eq!(entries[0].episode, Some(1));
        assert_eq!(entries[1].season, Some(2));
        assert_eq!(entries[1].episode, Some(1));

        let picked = rank_subtitle_archive_entries(&entries, Some(2), Some(1), "Season 2 S02E01")
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(picked.path, "Season 2/Sample S02E01.srt");

        let extracted = extract_zip_entry_bytes(&zip_bytes, &picked.path).unwrap();
        let text = decode_subtitle_bytes(&extracted);
        let track = parse_subtitle_content(
            "test",
            "test",
            Some("ja".into()),
            &picked.name,
            &text,
            true,
        );
        assert_eq!(track.cues.len(), 1);
        assert_eq!(track.cues[0].text, "Season 2 line");
    }
}
