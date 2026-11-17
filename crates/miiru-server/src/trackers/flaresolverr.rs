use anyhow::{bail, Context, Result};
use miiru_shared::{FlareSolverrConfig, FlareSolverrTestResponse};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
struct FlareSolverrGetRequest<'a> {
    cmd: &'a str,
    url: &'a str,
    #[serde(rename = "maxTimeout")]
    max_timeout: u64,
}

#[derive(Serialize)]
struct FlareSolverrCmdOnly<'a> {
    cmd: &'a str,
}

#[derive(Deserialize)]
struct FlareSolverrResponse {
    status: String,
    message: Option<String>,
    version: Option<String>,
    solution: Option<FlareSolverrSolution>,
}

#[derive(Deserialize)]
pub struct FlareSolverrSolution {
    pub response: String,
}

/// Client for routing tracker HTTP requests through a FlareSolverr instance
/// when Cloudflare Turnstile / IUAM challenges block direct scraping.
#[derive(Clone)]
pub struct FlareSolverrClient {
    http: reqwest::Client,
}

impl FlareSolverrClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn fetch_get(&self, cfg: &FlareSolverrConfig, target_url: &str) -> Result<String> {
        let payload = FlareSolverrGetRequest {
            cmd: "request.get",
            url: target_url,
            max_timeout: cfg.max_timeout_ms,
        };
        let resp = self
            .http
            .post(&cfg.url)
            .json(&payload)
            .send()
            .await
            .with_context(|| format!("connecting to FlareSolverr at {}", cfg.url))?;

        let status = resp.status();
        let body: FlareSolverrResponse = resp
            .json()
            .await
            .with_context(|| format!("invalid FlareSolverr JSON (HTTP {status})"))?;

        if body.status != "ok" {
            bail!(
                "FlareSolverr error: {}",
                body.message.unwrap_or_else(|| body.status.clone())
            );
        }

        let solution = body.solution.context("FlareSolverr returned no solution")?;
        Ok(solution.response)
    }

    pub async fn test_connection(&self, cfg: &FlareSolverrConfig) -> FlareSolverrTestResponse {
        let resp = match self
            .http
            .post(&cfg.url)
            .json(&FlareSolverrCmdOnly {
                cmd: "sessions.list",
            })
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                return FlareSolverrTestResponse {
                    ok: false,
                    message: format!("Could not reach FlareSolverr at {}: {e}", cfg.url),
                    version: None,
                };
            }
        };

        let status = resp.status();
        match resp.json::<FlareSolverrResponse>().await {
            Ok(parsed) if parsed.status == "ok" => FlareSolverrTestResponse {
                ok: true,
                message: format!(
                    "Connected to FlareSolverr{}",
                    parsed
                        .version
                        .as_deref()
                        .map(|v| format!(" v{v}"))
                        .unwrap_or_default()
                ),
                version: parsed.version,
            },
            Ok(parsed) => FlareSolverrTestResponse {
                ok: false,
                message: parsed
                    .message
                    .unwrap_or_else(|| format!("Unexpected status: {}", parsed.status)),
                version: parsed.version,
            },
            Err(e) => FlareSolverrTestResponse {
                ok: false,
                message: format!("HTTP {status} from FlareSolverr (parse error: {e})"),
                version: None,
            },
        }
    }
}
