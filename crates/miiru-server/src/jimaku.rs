use anyhow::{bail, Context, Result};
use miiru_shared::{
    subtitles::{parse_subtitle_content, SubtitleTrack},
    JimakuEntry, JimakuFile, JimakuTestResponse, SubtitleProviderConfig,
};

#[derive(Clone)]
pub struct JimakuClient {
    http: reqwest::Client,
}

impl JimakuClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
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

    pub async fn download_subtitle(
        &self,
        cfg: &SubtitleProviderConfig,
        file_url: &str,
        filename: &str,
    ) -> Result<SubtitleTrack> {
        let mut req = self.http.get(file_url);
        if file_url.starts_with("https://jimaku.cc")
            && !cfg.jimaku_api_key.trim().is_empty()
        {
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

        let content = resp.text().await.context("reading subtitle text")?;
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
        let url = format!("{base}/entries/search?query=frieren");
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
