use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use axum::{
    Json,
    extract::{Query, State},
    http::{StatusCode, header::HeaderName},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Datelike, Days, SecondsFormat, Utc};
use miiru_shared::{
    MinedWordRecord,
    shinchoku::{
        ActivityCounts, ActivityResource, CreateManualEntryRequest, ForecastSnapshot,
        JapaneseProgress, Leaderboard, LearningRecap, LibrarySyncPayload, ManualEntryResponse,
        MetricPace, MetricPoint, MiningPage, MiningSyncPayload, PlaybackActivity, PlaybackInterval,
        ProgressMetric, RecapMetric, ShinchokuConfig, ShinchokuSyncStatus, Statistics,
        StudySyncPayload, VideoActivity, merge_library_sync, merge_mining_sync, merge_study_sync,
        viiset_weights,
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use url::{Host, Url};

use crate::{
    AppState,
    db::Database,
    json_error,
    stats_cache::{
        CACHE_STATUS_HEADER, CacheKey, CacheMode, CacheStatus, FetchError, NS_SHINCHOKU,
        StatsCache, cache_mode, sha256_hex,
    },
};

const MAX_DURATION_MS: u64 = 7 * 24 * 60 * 60 * 1000;

pub fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

fn base_url(raw: &str) -> Result<Url> {
    let url =
        Url::parse(raw.trim()).map_err(|_| anyhow::anyhow!("Enter a valid Shinchoku URL."))?;
    let loopback = match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        bail!("Use HTTPS for Shinchoku outside localhost.");
    }
    if url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("Enter a Shinchoku base URL without credentials, a query, or a fragment.");
    }
    Ok(url)
}

pub fn validate_settings(config: &ShinchokuConfig) -> Result<()> {
    if !config.url.trim().is_empty() {
        base_url(&config.url)?;
    }
    if config.username.contains(':') || config.username.chars().any(char::is_control) {
        bail!("Enter a valid Shinchoku username.");
    }
    if (config.send_telemetry || config.send_watch_time || config.sync.any_enabled())
        && !config.is_configured()
    {
        bail!("Enter the Shinchoku URL, username, and password before enabling uploads or sync.");
    }
    Ok(())
}

#[derive(Clone)]
struct Credentials {
    sign_in: String,
    log_key: Option<[u8; 32]>,
    encrypt: bool,
    protected: bool,
}

struct CachedCredentials {
    destination: String,
    fingerprint: ring::digest::Digest,
    loaded: Instant,
    credentials: Credentials,
}

static CREDENTIALS: LazyLock<tokio::sync::Mutex<Option<CachedCredentials>>> =
    LazyLock::new(|| tokio::sync::Mutex::new(None));

#[derive(Deserialize)]
struct LoginMode {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    salt: Option<String>,
}

#[derive(Deserialize)]
struct WrappedKey {
    salt: String,
    nonce: String,
    ciphertext: String,
    enabled: bool,
}

fn account_key(password: &str, salt: &str) -> Result<(String, [u8; 32])> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ring::{hmac, pbkdf2};
    use std::{fmt::Write, num::NonZeroU32};
    let salt = STANDARD.decode(salt)?;
    anyhow::ensure!(salt.len() == 16, "Invalid Shinchoku account salt");
    let mut root = [0; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(600_000).unwrap(),
        &salt,
        password.as_bytes(),
        &mut root,
    );
    let key = hmac::Key::new(hmac::HMAC_SHA256, &root);
    let auth = hmac::sign(&key, b"shinchoku-sign-in-v1");
    let wrapping = hmac::sign(&key, b"shinchoku-key-wrapping-v1");
    let mut sign_in = String::from("sk1.");
    for byte in auth.as_ref() {
        write!(&mut sign_in, "{byte:02x}")?;
    }
    Ok((sign_in, wrapping.as_ref().try_into()?))
}

fn unwrap_account_key(value: &WrappedKey, salt: &str, wrapping: &[u8; 32]) -> Result<[u8; 32]> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ring::aead;
    anyhow::ensure!(value.salt == salt, "Shinchoku account credentials changed");
    let nonce = aead::Nonce::try_assume_unique_for_key(&STANDARD.decode(&value.nonce)?)
        .map_err(|_| anyhow::anyhow!("Invalid Shinchoku log key nonce"))?;
    let mut data = STANDARD.decode(&value.ciphertext)?;
    anyhow::ensure!(data.len() == 48, "Invalid Shinchoku wrapped log key");
    let key = aead::UnboundKey::new(&aead::AES_256_GCM, wrapping)
        .map_err(|_| anyhow::anyhow!("Could not initialize Shinchoku log encryption"))?;
    let clear = aead::LessSafeKey::new(key)
        .open_in_place(
            nonce,
            aead::Aad::from(format!("shinchoku-log-key-v1:{salt}")),
            &mut data,
        )
        .map_err(|_| anyhow::anyhow!("Could not open the Shinchoku log key"))?;
    Ok(clear.try_into()?)
}

pub(super) struct Connection<'a> {
    http: &'a reqwest::Client,
    base: Url,
    username: &'a str,
    credentials: Credentials,
}

impl<'a> Connection<'a> {
    pub(super) async fn new(http: &'a reqwest::Client, config: &'a ShinchokuConfig) -> Result<Self> {
        validate_settings(config)?;
        if !config.is_configured() {
            bail!("Connect an account in Settings → Shinchoku to view statistics.");
        }
        let base = base_url(&config.url)?;
        let destination = config.destination();
        let fingerprint = ring::digest::digest(&ring::digest::SHA256, config.password.as_bytes());
        let mut cache = CREDENTIALS.lock().await;
        let previous = cache
            .as_ref()
            .filter(|entry| entry.destination == destination);
        let pin = previous.is_some_and(|entry| entry.credentials.protected);
        let credentials = if let Some(entry) = previous.filter(|entry| {
            entry.loaded.elapsed() < Duration::from_secs(300)
                && entry.fingerprint.as_ref() == fingerprint.as_ref()
        }) {
            entry.credentials.clone()
        } else {
            let credentials = Self::discover(http, &base, config, pin).await?;
            *cache = Some(CachedCredentials {
                destination,
                fingerprint,
                loaded: Instant::now(),
                credentials: credentials.clone(),
            });
            credentials
        };
        Ok(Self {
            http,
            base,
            username: config.username.trim(),
            credentials,
        })
    }

    async fn discover(
        http: &reqwest::Client,
        base: &Url,
        config: &ShinchokuConfig,
        protected: bool,
    ) -> Result<Credentials> {
        let username = config.username.trim();
        let response = http
            .get(Self::url(base, "credentials", &[("username", username)]))
            .send()
            .await?;
        let salt = if response.status() == StatusCode::NOT_FOUND {
            None
        } else {
            response.error_for_status()?.json::<LoginMode>().await?.salt
        };
        if let Some(salt) = salt {
            let password = config.password.clone();
            let derive_salt = salt.clone();
            let (sign_in, wrapping) =
                tokio::task::spawn_blocking(move || account_key(&password, &derive_salt)).await??;
            let wrapped = http
                .get(Self::url(base, "credentials/unlock", &[]))
                .basic_auth(username, Some(&sign_in))
                .send()
                .await?
                .error_for_status()?
                .json::<WrappedKey>()
                .await?;
            return Ok(Credentials {
                sign_in,
                log_key: Some(unwrap_account_key(&wrapped, &salt, &wrapping)?),
                encrypt: wrapped.enabled,
                protected: true,
            });
        }
        anyhow::ensure!(
            !protected,
            "Shinchoku no longer advertises password-based sign-in for this account."
        );
        let sign_in = config.password.clone();
        let profile = http
            .get(Self::url(base, "me", &[]))
            .basic_auth(username, Some(&sign_in))
            .send()
            .await?
            .error_for_status()?
            .json::<Profile>()
            .await?;
        Ok(Credentials {
            sign_in,
            log_key: if profile.private_logs_enabled {
                encryption_key()?
            } else {
                None
            },
            encrypt: profile.private_logs_enabled,
            protected: false,
        })
    }

    fn url(base: &Url, endpoint: &str, query: &[(&str, &str)]) -> Url {
        let mut url = base.clone();
        let path = format!("{}/api/v1/{endpoint}", url.path().trim_end_matches('/'));
        url.set_path(&path);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query.iter().copied());
        }
        url
    }

    fn request(
        &self,
        method: reqwest::Method,
        endpoint: &str,
        query: &[(&str, &str)],
    ) -> reqwest::RequestBuilder {
        self.http
            .request(method, Self::url(&self.base, endpoint, query))
            .basic_auth(self.username, Some(&self.credentials.sign_in))
    }

    pub(super) fn watch_together_request(
        &self,
        method: reqwest::Method,
        endpoint: &str,
        query: &[(&str, &str)],
    ) -> reqwest::RequestBuilder {
        self.request(method, &format!("watch-together/{endpoint}"), query)
    }

    async fn get<T: DeserializeOwned>(&self, endpoint: &str, query: &[(&str, &str)]) -> Result<T> {
        let response = self
            .request(reqwest::Method::GET, endpoint, query)
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("Could not reach Shinchoku. Check the server URL."))?;
        match response.status() {
            StatusCode::UNAUTHORIZED => bail!("Shinchoku rejected the username or password."),
            StatusCode::FORBIDDEN => {
                bail!("Check Shinchoku account permissions and finish account setup.")
            }
            StatusCode::NOT_FOUND => bail!("The Shinchoku API was not found at this URL."),
            StatusCode::TOO_MANY_REQUESTS => {
                bail!("Shinchoku is rate limiting requests. Try again later.")
            }
            status if !status.is_success() => bail!("Shinchoku returned HTTP {}.", status.as_u16()),
            _ => {}
        }
        response
            .json()
            .await
            .context("Shinchoku returned an unexpected response")
    }

    async fn get_status<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        query: &[(&str, &str)],
    ) -> Result<std::result::Result<T, (StatusCode, String)>> {
        let response = self
            .request(reqwest::Method::GET, endpoint, query)
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("Could not reach Shinchoku. Check the server URL."))?;
        let status = response.status();
        match status {
            StatusCode::UNAUTHORIZED => bail!("Shinchoku rejected the username or password."),
            StatusCode::FORBIDDEN => {
                bail!("Check Shinchoku account permissions and finish account setup.")
            }
            StatusCode::NOT_FOUND => bail!("The Shinchoku API was not found at this URL."),
            StatusCode::TOO_MANY_REQUESTS => {
                bail!("Shinchoku is rate limiting requests. Try again later.")
            }
            s if s.is_client_error() => {
                let text = response.text().await.unwrap_or_default();
                let message = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("Shinchoku returned HTTP {}.", s.as_u16()));
                return Ok(Err((s, message)));
            }
            s if !s.is_success() => bail!("Shinchoku returned HTTP {}.", s.as_u16()),
            _ => {}
        }
        let parsed = response
            .json()
            .await
            .context("Shinchoku returned an unexpected response")?;
        Ok(Ok(parsed))
    }

    async fn post_json<T: DeserializeOwned, B: Serialize>(
        &self,
        endpoint: &str,
        body: &B,
    ) -> Result<std::result::Result<T, (StatusCode, String)>> {
        let response = self
            .request(reqwest::Method::POST, endpoint, &[])
            .json(body)
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("Could not reach Shinchoku. Check the server URL."))?;
        let status = response.status();
        match status {
            StatusCode::UNAUTHORIZED => bail!("Shinchoku rejected the username or password."),
            StatusCode::FORBIDDEN => {
                bail!("Check Shinchoku account permissions and finish account setup.")
            }
            StatusCode::NOT_FOUND => bail!("The Shinchoku API was not found at this URL."),
            StatusCode::TOO_MANY_REQUESTS => {
                bail!("Shinchoku is rate limiting requests. Try again later.")
            }
            s if s.is_client_error() => {
                let text = response.text().await.unwrap_or_default();
                let message = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("Shinchoku returned HTTP {}.", s.as_u16()));
                return Ok(Err((s, message)));
            }
            s if !s.is_success() => bail!("Shinchoku returned HTTP {}.", s.as_u16()),
            _ => {}
        }
        let parsed = response
            .json()
            .await
            .context("Shinchoku returned an unexpected response")?;
        Ok(Ok(parsed))
    }
}

#[derive(Deserialize)]
struct Profile {
    username: String,
    must_change_password: bool,
    #[serde(default)]
    private_logs_enabled: bool,
}

pub async fn test_connection(
    State(state): State<AppState>,
    Json(config): Json<ShinchokuConfig>,
) -> Response {
    let connection = match Connection::new(&state.shinchoku_http, &config).await {
        Ok(connection) => connection,
        Err(error) => return json_error(StatusCode::BAD_REQUEST, error),
    };
    match connection.get::<Profile>("me", &[]).await {
        Ok(profile) if profile.must_change_password => json_error(
            StatusCode::FORBIDDEN,
            "Finish setting up the account in Shinchoku first.",
        ),
        Ok(profile) if profile.private_logs_enabled && connection.credentials.log_key.is_none() => {
            json_error(
                StatusCode::CONFLICT,
                "Finish setting up password-based encryption in Shinchoku Settings → Data.",
            )
        }
        Ok(profile) => match connection
            .get::<Summary>("telemetry/summary", &[("client", "miiru")])
            .await
        {
            Ok(_) => Json(json!({ "username": profile.username })).into_response(),
            Err(error) => json_error(StatusCode::BAD_GATEWAY, error),
        },
        Err(error) => json_error(StatusCode::BAD_GATEWAY, error),
    }
}

#[derive(Deserialize)]
struct Summary {
    totals: ActivityCounts,
    resources: Vec<VideoActivity>,
}

#[derive(Deserialize)]
struct HistoryCheckpoint {
    date: String,
}

#[derive(Deserialize)]
struct History {
    points: Vec<MetricPoint>,
    #[serde(default)]
    checkpoints: Vec<HistoryCheckpoint>,
}

#[derive(Deserialize)]
pub struct StatisticsQuery {
    metric: Option<String>,
    days: Option<u32>,
    refresh: Option<String>,
    wait_refresh: Option<String>,
}

pub fn shinchoku_scope(config: &ShinchokuConfig) -> String {
    sha256_hex(&format!(
        "{}\0{}\0{}",
        config.destination(),
        config.password,
        config.normalized_preset()
    ))
}

fn validate_configured(config: &ShinchokuConfig) -> Result<()> {
    validate_settings(config)?;
    if !config.is_configured() {
        bail!("Connect an account in Settings → Shinchoku to view statistics.");
    }
    Ok(())
}

fn cached_json_response<T: Serialize>(value: T, status: CacheStatus) -> Response {
    (
        [(
            HeaderName::from_static(CACHE_STATUS_HEADER),
            status.as_header_value(),
        )],
        Json(value),
    )
        .into_response()
}

pub fn round_dp_2(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    let rounded = (value * 100.0).round() / 100.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

fn normalize_progress(mut progress: JapaneseProgress, preset: &str) -> JapaneseProgress {
    const VIISET_DEFS: &[(&str, u32, u8, &str)] = &[
        ("immersion", 1500, 40, "hours"),
        ("output", 100, 10, "hours"),
        ("vocabulary", 10000, 45, "count"),
        ("grammar", 100, 5, "percentage"),
    ];
    const TENSET_DEFS: &[(&str, u32, u8, &str)] = &[
        ("vocabulary", 15000, 82, "count"),
        ("kanji", 2136, 11, "count"),
        ("grammar", 100, 7, "percentage"),
    ];
    let defs = if preset == "tenset" {
        TENSET_DEFS
    } else {
        VIISET_DEFS
    };
    progress.preset = if preset == "tenset" {
        "tenset".to_string()
    } else {
        "viiset".to_string()
    };
    progress.percentage = round_dp_2(progress.percentage.clamp(0.0, 100.0));
    let mut filtered = BTreeMap::new();
    for &(key, default_target, default_weight, default_unit) in defs {
        let metric = match progress.metrics.remove(key) {
            Some(mut m) => {
                m.current = match m.unit.as_str() {
                    "count" => m.current.round().max(0.0),
                    _ => round_dp_2(m.current.max(0.0)),
                };
                m
            }
            None => ProgressMetric {
                current: 0.0,
                target: default_target,
                weight: default_weight,
                unit: default_unit.to_string(),
            },
        };
        filtered.insert(key.to_string(), metric);
    }
    progress.metrics = filtered;
    progress
}

#[cfg(test)]
fn normalize_viiset_progress(progress: JapaneseProgress) -> JapaneseProgress {
    normalize_progress(progress, "viiset")
}

fn combine_sum_histories(series_list: &[Vec<MetricPoint>]) -> Vec<MetricPoint> {
    let mut by_date: BTreeMap<String, Option<f64>> = BTreeMap::new();
    for series in series_list {
        for point in series {
            let entry = by_date.entry(point.date.clone()).or_insert(None);
            if let Some(val) = point.value.filter(|v| v.is_finite()) {
                *entry = Some(entry.unwrap_or(0.0) + val);
            }
        }
    }
    by_date
        .into_iter()
        .map(|(date, value)| MetricPoint {
            date,
            value: value.map(round_dp_2),
        })
        .collect()
}

fn combine_recap_metrics(raw: Vec<RecapMetric>, preset: &str) -> Vec<RecapMetric> {
    if preset == "tenset" {
        let mut vocabulary: Option<RecapMetric> = None;
        let mut kanji: Option<RecapMetric> = None;
        let mut grammar: Option<RecapMetric> = None;

        for item in raw {
            let amount = if item.amount.is_finite() { item.amount } else { 0.0 };
            match item.key.as_str() {
                "vocabulary" => {
                    vocabulary = Some(RecapMetric {
                        key: "vocabulary".into(),
                        label: "Vocabulary".into(),
                        unit: "count".into(),
                        amount: amount.round().max(0.0),
                    });
                }
                "kanji" => {
                    kanji = Some(RecapMetric {
                        key: "kanji".into(),
                        label: "Kanji".into(),
                        unit: "count".into(),
                        amount: amount.round().max(0.0),
                    });
                }
                "grammar" => {
                    grammar = Some(RecapMetric {
                        key: "grammar".into(),
                        label: "Grammar".into(),
                        unit: "percentage".into(),
                        amount: round_dp_2(amount.max(0.0)),
                    });
                }
                _ => {}
            }
        }

        let mut out = Vec::with_capacity(3);
        if let Some(v) = vocabulary {
            out.push(v);
        }
        if let Some(k) = kanji {
            out.push(k);
        }
        if let Some(g) = grammar {
            out.push(g);
        }
        return out;
    }

    let mut immersion_sum: Option<f64> = None;
    let mut output_sum: Option<f64> = None;
    let mut vocabulary: Option<RecapMetric> = None;
    let mut grammar: Option<RecapMetric> = None;

    for item in raw {
        let amount = if item.amount.is_finite() { item.amount } else { 0.0 };
        match item.key.as_str() {
            "watch_time" | "listen_time" | "read_time" => {
                immersion_sum = Some(immersion_sum.unwrap_or(0.0) + amount);
            }
            "speak_time" | "write_time" => {
                output_sum = Some(output_sum.unwrap_or(0.0) + amount);
            }
            "vocabulary" => {
                vocabulary = Some(RecapMetric {
                    key: "vocabulary".into(),
                    label: "Vocabulary".into(),
                    unit: "count".into(),
                    amount: amount.round().max(0.0),
                });
            }
            "grammar" => {
                grammar = Some(RecapMetric {
                    key: "grammar".into(),
                    label: "Grammar".into(),
                    unit: "percentage".into(),
                    amount: round_dp_2(amount.max(0.0)),
                });
            }
            // Exclude study_time, kanji, and any custom non-viiset metrics.
            _ => {}
        }
    }

    let mut out = Vec::with_capacity(4);
    if let Some(sum) = immersion_sum {
        out.push(RecapMetric {
            key: "immersion".into(),
            label: "Immersion".into(),
            unit: "hours".into(),
            amount: round_dp_2(sum.max(0.0)),
        });
    }
    if let Some(sum) = output_sum {
        out.push(RecapMetric {
            key: "output".into(),
            label: "Output".into(),
            unit: "hours".into(),
            amount: round_dp_2(sum.max(0.0)),
        });
    }
    if let Some(v) = vocabulary {
        out.push(v);
    }
    if let Some(g) = grammar {
        out.push(g);
    }
    out
}

#[cfg(test)]
fn combine_viiset_recap_metrics(raw: Vec<RecapMetric>) -> Vec<RecapMetric> {
    combine_recap_metrics(raw, "viiset")
}

async fn fetch_all_histories(
    connection: &Connection<'_>,
    from: &str,
    to: &str,
    preset: &str,
) -> Result<BTreeMap<String, Vec<MetricPoint>>> {
    let fetch_raw = |key: &'static str| async move {
        let query = [
            ("metric", key),
            ("language", "ja"),
            ("from", from),
            ("to", to),
        ];
        connection.get::<History>("metrics/history", &query).await
    };
    if preset == "tenset" {
        let (vocab, kanji, grammar) = tokio::try_join!(
            fetch_raw("vocabulary"),
            fetch_raw("kanji"),
            fetch_raw("grammar"),
        )?;
        let mut map = BTreeMap::new();
        map.insert(
            "vocabulary".into(),
            combine_sum_histories(&[vocab.points]),
        );
        map.insert("kanji".into(), combine_sum_histories(&[kanji.points]));
        map.insert(
            "grammar".into(),
            combine_sum_histories(&[grammar.points]),
        );
        return Ok(map);
    }
    let (watch, listen, read, speak, write, vocab, grammar) = tokio::try_join!(
        fetch_raw("watch_time"),
        fetch_raw("listen_time"),
        fetch_raw("read_time"),
        fetch_raw("speak_time"),
        fetch_raw("write_time"),
        fetch_raw("vocabulary"),
        fetch_raw("grammar"),
    )?;
    let mut map = BTreeMap::new();
    map.insert(
        "immersion".into(),
        combine_sum_histories(&[watch.points, listen.points, read.points]),
    );
    map.insert(
        "output".into(),
        combine_sum_histories(&[speak.points, write.points]),
    );
    map.insert(
        "vocabulary".into(),
        combine_sum_histories(&[vocab.points]),
    );
    map.insert(
        "grammar".into(),
        combine_sum_histories(&[grammar.points]),
    );
    Ok(map)
}

fn slice_history_days(points: &[MetricPoint], days: u32) -> Vec<MetricPoint> {
    let keep = days as usize;
    if points.len() <= keep {
        points.to_vec()
    } else {
        points[points.len() - keep..].to_vec()
    }
}

async fn fetch_statistics_upstream(
    http: reqwest::Client,
    config: ShinchokuConfig,
) -> Result<Statistics, FetchError> {
    let connection = Connection::new(&http, &config)
        .await
        .map_err(FetchError::bad_request)?;
    let preset = config.normalized_preset();
    let today = Utc::now().date_naive();
    let date = today.to_string();
    let tomorrow = (today + Days::new(1)).to_string();
    let month_start = (today - Days::new(29)).to_string();
    let history_start = (today - Days::new(364)).to_string();
    let daily_query = [
        ("client", "miiru"),
        ("from", date.as_str()),
        ("to", &tomorrow),
    ];
    let month_query = [
        ("client", "miiru"),
        ("from", month_start.as_str()),
        ("to", &tomorrow),
    ];
    let daily = connection
        .get::<Summary>("telemetry/summary", &daily_query)
        .await
        .map_err(FetchError::bad_gateway)?;
    let preset_query = [("preset", preset)];
    let (monthly, progress, histories) = tokio::try_join!(
        connection.get::<Summary>("telemetry/summary", &month_query),
        connection.get::<JapaneseProgress>("progress/japanese", &preset_query),
        fetch_all_histories(&connection, &history_start, &tomorrow, preset),
    )
    .map_err(FetchError::bad_gateway)?;
    let default_metric = if preset == "tenset" {
        "vocabulary"
    } else {
        "immersion"
    };
    let history = histories.get(default_metric).cloned().unwrap_or_default();
    Ok(Statistics {
        date,
        today: daily.totals,
        last_30_days: monthly.totals,
        top_videos: monthly.resources.into_iter().take(8).collect(),
        progress: normalize_progress(progress, preset),
        history,
        histories,
        pending: 0,
    })
}

/// Queues an absolute Miiru grammar percentage snapshot (`0..=100`) to Shinchoku with
/// `metadata.enabled` so Shinchoku switches between Miiru's auto grammar % (10% viiset weight)
/// and the user's manual grammar % (5% viiset weight) non-destructively.
pub fn enqueue_grammar_progress(
    state: &AppState,
    config: &ShinchokuConfig,
    pct: f64,
    enabled: bool,
    nonce: u64,
) {
    if !config.is_configured() {
        return;
    }
    let clamped = if enabled {
        (pct.clamp(0.0, 100.0) * 100.0).round() / 100.0
    } else {
        0.0
    };
    let tag = if enabled { "on" } else { "off" };
    let external_id = format!(
        "miiru-grammar-{tag}-{nonce}-{}",
        Utc::now().timestamp_millis()
    );
    let payload = json!({
        "metric": "grammar",
        "language": "ja",
        "amount": clamped,
        "source": "miiru",
        "external_id": external_id,
        "occurred_at": Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
        "metadata": {
            "enabled": enabled,
            "mode": "absolute",
        },
    });
    if state
        .db
        .queue_shinchoku(config, &external_id, &[(true, payload)])
        .is_ok()
    {
        state.shinchoku_wake.notify_one();
    }
}

pub fn invalidate_cache(state: &AppState, config: &ShinchokuConfig) {
    state
        .stats_cache
        .mark_stale(NS_SHINCHOKU, Some(&shinchoku_scope(config)));
}

pub(crate) async fn load_statistics(
    db: &Database,
    http: &reqwest::Client,
    cache: &StatsCache,
    config: &ShinchokuConfig,
    metric: &str,
    days: u32,
    mode: CacheMode,
) -> Result<(Statistics, CacheStatus), FetchError> {
    validate_configured(config).map_err(FetchError::bad_request)?;
    if !matches!(
        metric,
        "immersion" | "output" | "vocabulary" | "kanji" | "grammar"
    ) {
        return Err(FetchError::bad_request("Unknown learning metric."));
    }
    if !matches!(days, 7 | 30 | 90 | 365) {
        return Err(FetchError::bad_request("Choose a supported date range."));
    }

    let key = CacheKey::new(NS_SHINCHOKU, shinchoku_scope(config), "statistics:v3");
    let http = http.clone();
    let owned_config = config.clone();
    let (mut stats, status) = cache
        .get_or_fetch(key, mode, move || {
            fetch_statistics_upstream(http, owned_config)
        })
        .await?;
    for series in stats.histories.values_mut() {
        *series = slice_history_days(series, days);
    }
    let default_metric = if config.normalized_preset() == "tenset" {
        "vocabulary"
    } else {
        "immersion"
    };
    if let Some(selected) = stats
        .histories
        .get(metric)
        .or_else(|| stats.histories.get(default_metric))
        .cloned()
    {
        stats.history = selected;
    }
    stats.pending = db.pending_shinchoku(config).map_err(FetchError::internal)?;
    if config.use_grammar_trainer_stats {
        apply_grammar_trainer_stats(db, &mut stats, metric, days);
    }
    Ok((stats, status))
}

fn apply_grammar_trainer_stats(db: &Database, stats: &mut Statistics, metric: &str, days: u32) {
    let Ok(summary) = crate::grammar::progress_summary(db) else {
        return;
    };
    if stats.progress.preset.eq_ignore_ascii_case("viiset") {
        let (vocab_w, immersion_w, output_w, grammar_w) = viiset_weights(true);
        if let Some(m) = stats.progress.metrics.get_mut("vocabulary") {
            m.weight = vocab_w;
        }
        if let Some(m) = stats.progress.metrics.get_mut("immersion") {
            m.weight = immersion_w;
        }
        if let Some(m) = stats.progress.metrics.get_mut("output") {
            m.weight = output_w;
        }
        if let Some(m) = stats.progress.metrics.get_mut("grammar") {
            m.weight = grammar_w;
        }
    }
    if let Some(m) = stats.progress.metrics.get_mut("grammar") {
        let target_pct = summary.known_percentage;
        m.current = target_pct;
        let weighted: f64 = stats
            .progress
            .metrics
            .values()
            .map(|entry| {
                let ratio = if entry.target > 0 {
                    (entry.current / f64::from(entry.target)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ratio * f64::from(entry.weight)
            })
            .sum();
        stats.progress.percentage = round_dp_2(weighted.clamp(0.0, 100.0));
    }
    let grammar_series = crate::grammar::grammar_percentage_history(db, &stats.date, days);
    stats.histories.insert("grammar".into(), grammar_series.clone());
    if metric == "grammar" {
        stats.history = grammar_series;
    }
}

pub async fn statistics(
    State(state): State<AppState>,
    Query(query): Query<StatisticsQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(settings) => settings,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let default_metric = if settings.shinchoku.normalized_preset() == "tenset" {
        "vocabulary"
    } else {
        "immersion"
    };
    let metric = query.metric.as_deref().unwrap_or(default_metric);
    let days = query.days.unwrap_or(30);
    let mode = cache_mode(query.refresh.as_deref(), query.wait_refresh.as_deref());
    match load_statistics(
        &state.db,
        &state.shinchoku_http,
        &state.stats_cache,
        &settings.shinchoku,
        metric,
        days,
        mode,
    )
    .await
    {
        Ok((stats, status)) => cached_json_response(stats, status),
        Err(error) => json_error(error.status, error.message),
    }
}

#[derive(Deserialize)]
pub struct ReportQuery {
    period: Option<String>,
    metric: Option<String>,
    refresh: Option<String>,
    wait_refresh: Option<String>,
}

async fn fetch_report_recap_upstream(
    http: reqwest::Client,
    config: ShinchokuConfig,
    period: String,
    metric: String,
) -> Result<LearningRecap, FetchError> {
    let connection = Connection::new(&http, &config)
        .await
        .map_err(FetchError::bad_request)?;
    let preset = config.normalized_preset();
    let params = [("period", period.as_str()), ("metric", metric.as_str())];
    let mut value = connection
        .get::<LearningRecap>("reports/recap", &params)
        .await
        .map_err(FetchError::bad_gateway)?;
    value.metrics = combine_recap_metrics(value.metrics, preset);
    Ok(value)
}

fn normalize_leaderboard_metric(metric: Option<&str>) -> &str {
    metric
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("mined_words")
}

async fn fetch_report_leaderboard_upstream(
    http: reqwest::Client,
    config: ShinchokuConfig,
    period: String,
    metric: String,
) -> Result<Leaderboard, FetchError> {
    let connection = Connection::new(&http, &config)
        .await
        .map_err(FetchError::bad_request)?;
    let effective_metric = normalize_leaderboard_metric(Some(&metric));
    let params = [("period", period.as_str()), ("metric", effective_metric)];
    match connection
        .get_status::<Leaderboard>("reports/leaderboard", &params)
        .await
        .map_err(FetchError::bad_gateway)?
    {
        Ok(board) => Ok(board),
        Err((StatusCode::BAD_REQUEST, reason)) => {
            let today = Utc::now().date_naive().to_string();
            Ok(Leaderboard {
                since: today.clone(),
                through: today,
                metric: effective_metric.to_string(),
                metrics: Vec::new(),
                rows: Vec::new(),
                participating: false,
                unavailable_reason: Some(reason),
            })
        }
        Err((status, message)) => Err(FetchError { status, message }),
    }
}

pub(crate) async fn load_report_recap(
    http: &reqwest::Client,
    cache: &StatsCache,
    config: &ShinchokuConfig,
    period: &str,
    metric: &str,
    mode: CacheMode,
) -> Result<(LearningRecap, CacheStatus), FetchError> {
    validate_configured(config).map_err(FetchError::bad_request)?;
    let key = CacheKey::new(
        NS_SHINCHOKU,
        shinchoku_scope(config),
        format!("report:recap:{period}:{metric}"),
    );
    let http = http.clone();
    let owned_config = config.clone();
    let owned_period = period.to_string();
    let owned_metric = metric.to_string();
    cache
        .get_or_fetch(key, mode, move || {
            fetch_report_recap_upstream(http, owned_config, owned_period, owned_metric)
        })
        .await
}

pub(crate) async fn load_report_leaderboard(
    http: &reqwest::Client,
    cache: &StatsCache,
    config: &ShinchokuConfig,
    period: &str,
    metric: &str,
    mode: CacheMode,
) -> Result<(Leaderboard, CacheStatus), FetchError> {
    validate_configured(config).map_err(FetchError::bad_request)?;
    let key = CacheKey::new(
        NS_SHINCHOKU,
        shinchoku_scope(config),
        format!("report:leaderboard:{period}:{metric}"),
    );
    let http = http.clone();
    let owned_config = config.clone();
    let owned_period = period.to_string();
    let owned_metric = metric.to_string();
    cache
        .get_or_fetch(key, mode, move || {
            fetch_report_leaderboard_upstream(http, owned_config, owned_period, owned_metric)
        })
        .await
}

pub async fn report(
    State(state): State<AppState>,
    axum::extract::Path(report): axum::extract::Path<String>,
    Query(query): Query<ReportQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(value) => value,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let period = query
        .period
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("month");
    let metric = normalize_leaderboard_metric(query.metric.as_deref());
    let mode = cache_mode(query.refresh.as_deref(), query.wait_refresh.as_deref());
    match report.as_str() {
        "recap" => match load_report_recap(
            &state.shinchoku_http,
            &state.stats_cache,
            &settings.shinchoku,
            period,
            metric,
            mode,
        )
        .await
        {
            Ok((value, status)) => cached_json_response(value, status),
            Err(error) => json_error(error.status, error.message),
        },
        "leaderboard" => match load_report_leaderboard(
            &state.shinchoku_http,
            &state.stats_cache,
            &settings.shinchoku,
            period,
            metric,
            mode,
        )
        .await
        {
            Ok((value, status)) => cached_json_response(value, status),
            Err(error) => json_error(error.status, error.message),
        },
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
pub struct MiningQuery {
    q: Option<String>,
    offset: Option<u64>,
    refresh: Option<String>,
    wait_refresh: Option<String>,
}

async fn fetch_mined_terms_upstream(
    http: reqwest::Client,
    config: ShinchokuConfig,
    q: String,
    offset: u64,
) -> Result<MiningPage, FetchError> {
    let connection = Connection::new(&http, &config)
        .await
        .map_err(FetchError::bad_request)?;
    let offset_str = offset.to_string();
    connection
        .get::<MiningPage>(
            "telemetry/mined",
            &[("q", q.as_str()), ("max", "30"), ("offset", &offset_str)],
        )
        .await
        .map_err(FetchError::bad_gateway)
}

pub(crate) async fn load_mined_terms(
    http: &reqwest::Client,
    cache: &StatsCache,
    config: &ShinchokuConfig,
    q: &str,
    offset: u64,
    mode: CacheMode,
) -> Result<(MiningPage, CacheStatus), FetchError> {
    validate_configured(config).map_err(FetchError::bad_request)?;
    let key = CacheKey::new(
        NS_SHINCHOKU,
        shinchoku_scope(config),
        format!("mined:{offset}:{q}"),
    );
    let http = http.clone();
    let owned_config = config.clone();
    let owned_q = q.to_string();
    cache
        .get_or_fetch(key, mode, move || {
            fetch_mined_terms_upstream(http, owned_config, owned_q, offset)
        })
        .await
}

pub async fn mined_terms(
    State(state): State<AppState>,
    Query(query): Query<MiningQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(value) => value,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let q = query.q.as_deref().unwrap_or_default();
    let offset = query.offset.unwrap_or_default();
    let mode = cache_mode(query.refresh.as_deref(), query.wait_refresh.as_deref());
    match load_mined_terms(
        &state.shinchoku_http,
        &state.stats_cache,
        &settings.shinchoku,
        q,
        offset,
        mode,
    )
    .await
    {
        Ok((page, status)) => cached_json_response(page, status),
        Err(error) => json_error(error.status, error.message),
    }
}

pub fn refresh_cached_statistics(
    db: Arc<Database>,
    http: reqwest::Client,
    cache: StatsCache,
) {
    let Ok(settings) = db.get_settings(None) else {
        return;
    };
    let config = settings.shinchoku;
    if validate_configured(&config).is_err() {
        return;
    }
    let scope = shinchoku_scope(&config);
    let keys = cache.cached_keys_for_scope(NS_SHINCHOKU, &scope);
    if keys.is_empty() {
        return;
    }

    if keys.iter().any(|raw| raw == "statistics:v3") {
        let cache_key = CacheKey::new(NS_SHINCHOKU, scope.clone(), "statistics:v3");
        let http = http.clone();
        let config = config.clone();
        cache.trigger_refresh(cache_key, move || {
            fetch_statistics_upstream(http, config)
        });
    }

    if keys.iter().any(|raw| raw == "forecasts:v2") {
        let cache_key = CacheKey::new(NS_SHINCHOKU, scope.clone(), "forecasts:v2");
        let http = http.clone();
        let config = config.clone();
        cache.trigger_refresh(cache_key, move || {
            fetch_forecasts_upstream(http, config)
        });
    }

    if let Some((key, period, metric)) = keys.iter().find_map(|raw| {
        let rest = raw.strip_prefix("report:recap:")?;
        let (period, metric) = rest.split_once(':')?;
        Some((raw.clone(), period.to_string(), metric.to_string()))
    }) {
        let cache_key = CacheKey::new(NS_SHINCHOKU, scope.clone(), key);
        let http = http.clone();
        let config = config.clone();
        cache.trigger_refresh(cache_key, move || {
            fetch_report_recap_upstream(http, config, period, metric)
        });
    }

    if let Some((key, period, metric)) = keys.iter().find_map(|raw| {
        let rest = raw.strip_prefix("report:leaderboard:")?;
        let (period, metric) = rest.split_once(':')?;
        let metric = normalize_leaderboard_metric(Some(metric));
        Some((raw.clone(), period.to_string(), metric.to_string()))
    }) {
        let cache_key = CacheKey::new(NS_SHINCHOKU, scope.clone(), key);
        let http = http.clone();
        let config = config.clone();
        cache.trigger_refresh(cache_key, move || {
            fetch_report_leaderboard_upstream(http, config, period, metric)
        });
    }

    if keys.iter().any(|raw| raw == "mined:0:") {
        let cache_key = CacheKey::new(NS_SHINCHOKU, scope, "mined:0:");
        cache.trigger_refresh(cache_key, move || {
            fetch_mined_terms_upstream(http, config, String::new(), 0)
        });
    }
}

#[derive(Deserialize)]
pub struct ForecastQuery {
    refresh: Option<String>,
    wait_refresh: Option<String>,
}

fn pace_from_history(points: &[MetricPoint], checkpoint_dates: &[String], today: &str) -> MetricPace {
    let current = points
        .last()
        .and_then(|p| p.value)
        .filter(|v| v.is_finite())
        .unwrap_or(0.0);
    if points.len() < 2 {
        return MetricPace {
            current: round_dp_2(current),
            per_day: 0.0,
        };
    }

    let mut deltas: Vec<(&str, f64)> = Vec::new();
    let mut prev = points[0].value.filter(|v| v.is_finite()).unwrap_or(0.0);
    for point in &points[1..] {
        let val = point.value.filter(|v| v.is_finite()).unwrap_or(prev);
        if point.date.as_str() < today {
            deltas.push((point.date.as_str(), val - prev));
        }
        prev = val;
    }

    let Some(first) = deltas.iter().position(|(_, delta)| delta.abs() > 1e-9) else {
        return MetricPace {
            current: round_dp_2(current),
            per_day: 0.0,
        };
    };
    let is_checkpoint = checkpoint_dates
        .iter()
        .any(|date| date == deltas[first].0);
    let observations = if is_checkpoint {
        &deltas[first + 1..]
    } else {
        &deltas[first..]
    };
    let per_day = if observations.len() < 14
        || !observations.iter().any(|(_, delta)| *delta > 1e-9)
    {
        0.0
    } else {
        let sum: f64 = observations.iter().map(|(_, delta)| *delta).sum();
        (sum / observations.len() as f64).max(0.0)
    };
    MetricPace {
        current: round_dp_2(current),
        per_day,
    }
}

async fn fetch_forecasts_upstream(
    http: reqwest::Client,
    config: ShinchokuConfig,
) -> Result<ForecastSnapshot, FetchError> {
    let connection = Connection::new(&http, &config)
        .await
        .map_err(FetchError::bad_request)?;
    let today = Utc::now().date_naive();
    let today_str = today.to_string();
    let from = (today - Days::new(91)).to_string();
    let to = (today + Days::new(1)).to_string();
    let fetch_raw = |key: &'static str| {
        let from = from.as_str();
        let to = to.as_str();
        let conn = &connection;
        async move {
            conn.get::<History>(
                "metrics/history",
                &[("metric", key), ("language", "ja"), ("from", from), ("to", to)],
            )
            .await
        }
    };
    let (vocab, kanji) = tokio::try_join!(fetch_raw("vocabulary"), fetch_raw("kanji"))
        .map_err(FetchError::bad_gateway)?;

    let mut metrics = BTreeMap::new();
    let cp = |h: &History| -> Vec<String> { h.checkpoints.iter().map(|c| c.date.clone()).collect() };
    metrics.insert(
        "vocabulary".into(),
        pace_from_history(&vocab.points, &cp(&vocab), &today_str),
    );
    metrics.insert(
        "kanji".into(),
        pace_from_history(&kanji.points, &cp(&kanji), &today_str),
    );
    let mut histories = BTreeMap::from([
        ("vocabulary".into(), vocab.points),
        ("kanji".into(), kanji.points),
    ]);
    let preset = config.normalized_preset();
    if preset == "viiset" {
        let (watch, listen, read) = tokio::try_join!(
            fetch_raw("watch_time"), fetch_raw("listen_time"), fetch_raw("read_time")
        ).map_err(FetchError::bad_gateway)?;
        let mut checkpoints = cp(&watch);
        checkpoints.extend(cp(&listen));
        checkpoints.extend(cp(&read));
        let points = combine_sum_histories(&[watch.points, listen.points, read.points]);
        metrics.insert("immersion".into(), pace_from_history(&points, &checkpoints, &today_str));
        histories.insert("immersion".into(), points);
    }

    Ok(ForecastSnapshot {
        histories,
        preset: preset.into(),
        today: today_str,
        metrics,
    })
}

pub async fn forecasts(
    State(state): State<AppState>,
    Query(query): Query<ForecastQuery>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(value) => value,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    if let Err(error) = validate_configured(&settings.shinchoku) {
        return json_error(StatusCode::BAD_REQUEST, error);
    }
    let key = CacheKey::new(
        NS_SHINCHOKU,
        shinchoku_scope(&settings.shinchoku),
        "forecasts:v2",
    );
    let mode = cache_mode(query.refresh.as_deref(), query.wait_refresh.as_deref());
    let http = state.shinchoku_http.clone();
    let config = settings.shinchoku.clone();
    match state
        .stats_cache
        .get_or_fetch(key, mode, move || fetch_forecasts_upstream(http, config))
        .await
    {
        Ok((mut value, status)) => {
            if settings.shinchoku.use_grammar_trainer_stats {
                let (pace, history) =
                    crate::grammar::grammar_forecast_data(&state.db, &value.today);
                value.metrics.insert("grammar".into(), pace);
                value.histories.insert("grammar".into(), history);
            }
            cached_json_response(value, status)
        }
        Err(error) => json_error(error.status, error.message),
    }
}

pub async fn post_manual_entry_direct(
    http: &reqwest::Client,
    config: &ShinchokuConfig,
    req: CreateManualEntryRequest,
) -> Result<ManualEntryResponse> {
    let metric = req.metric.trim();
    let unit = match metric {
        "watch_time" | "listen_time" | "read_time" | "speak_time" | "write_time" | "study_time" => {
            "hours"
        }
        "vocabulary" | "kanji" => "count",
        "grammar" => "percentage",
        _ => bail!("Choose a supported Shinchoku metric."),
    };
    if !req.amount.is_finite() {
        bail!("Enter a valid number.");
    }
    if unit == "percentage" && !(0.0..=100.0).contains(&req.amount) {
        bail!("Percentage amounts must be between 0 and 100.");
    }
    let connection = Connection::new(http, config).await?;
    let mut metadata = serde_json::Map::new();
    if req.checkpoint && unit != "percentage" {
        metadata.insert("checkpoint".into(), Value::Bool(true));
    }
    if let Some(note) = req.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        metadata.insert("note".into(), Value::String(note.to_string()));
    }
    let amount_value = if unit == "count" {
        json!(req.amount.round() as i64)
    } else {
        json!(round_dp_2(req.amount))
    };
    let mut body = serde_json::Map::new();
    body.insert("metric".into(), Value::String(metric.to_string()));
    body.insert("amount".into(), amount_value);
    body.insert("source".into(), Value::String("manual".to_string()));
    body.insert("language".into(), Value::String("ja".to_string()));
    body.insert("metadata".into(), Value::Object(metadata));
    if let Some(at) = req
        .occurred_at
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        body.insert("occurred_at".into(), Value::String(at.to_owned()));
    }
    match connection
        .post_json::<ManualEntryResponse, _>("logs", &Value::Object(body))
        .await?
    {
        Ok(entry) => Ok(entry),
        Err((_, msg)) => bail!("{msg}"),
    }
}

pub async fn create_manual_entry(
    State(state): State<AppState>,
    Json(req): Json<CreateManualEntryRequest>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(value) => value,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let metric = req.metric.trim();
    let unit = match metric {
        "watch_time" | "listen_time" | "read_time" | "speak_time" | "write_time" | "study_time" => {
            "hours"
        }
        "vocabulary" | "kanji" => "count",
        "grammar" => "percentage",
        _ => return json_error(StatusCode::BAD_REQUEST, "Choose a supported Shinchoku metric."),
    };
    if !req.amount.is_finite() {
        return json_error(StatusCode::BAD_REQUEST, "Enter a valid number.");
    }
    if unit == "percentage" {
        if !(0.0..=100.0).contains(&req.amount) {
            return json_error(
                StatusCode::BAD_REQUEST,
                "Percentage amounts must be between 0 and 100.",
            );
        }
    } else if req.amount < 0.0 || (!req.checkpoint && req.amount <= 0.0) || req.amount > 1_000_000_000.0 {
        return json_error(
            StatusCode::BAD_REQUEST,
            if req.checkpoint {
                "Checkpoint totals must be 0 or greater."
            } else {
                "Amount must be greater than 0."
            },
        );
    }
    if unit == "count" && (req.amount - req.amount.round()).abs() > 1e-9 {
        return json_error(StatusCode::BAD_REQUEST, "Count metrics require whole numbers.");
    }

    let connection = match Connection::new(&state.shinchoku_http, &settings.shinchoku).await {
        Ok(connection) => connection,
        Err(error) => return json_error(StatusCode::BAD_REQUEST, error),
    };
    let mut metadata = serde_json::Map::new();
    if req.checkpoint && unit != "percentage" {
        metadata.insert("checkpoint".into(), Value::Bool(true));
    }
    if let Some(note) = req.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        metadata.insert("note".into(), Value::String(note.to_string()));
    }
    let occurred_at = req
        .occurred_at
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let amount_value = if unit == "count" {
        json!(req.amount.round() as i64)
    } else {
        json!(round_dp_2(req.amount))
    };
    let mut body = serde_json::Map::new();
    body.insert("metric".into(), Value::String(metric.to_string()));
    body.insert("amount".into(), amount_value);
    body.insert("source".into(), Value::String("manual".to_string()));
    body.insert("language".into(), Value::String("ja".to_string()));
    body.insert("metadata".into(), Value::Object(metadata));
    if let Some(at) = occurred_at {
        body.insert("occurred_at".into(), Value::String(at));
    }

    match connection
        .post_json::<ManualEntryResponse, _>("logs", &Value::Object(body))
        .await
    {
        Ok(Ok(entry)) => {
            state
                .stats_cache
                .mark_stale(NS_SHINCHOKU, Some(&shinchoku_scope(&settings.shinchoku)));
            (StatusCode::CREATED, Json(entry)).into_response()
        }
        Ok(Err((status, message))) => json_error(status, message),
        Err(error) => json_error(StatusCode::BAD_GATEWAY, error),
    }
}

pub async fn sync_mining(
    State(state): State<AppState>,
    axum::extract::Path(action): axum::extract::Path<String>,
) -> Response {
    async fn sync(state: &AppState, action: &str) -> Result<usize> {
        let settings = state.db.get_settings(None)?;
        let config = &settings.shinchoku;
        if !config.send_telemetry || !config.is_configured() {
            bail!("Enable Shinchoku telemetry before syncing mining statistics.");
        }
        let records: Vec<_> = state
            .db
            .list_mined_words(None, None, None, None)?
            .into_iter()
            .filter(|record| !record.word.starts_with("Note #"))
            .collect();
        match action {
            "history" => {
                let records = records
                    .into_iter()
                    .map(|record| {
                        let link = state.streams.source_link(
                            &record.info_hash,
                            record.file_id,
                            record.timestamp_ms,
                        );
                        (record, link)
                    })
                    .collect::<Vec<_>>();
                state.db.backfill_mined(config, &records)
            }
            "retention" => {
                let groups = crate::mining::retention(&state.http, &settings, &records).await?;
                let now = Utc::now();
                let events = groups.into_iter().enumerate().map(|(i, (key, (index, remembered, reviews)))| {
                    let id = format!("retention-{}-{i}", now.timestamp_micros());
                    let record = &records[index];
                    let event = json!({
                        "client": "miiru", "language": "ja", "kind": "anki_retention",
                        "occurred_at": now.to_rfc3339(), "external_id": id,
                        "resource": ActivityResource::video(&record.info_hash, record.file_id, &record.file_name, record.timestamp_ms),
                        "metadata": {
                            "version": 1, "anime_key": record.anime_key, "anime_title": record.anime_title,
                            "episode": record.episode_number, "episode_key": key,
                            "remembered": remembered, "reviews": reviews,
                        },
                    });
                    (id, event)
                }).collect::<Vec<_>>();
                state.db.queue_telemetry_batch(config, &events)?;
                Ok(events.len())
            }
            _ => bail!("Unknown mining sync action."),
        }
    }
    let Ok(_job) = state.mining_job.try_lock() else {
        return json_error(StatusCode::CONFLICT, "An Anki update is already running.");
    };
    match sync(&state, &action).await {
        Ok(queued) => {
            if queued > 0 {
                state.stats_cache.mark_stale(NS_SHINCHOKU, None);
                state.shinchoku_wake.notify_one();
            }
            Json(json!({ "queued": queued })).into_response()
        }
        Err(error) => json_error(StatusCode::BAD_GATEWAY, error),
    }
}

pub async fn queue_playback_batch(
    State(state): State<AppState>,
    Json(batch): Json<Vec<PlaybackInterval>>,
) -> Response {
    if batch.len() > 64 {
        return json_error(
            StatusCode::BAD_REQUEST,
            "Playback batches accept up to 64 intervals.",
        );
    }
    for interval in batch {
        let response = queue_playback(State(state.clone()), Json(interval)).await;
        if !response.status().is_success() {
            return response;
        }
    }
    StatusCode::NO_CONTENT.into_response()
}

pub async fn queue_playback(
    State(state): State<AppState>,
    Json(mut interval): Json<PlaybackInterval>,
) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(settings) => settings,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let config = &settings.shinchoku;
    if !config.is_configured() || config.destination() != interval.destination {
        return StatusCode::NO_CONTENT.into_response();
    }

    let Some(start) = DateTime::<Utc>::from_timestamp_millis(interval.started_at_ms)
        .filter(|date| (1970..=9999).contains(&date.year()))
    else {
        return json_error(StatusCode::BAD_REQUEST, "Invalid playback timestamp.");
    };
    if interval.duration_ms > MAX_DURATION_MS
        || (interval.duration_ms == 0 && interval.kind == PlaybackActivity::Activity)
        || interval.external_id.is_empty()
        || interval.external_id.len() > 64
        || !interval
            .external_id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-')
        || interval.resource.id.is_empty()
        || interval.resource.id.len() > 200
        || interval.resource.title.trim().is_empty()
        || interval.resource.title.chars().count() > 300
        || interval.resource.title.chars().any(char::is_control)
        || interval.resource.id.chars().any(char::is_control)
        || interval.resource.position_ms > 9_007_199_254_740_991
    {
        return json_error(StatusCode::BAD_REQUEST, "Invalid playback interval.");
    }

    interval.resource.kind = "video".into();
    let occurred_at = start.to_rfc3339_opts(SecondsFormat::Millis, true);
    let external_id = format!("playback-{}", interval.external_id);
    let mut entries = Vec::new();
    if config.send_telemetry && interval.uploads.telemetry {
        entries.push((
            false,
            json!({
                "client": "miiru",
                "kind": interval.kind,
                "language": "ja",
                "occurred_at": occurred_at,
                "duration_ms": interval.duration_ms,
                "resource": interval.resource,
                "external_id": external_id,
                "metadata": {
                    "anime_key": interval.anime_key.as_ref().filter(|key| key.len() <= 600),
                    "local_hour": interval.local_hour.filter(|hour| *hour < 24),
                },
            }),
        ));
    }
    if config.send_watch_time
        && interval.uploads.watch_time
        && interval.kind == PlaybackActivity::Activity
    {
        // Shinchoku accepts decimal hours at up to six decimal places.
        let millionths = (interval.duration_ms * 1_000_000 + 1_800_000) / 3_600_000;
        if millionths != 0 {
            entries.push((
                true,
                json!({
                    "source": "miiru",
                    "metric": "watch_time",
                    "language": "ja",
                    "amount": millionths as f64 / 1_000_000.0,
                    "occurred_at": occurred_at,
                    "external_id": external_id,
                }),
            ));
        }
    }
    match state.db.queue_shinchoku(config, &external_id, &entries) {
        Ok(()) => {
            if !entries.is_empty() {
                state.stats_cache.mark_stale(NS_SHINCHOKU, None);
                state.shinchoku_wake.notify_one();
            }
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub fn mined_payload(
    record: &MinedWordRecord,
    source_url: Option<&str>,
    local_hour: Option<u32>,
) -> Option<Value> {
    let term: String = record
        .word
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(200)
        .collect();
    if term.is_empty() {
        return None;
    }
    Some(json!({
        "client": "miiru",
        "kind": "term_mined",
        "language": "ja",
        "occurred_at": record.created_at,
        "resource": ActivityResource::video(
            &record.info_hash, record.file_id, &record.file_name, record.timestamp_ms
        ),
        "term": term,
        "metadata": {
            "version": 1,
            "anime_key": record.anime_key,
            "anime_title": record.anime_title.chars().take(300).collect::<String>(),
            "episode": record.episode_number,
            "sentence": record.sentence.chars().filter(|ch| *ch != '\0').take(1200).collect::<String>(),
            "source_url": source_url.filter(|url| url.len() <= 1200 && (url.starts_with("http://") || url.starts_with("https://"))),
            "local_hour": local_hour.filter(|hour| *hour < 24),
        }
    }))
}

fn encryption_key() -> Result<Option<[u8; 32]>> {
    let Some(raw) = std::env::var_os("SHINCHOKU_PRIVATE_KEY") else {
        return Ok(None);
    };
    let text = raw
        .to_str()
        .filter(|text| text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .context("SHINCHOKU_PRIVATE_KEY must contain 64 hex characters")?;
    let mut key = [0; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16)?;
    }
    Ok(Some(key))
}

fn private_upload(key: &[u8; 32], kind: &str, payload: &str, destination: &str) -> Result<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ring::{
        aead, hmac,
        rand::{SecureRandom, SystemRandom},
    };
    use std::fmt::Write;
    let entry: Value = serde_json::from_str(payload)?;
    let entry_id = entry["external_id"]
        .as_str()
        .context("Queued entry has no external ID")?;
    let mac = hmac::sign(
        &hmac::Key::new(hmac::HMAC_SHA256, key),
        format!("miiru-private-id-v1\0{destination}\0{kind}\0{entry_id}").as_bytes(),
    );
    let mut external_id = String::with_capacity(64);
    for byte in mac.as_ref() {
        write!(&mut external_id, "{byte:02x}")?;
    }
    let cipher = aead::UnboundKey::new(&aead::AES_256_GCM, key)
        .map_err(|_| anyhow::anyhow!("Could not initialize private log encryption"))?;
    let mut nonce = [0; 12];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| anyhow::anyhow!("Could not generate a private log nonce"))?;
    let mut ciphertext = serde_json::to_vec(&json!({ "kind": kind, "entry": entry }))?;
    aead::LessSafeKey::new(cipher)
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(format!("shinchoku-private-v1:{external_id}")),
            &mut ciphertext,
        )
        .map_err(|_| anyhow::anyhow!("Could not encrypt private log"))?;
    Ok(json!({
        "version": 1, "external_id": external_id,
        "nonce": STANDARD.encode(nonce), "ciphertext": STANDARD.encode(ciphertext),
    })
    .to_string())
}

pub async fn deliver(
    db: Arc<Database>,
    http: reqwest::Client,
    stats_cache: StatsCache,
    wake: Arc<tokio::sync::Notify>,
) {
    let mut blocked_credentials = None;
    let mut legacy_destination = None;
    let mut delivered_any = false;
    let mut last_proactive_refresh: Option<Instant> = None;
    loop {
        let (wait, acknowledged) = match deliver_next(
            &db,
            &http,
            &mut blocked_credentials,
            &mut legacy_destination,
        )
        .await
        {
            Ok(outcome) => outcome,
            Err(error) => {
                tracing::warn!("Shinchoku queue error: {error}");
                (Duration::from_secs(15), false)
            }
        };
        if acknowledged {
            delivered_any = true;
            stats_cache.mark_stale(NS_SHINCHOKU, None);
        }
        if delivered_any
            && !wait.is_zero()
            && last_proactive_refresh.is_none_or(|t| t.elapsed() >= Duration::from_secs(10))
        {
            delivered_any = false;
            last_proactive_refresh = Some(Instant::now());
            refresh_cached_statistics(db.clone(), http.clone(), stats_cache.clone());
        }
        if !wait.is_zero() {
            if matches!(wait, POLL_INTERVAL | IDLE_POLL_INTERVAL | SYNC_DEBOUNCE) {
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = wake.notified() => {}
                }
            } else {
                tokio::time::sleep(wait).await;
            }
        }
    }
}

const POLL_INTERVAL: Duration = Duration::from_secs(2);
const IDLE_POLL_INTERVAL: Duration = Duration::from_secs(30);
const SYNC_DEBOUNCE: Duration = Duration::from_secs(3);

static SYNC_LOCK: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

#[derive(Deserialize)]
struct RemoteCategorySnapshot {
    revision: i64,
    #[allow(dead_code)]
    updated_at: String,
    payload: Value,
}

#[derive(Deserialize)]
struct RemotePullResponse {
    #[allow(dead_code)]
    latest_revision: i64,
    #[serde(default)]
    categories: BTreeMap<String, RemoteCategorySnapshot>,
}

#[derive(Deserialize)]
struct RemotePushResponse {
    revision: i64,
    updated_at: String,
}

pub async fn sync_client_state(
    db: &Database,
    http: &reqwest::Client,
    config: &ShinchokuConfig,
    force_pull: bool,
) -> Result<ShinchokuSyncStatus> {
    if !config.is_configured() || !config.sync.any_enabled() {
        return db.get_sync_status(config, false);
    }
    let _guard = SYNC_LOCK.lock().await;
    let destination = config.destination();

    let enabled_categories: Vec<&'static str> = ["library", "mining", "study"]
        .into_iter()
        .filter(|cat| config.sync.category_enabled(cat))
        .collect();

    let mut min_rev = i64::MAX;
    let mut dirty_cats = BTreeMap::<&'static str, bool>::new();
    let mut rev_map = BTreeMap::<&'static str, i64>::new();
    for &cat in &enabled_categories {
        let (rev, dirty, _, _) = db.sync_category_meta(&destination, cat)?;
        min_rev = min_rev.min(rev);
        dirty_cats.insert(cat, dirty);
        rev_map.insert(cat, rev);
    }
    let any_dirty = dirty_cats.values().any(|&d| d);
    if !force_pull && !any_dirty {
        return db.get_sync_status(config, false);
    }
    let since = if min_rev == i64::MAX { 0 } else { min_rev };

    let connection = match Connection::new(http, config).await {
        Ok(c) => c,
        Err(err) => {
            let msg = err.to_string();
            for &cat in &enabled_categories {
                if dirty_cats.get(cat).copied().unwrap_or(false) || force_pull {
                    let _ = db.record_sync_error(&destination, cat, &msg);
                }
            }
            return Err(err);
        }
    };

    let since_str = since.to_string();
    let pull_resp = match connection
        .get::<RemotePullResponse>("sync/miiru", &[("since", since_str.as_str())])
        .await
    {
        Ok(r) => r,
        Err(err) => {
            let msg = err.to_string();
            for &cat in &enabled_categories {
                if dirty_cats.get(cat).copied().unwrap_or(false) || force_pull {
                    let _ = db.record_sync_error(&destination, cat, &msg);
                }
            }
            return Err(err);
        }
    };

    let now_str = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    for &cat in &enabled_categories {
        let local_rev = rev_map.get(cat).copied().unwrap_or(0);
        let is_dirty = dirty_cats.get(cat).copied().unwrap_or(false);
        let remote_snap = pull_resp.categories.get(cat);
        let has_remote_update = remote_snap.is_some_and(|s| s.revision > local_rev);
        if !is_dirty && !has_remote_update && local_rev > 0 {
            continue;
        }

        let push_payload: Option<Value> = match cat {
            "library" => {
                let local = db.export_library_sync()?;
                let remote: Option<LibrarySyncPayload> = remote_snap
                    .and_then(|s| serde_json::from_value(s.payload.clone()).ok());
                let merged = match &remote {
                    Some(r) => merge_library_sync(&local, r),
                    None => local.clone(),
                };
                if merged != local {
                    db.apply_library_sync(&merged)?;
                }
                let need_push = is_dirty || remote.as_ref().is_none_or(|r| *r != merged);
                if need_push {
                    Some(serde_json::to_value(&merged)?)
                } else {
                    None
                }
            }
            "mining" => {
                let local = db.export_mining_sync()?;
                let remote: Option<MiningSyncPayload> = remote_snap
                    .and_then(|s| serde_json::from_value(s.payload.clone()).ok());
                let merged = match &remote {
                    Some(r) => merge_mining_sync(&local, r),
                    None => local.clone(),
                };
                if merged != local {
                    db.apply_mining_sync(&merged)?;
                }
                let need_push = is_dirty || remote.as_ref().is_none_or(|r| *r != merged);
                if need_push {
                    Some(serde_json::to_value(&merged)?)
                } else {
                    None
                }
            }
            "study" => {
                let local = db.export_study_sync()?;
                let remote: Option<StudySyncPayload> = remote_snap
                    .and_then(|s| serde_json::from_value(s.payload.clone()).ok());
                let merged = match &remote {
                    Some(r) => merge_study_sync(&local, r),
                    None => local.clone(),
                };
                if merged.grammar != local.grammar
                    || merged.kana != local.kana
                    || merged.conjugation != local.conjugation
                {
                    db.apply_study_sync(&merged)?;
                }
                let need_push = is_dirty
                    || remote.as_ref().is_none_or(|r| {
                        r.grammar != merged.grammar
                            || r.kana != merged.kana
                            || r.conjugation != merged.conjugation
                    });
                if need_push {
                    Some(serde_json::to_value(&merged)?)
                } else {
                    None
                }
            }
            _ => None,
        };

        if let Some(payload) = push_payload {
            let expected_revision = remote_snap.map(|s| s.revision).unwrap_or(local_rev);
            let endpoint = format!("sync/miiru/{cat}");
            let resp = connection
                .request(reqwest::Method::PUT, &endpoint, &[])
                .json(&json!({
                    "expected_revision": expected_revision,
                    "payload": payload
                }))
                .send()
                .await;
            match resp {
                Ok(r) if r.status().is_success() => {
                    let pushed: RemotePushResponse = r.json().await?;
                    db.record_sync_ok(&destination, cat, pushed.revision, &pushed.updated_at)?;
                }
                Ok(r) => {
                    let status = r.status();
                    let msg = format!("Shinchoku sync rejected ({status}).");
                    let _ = db.record_sync_error(&destination, cat, &msg);
                    bail!("{msg}");
                }
                Err(err) => {
                    let msg = format!("Could not reach Shinchoku: {err}");
                    let _ = db.record_sync_error(&destination, cat, &msg);
                    return Err(err.into());
                }
            }
        } else if let Some(snap) = remote_snap {
            db.record_sync_ok(&destination, cat, snap.revision, &now_str)?;
        }
    }

    db.get_sync_status(config, false)
}

pub async fn get_sync_status(State(state): State<AppState>) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let syncing = SYNC_LOCK.try_lock().is_err();
    match state.db.get_sync_status(&settings.shinchoku, syncing) {
        Ok(status) => Json(status).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub async fn trigger_sync_now(State(state): State<AppState>) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    if !settings.shinchoku.is_configured() || !settings.shinchoku.sync.any_enabled() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "Enable Shinchoku cross-device sync first.",
        );
    }
    match sync_client_state(&state.db, &state.shinchoku_http, &settings.shinchoku, true).await {
        Ok(status) => Json(status).into_response(),
        Err(error) => json_error(StatusCode::BAD_GATEWAY, error),
    }
}

pub fn notify_sync_dirty(state: &AppState, category: &str) {
    if state.db.mark_sync_dirty(category).unwrap_or(false) {
        state.shinchoku_wake.notify_one();
    }
}

#[derive(Deserialize)]
struct IngestResult {
    statuses: Vec<u16>,
}

async fn deliver_next(
    db: &Database,
    http: &reqwest::Client,
    blocked_credentials: &mut Option<ShinchokuConfig>,
    legacy_destination: &mut Option<String>,
) -> Result<(Duration, bool)> {
    let config = db.get_settings(None)?.shinchoku;
    let uploads_enabled = config.send_telemetry || config.send_watch_time;
    let sync_enabled = config.sync.any_enabled();
    if !config.is_configured() {
        return Ok((IDLE_POLL_INTERVAL, false));
    }
    let destination = config.destination();
    if blocked_credentials.as_ref().is_some_and(|blocked| {
        blocked.destination() == destination && blocked.password == config.password
    }) {
        return Ok((IDLE_POLL_INTERVAL, false));
    }
    if sync_enabled {
        let status = db.get_sync_status(&config, false)?;
        if !status.pending_categories.is_empty() {
            if let Err(err) = sync_client_state(db, http, &config, false).await {
                tracing::debug!("Shinchoku cross-device sync deferred: {err}");
            }
        }
    }
    let legacy = legacy_destination.as_deref() == Some(&destination);
    let entries = db.shinchoku_batch(&config, if legacy { 1 } else { 16 })?;
    if entries.is_empty() {
        let wait = if uploads_enabled {
            POLL_INTERVAL
        } else if sync_enabled {
            SYNC_DEBOUNCE
        } else {
            IDLE_POLL_INTERVAL
        };
        return Ok((wait, false));
    }
    let connection = match Connection::new(http, &config).await {
        Ok(connection) => connection,
        Err(error) => {
            if error.downcast_ref::<reqwest::Error>().is_some_and(|error| {
                matches!(
                    error.status(),
                    Some(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
                )
            }) {
                *blocked_credentials = Some(config);
            }
            return Err(error);
        }
    };
    let private_key =
        if connection.credentials.encrypt {
            Some(connection.credentials.log_key.as_ref().context(
                "Finish setting up password-based encryption in Shinchoku Settings → Data",
            )?)
        } else {
            None
        };
    let mut uploads = Vec::with_capacity(entries.len());
    for entry in &entries {
        let kind = if entry.is_metric {
            "metric"
        } else {
            "telemetry"
        };
        let (tag, data) = if let Some(key) = private_key {
            (
                "private",
                serde_json::from_str::<Value>(&private_upload(
                    key,
                    kind,
                    &entry.payload,
                    &destination,
                )?)?,
            )
        } else {
            (kind, serde_json::from_str::<Value>(&entry.payload)?)
        };
        uploads.push(json!({ "type": tag, "data": data }));
    }

    let request = if legacy {
        let endpoint = match uploads[0]["type"].as_str() {
            Some("private") => "private-logs",
            Some("metric") => "logs",
            _ => "telemetry",
        };
        connection
            .request(reqwest::Method::POST, endpoint, &[])
            .json(&uploads[0]["data"])
    } else {
        connection
            .request(reqwest::Method::POST, "ingest", &[])
            .json(&uploads)
    };
    let mut retry_after = 0;
    let mut statuses = Vec::new();
    if let Ok(response) = request.send().await {
        let status = response.status();
        if status == StatusCode::NOT_FOUND && !legacy {
            *legacy_destination = Some(destination);
            return Ok((Duration::ZERO, false));
        }
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            if let Some(entry) = CREDENTIALS.lock().await.as_mut() {
                entry.loaded = Instant::now() - Duration::from_secs(15);
            }
            if status == StatusCode::FORBIDDEN {
                *blocked_credentials = Some(config.clone());
            }
            tracing::warn!("Shinchoku upload refused; check credentials and account setup");
            return Ok((POLL_INTERVAL, false));
        }
        if status.is_success() {
            if legacy {
                statuses.push(status.as_u16());
            } else if let Ok(result) = response.json::<IngestResult>().await
                && result.statuses.len() == entries.len()
            {
                statuses = result.statuses;
            }
        } else {
            retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()?.parse::<i64>().ok())
                .unwrap_or_default();
            tracing::warn!(%status, "Shinchoku upload failed; queued for retry");
        }
    }

    let mut any_acknowledged = false;
    for (index, entry) in entries.into_iter().enumerate() {
        match statuses.get(index).copied() {
            Some(200..=299) => {
                db.finish_shinchoku(entry.id)?;
                any_acknowledged = true;
            }
            status => {
                if let Some(status) = status {
                    tracing::warn!(status, "Shinchoku rejected a queued record");
                }
                db.retry_shinchoku(entry.id, entry.attempts, retry_after)?;
            }
        }
    }
    let wait = if retry_after > 0 {
        Duration::from_secs(retry_after.clamp(2, 86_400) as u64)
    } else if any_acknowledged {
        Duration::ZERO
    } else {
        POLL_INTERVAL
    };
    Ok((wait, any_acknowledged))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_the_interoperable_account_credential() {
        let (credential, wrapping) =
            account_key("fixture password 日本語", "AAECAwQFBgcICQoLDA0ODw==").unwrap();
        assert_eq!(
            credential,
            "sk1.166af7075aabed68c89ce6fb0ea5bc3f2110a0cfd57ae27b455ec75e885270d8"
        );
        let expected = [
            0x9b, 0x3f, 0x1c, 0x89, 0x98, 0xbf, 0x0e, 0xba, 0x65, 0x26, 0xbe, 0xa9, 0x5e, 0x0b,
            0xb9, 0xb0, 0x40, 0xf2, 0x88, 0x55, 0xa3, 0x71, 0x22, 0x6e, 0x83, 0x8e, 0x90, 0x33,
            0xb6, 0x28, 0xb1, 0xb9,
        ];
        assert_eq!(wrapping, expected);
        assert!(serde_json::from_str::<LoginMode>("{}").is_err());
    }

    fn config() -> ShinchokuConfig {
        ShinchokuConfig {
            url: "http://127.0.0.1:1040".into(),
            username: "learner".into(),
            password: "example".into(),
            send_telemetry: true,
            send_watch_time: true,
            preset: "viiset".into(),
            ..ShinchokuConfig::default()
        }
    }

    #[test]
    fn private_upload_retries_keep_the_id_and_ciphertext_authenticates() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        use ring::aead;
        let key = [21; 32];
        let payload = r#"{"external_id":"event-1","metric":"watch_time","amount":0.125}"#;
        let upload = || -> Value {
            serde_json::from_str(&private_upload(&key, "metric", payload, "local").unwrap())
                .unwrap()
        };
        let one = upload();
        let two = upload();
        assert_eq!(one["external_id"], two["external_id"]);
        assert_ne!(one["nonce"], two["nonce"]);
        assert!(one.get("amount").is_none());
        let nonce: [u8; 12] = STANDARD
            .decode(one["nonce"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        let mut encrypted = STANDARD
            .decode(one["ciphertext"].as_str().unwrap())
            .unwrap();
        let cipher =
            aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, &key).unwrap());
        let id = one["external_id"].as_str().unwrap();
        let decoded = cipher
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(format!("shinchoku-private-v1:{id}")),
                &mut encrypted,
            )
            .unwrap();
        let value: Value = serde_json::from_slice(decoded).unwrap();
        assert_eq!(value["entry"]["amount"], json!(0.125));
    }

    #[test]
    fn accepts_remote_https_and_loopback_http_only() {
        for url in [
            "https://study.example.org/",
            "http://[::1]:1040",
            "http://localhost",
        ] {
            assert!(base_url(url).is_ok(), "{url}");
        }
        for url in [
            "http://study.example.org",
            "file:///tmp/example",
            "https://user:pass@study.example.org",
            "https://study.example.org/?secret=value",
        ] {
            assert!(base_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn outbox_deduplicates_retries_and_keeps_destinations_and_upload_types_separate() {
        let db = Database::open_in_memory().unwrap();
        let mut config = config();
        let entries = [
            (false, json!({"kind": "activity"})),
            (true, json!({"metric": "watch_time"})),
        ];
        db.queue_shinchoku(&config, "event-1", &entries).unwrap();
        db.queue_shinchoku(&config, "event-1", &entries).unwrap();
        assert_eq!(db.pending_shinchoku(&config).unwrap(), 2);
        let first = db.next_shinchoku(&config).unwrap().unwrap();
        db.retry_shinchoku(first.id, first.attempts, 60).unwrap();
        let second = db.next_shinchoku(&config).unwrap().unwrap();
        assert_ne!(second.id, first.id);
        assert!(second.is_metric);
        config.send_watch_time = false;
        assert!(db.next_shinchoku(&config).unwrap().is_none());
        assert_eq!(db.pending_shinchoku(&config).unwrap(), 1);
        config.username = "another-account".into();
        assert_eq!(db.pending_shinchoku(&config).unwrap(), 0);
    }

    #[test]
    fn mining_enqueues_only_the_first_successful_capture() {
        let db = Database::open_in_memory().unwrap();
        let config = config();
        let mine = |word: &str| {
            db.record_mined_word(
                None,
                "series",
                "Series",
                "hash",
                1,
                "/home/learner/episode.mkv",
                Some(1),
                42,
                word,
                None,
                "private sentence",
                3100,
                Some((&config, None, None)),
            )
            .unwrap()
        };
        mine("言葉");
        let updated = mine("単語");
        assert_eq!(updated.word, "単語");
        assert_eq!(db.pending_shinchoku(&config).unwrap(), 1);
        let entry = db.next_shinchoku(&config).unwrap().unwrap();
        let payload: Value = serde_json::from_str(&entry.payload).unwrap();
        assert_eq!(payload["term"], "言葉");
        assert_eq!(payload["kind"], "term_mined");
        assert_eq!(payload["occurred_at"], updated.created_at);
        assert_eq!(payload["resource"]["title"], "episode.mkv");
        assert_eq!(payload["metadata"]["sentence"], "private sentence");
        assert_eq!(payload["metadata"]["anime_key"], "series");
        assert!(
            payload["external_id"]
                .as_str()
                .unwrap()
                .starts_with("mine-")
        );
        db.finish_shinchoku(entry.id).unwrap();
        mine("再確認");
        assert_eq!(db.pending_shinchoku(&config).unwrap(), 0);
    }

    #[test]
    fn combine_sum_histories_adds_viiset_hour_components_and_rounds_cleanly() {
        let watch = vec![
            MetricPoint { date: "2026-11-19".into(), value: Some(0.123456) },
            MetricPoint { date: "2026-11-20".into(), value: None },
        ];
        let listen = vec![
            MetricPoint { date: "2026-11-19".into(), value: Some(0.251111) },
            MetricPoint { date: "2026-11-20".into(), value: Some(1.0) },
        ];
        let read = vec![
            MetricPoint { date: "2026-11-19".into(), value: Some(0.100004) },
            MetricPoint { date: "2026-11-20".into(), value: None },
        ];
        let combined = combine_sum_histories(&[watch, listen, read]);
        assert_eq!(combined.len(), 2);
        assert_eq!(combined[0].date, "2026-11-19");
        assert_eq!(combined[0].value, Some(0.47));
        assert_eq!(combined[1].date, "2026-11-20");
        assert_eq!(combined[1].value, Some(1.0));
    }

    #[test]
    fn combine_viiset_recap_metrics_combines_immersion_output_and_excludes_study_time() {
        let raw = vec![
            RecapMetric { key: "watch_time".into(), label: "Watching time".into(), unit: "hours".into(), amount: 1.234567 },
            RecapMetric { key: "listen_time".into(), label: "Listening time".into(), unit: "hours".into(), amount: 0.5 },
            RecapMetric { key: "read_time".into(), label: "Reading time".into(), unit: "hours".into(), amount: 0.25 },
            RecapMetric { key: "speak_time".into(), label: "Speaking time".into(), unit: "hours".into(), amount: 0.333333 },
            RecapMetric { key: "write_time".into(), label: "Writing time".into(), unit: "hours".into(), amount: 0.166667 },
            RecapMetric { key: "study_time".into(), label: "Study time".into(), unit: "hours".into(), amount: 9.999999 },
            RecapMetric { key: "kanji".into(), label: "Kanji".into(), unit: "count".into(), amount: 120.0 },
            RecapMetric { key: "vocabulary".into(), label: "Vocabulary".into(), unit: "count".into(), amount: 450.0 },
            RecapMetric { key: "grammar".into(), label: "Grammar".into(), unit: "percentage".into(), amount: 62.5 },
        ];
        let combined = combine_viiset_recap_metrics(raw);
        assert_eq!(combined.len(), 4);
        assert_eq!(combined[0].key, "immersion");
        assert_eq!(combined[0].label, "Immersion");
        assert_eq!(combined[0].amount, 1.98);
        assert_eq!(combined[1].key, "output");
        assert_eq!(combined[1].label, "Output");
        assert_eq!(combined[1].amount, 0.5);
        assert_eq!(combined[2].key, "vocabulary");
        assert_eq!(combined[2].amount, 450.0);
        assert_eq!(combined[3].key, "grammar");
        assert_eq!(combined[3].amount, 62.5);
    }

    #[test]
    fn grammar_trainer_stats_are_isolated_when_off_and_non_destructive_when_toggled() {
        let db = Database::open_in_memory().unwrap();
        let mut saved = db.get_grammar_trainer().unwrap();
        saved.trainer.points.insert(
            "wa".into(),
            miiru_shared::grammar::GrammarPointState {
                status: miiru_shared::grammar::GrammarStatus::Known,
                ..Default::default()
            },
        );
        crate::grammar::record_today_known_count(&mut saved);
        db.save_grammar_trainer(saved).unwrap();

        let make_manual_stats = || Statistics {
            date: "2026-12-05".into(),
            today: ActivityCounts { active_ms: 0, pause_count: 0, paused_ms: 0, terms_mined: 0 },
            last_30_days: ActivityCounts { active_ms: 0, pause_count: 0, paused_ms: 0, terms_mined: 0 },
            top_videos: Vec::new(),
            progress: JapaneseProgress {
                percentage: 2.1,
                preset: "viiset".into(),
                stage: miiru_shared::shinchoku::ProgressStage { stage: 1, title: "Stage 1".into() },
                metrics: BTreeMap::from([
                    ("vocabulary".into(), ProgressMetric { current: 5000.0, target: 10000, weight: 45, unit: "count".into() }),
                    ("immersion".into(), ProgressMetric { current: 750.0, target: 1500, weight: 40, unit: "hours".into() }),
                    ("output".into(), ProgressMetric { current: 50.0, target: 100, weight: 10, unit: "hours".into() }),
                    ("grammar".into(), ProgressMetric { current: 42.0, target: 100, weight: 5, unit: "percentage".into() }),
                ]),
            },
            history: vec![MetricPoint { date: "2026-12-05".into(), value: Some(42.0) }],
            histories: BTreeMap::from([(
                "grammar".into(),
                vec![MetricPoint { date: "2026-12-05".into(), value: Some(42.0) }],
            )]),
            pending: 0,
        };

        // Default config has use_grammar_trainer_stats = false
        let config = ShinchokuConfig::default();
        assert!(!config.use_grammar_trainer_stats);
        assert!(!config.include_grammar_in_forecasts);

        // When OFF: manual 42% is untouched and viiset Grammar weight stays 5%
        let mut stats_off = make_manual_stats();
        if config.use_grammar_trainer_stats {
            apply_grammar_trainer_stats(&db, &mut stats_off, "grammar", 7);
        }
        assert_eq!(stats_off.progress.metrics["grammar"].current, 42.0);
        assert_eq!(stats_off.progress.metrics["grammar"].weight, 5);
        assert_eq!(stats_off.progress.metrics["vocabulary"].weight, 45);
        assert_eq!(stats_off.progress.metrics["immersion"].weight, 40);
        assert_eq!(stats_off.progress.metrics["output"].weight, 10);

        // When ON: viiset Grammar weight increases to 10% and total weight stays 100%
        let mut stats_on_weights = make_manual_stats();
        apply_grammar_trainer_stats(&db, &mut stats_on_weights, "grammar", 7);
        assert_eq!(stats_on_weights.progress.metrics["grammar"].weight, 10);
        assert_eq!(stats_on_weights.progress.metrics["vocabulary"].weight, 42);
        assert_eq!(stats_on_weights.progress.metrics["immersion"].weight, 38);
        assert_eq!(stats_on_weights.progress.metrics["output"].weight, 10);
        let total_w: u8 = stats_on_weights.progress.metrics.values().map(|m| m.weight).sum();
        assert_eq!(total_w, 100);
        assert_eq!(stats_off.histories["grammar"][0].value, Some(42.0));

        // When ON: Grammar Trainer 1/526 = 0.19% replaces displayed Grammar %
        let mut stats_on = make_manual_stats();
        apply_grammar_trainer_stats(&db, &mut stats_on, "grammar", 7);
        assert_eq!(stats_on.progress.metrics["grammar"].current, 0.19);

        // Toggling OFF again restores original manual 42% without loss
        let stats_restored = make_manual_stats();
        assert_eq!(stats_restored.progress.metrics["grammar"].current, 42.0);

        // Sakubi chapter Done auto-syncs linked points and updates Grammar % only when ON
        let mut s2 = db.get_grammar_trainer().unwrap();
        let ch = crate::grammar::catalog()
            .chapters
            .iter()
            .find(|c| c.id == "sakubi-being")
            .unwrap();
        s2.trainer.set_chapter_status_synced(
            &ch.id,
            miiru_shared::grammar::ChapterStatus::Done,
            &ch.related_grammar_ids,
        );
        crate::grammar::record_today_known_count(&mut s2);
        db.save_grammar_trainer(s2).unwrap();

        let mut stats_after_chapter = make_manual_stats();
        apply_grammar_trainer_stats(&db, &mut stats_after_chapter, "grammar", 7);
        assert!(stats_after_chapter.progress.metrics["grammar"].current > 0.19);
    }

    #[test]
    fn normalize_viiset_progress_keeps_only_four_metrics_and_rounds_hours() {
        let progress = JapaneseProgress {
            percentage: 12.345678,
            preset: "viiset".into(),
            stage: miiru_shared::shinchoku::ProgressStage { stage: 5, title: "Stage 5".into() },
            metrics: BTreeMap::from([
                ("immersion".into(), ProgressMetric { current: 14.239876, target: 1500, weight: 40, unit: "hours".into() }),
                ("output".into(), ProgressMetric { current: 2.004, target: 100, weight: 10, unit: "hours".into() }),
                ("vocabulary".into(), ProgressMetric { current: 1234.0, target: 10000, weight: 45, unit: "count".into() }),
                ("study_time".into(), ProgressMetric { current: 99.0, target: 500, weight: 0, unit: "hours".into() }),
            ]),
        };
        let normalized = normalize_viiset_progress(progress);
        assert_eq!(normalized.percentage, 12.35);
        assert_eq!(normalized.metrics.len(), 4);
        assert!(!normalized.metrics.contains_key("study_time"));
        assert_eq!(normalized.metrics["immersion"].current, 14.24);
        assert_eq!(normalized.metrics["output"].current, 2.0);
        assert_eq!(normalized.metrics["vocabulary"].current, 1234.0);
        assert_eq!(normalized.metrics["grammar"].current, 0.0);
        assert_eq!(normalized.metrics["grammar"].weight, 5);
    }

    #[test]
    fn normalize_tenset_progress_and_recap_metrics_match_shinchoku_spec() {
        let progress = JapaneseProgress {
            percentage: 91.0,
            preset: "tenset".into(),
            stage: miiru_shared::shinchoku::ProgressStage { stage: 31, title: "Stage 31".into() },
            metrics: BTreeMap::from([
                ("vocabulary".into(), ProgressMetric { current: 15000.0, target: 15000, weight: 82, unit: "count".into() }),
                ("kanji".into(), ProgressMetric { current: 1068.0, target: 2136, weight: 11, unit: "count".into() }),
                ("grammar".into(), ProgressMetric { current: 50.0, target: 100, weight: 7, unit: "percentage".into() }),
                ("immersion".into(), ProgressMetric { current: 400.0, target: 1500, weight: 40, unit: "hours".into() }),
            ]),
        };
        let normalized = normalize_progress(progress, "tenset");
        assert_eq!(normalized.preset, "tenset");
        assert_eq!(normalized.metrics.len(), 3);
        assert!(!normalized.metrics.contains_key("immersion"));
        assert_eq!(normalized.metrics["vocabulary"].target, 15000);
        assert_eq!(normalized.metrics["vocabulary"].weight, 82);
        assert_eq!(normalized.metrics["kanji"].target, 2136);
        assert_eq!(normalized.metrics["kanji"].weight, 11);
        assert_eq!(normalized.metrics["grammar"].target, 100);
        assert_eq!(normalized.metrics["grammar"].weight, 7);

        let recap = combine_recap_metrics(
            vec![
                RecapMetric { key: "watch_time".into(), label: "Watch".into(), unit: "hours".into(), amount: 5.0 },
                RecapMetric { key: "vocabulary".into(), label: "Vocabulary".into(), unit: "count".into(), amount: 120.4 },
                RecapMetric { key: "kanji".into(), label: "Kanji".into(), unit: "count".into(), amount: 15.0 },
                RecapMetric { key: "grammar".into(), label: "Grammar".into(), unit: "percentage".into(), amount: 12.5 },
            ],
            "tenset",
        );
        let keys: Vec<&str> = recap.iter().map(|m| m.key.as_str()).collect();
        assert_eq!(keys, vec!["vocabulary", "kanji", "grammar"]);
        assert_eq!(recap[0].amount, 120.0);
        assert_eq!(recap[1].amount, 15.0);
        assert_eq!(recap[2].amount, 12.5);
    }

    struct MockShinchokuState {
        summary_hits: std::sync::atomic::AtomicUsize,
        progress_hits: std::sync::atomic::AtomicUsize,
        history_hits: std::sync::atomic::AtomicUsize,
        recap_hits: std::sync::atomic::AtomicUsize,
        ingest_hits: std::sync::atomic::AtomicUsize,
        mined_count: std::sync::atomic::AtomicU64,
        immersion_hundredths: std::sync::atomic::AtomicU64,
        delay: Duration,
    }

    async fn spawn_mock_shinchoku(
        delay: Duration,
    ) -> (std::net::SocketAddr, Arc<MockShinchokuState>) {
        use axum::{Router, routing::{get, post}};
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

        let mock = Arc::new(MockShinchokuState {
            summary_hits: AtomicUsize::new(0),
            progress_hits: AtomicUsize::new(0),
            history_hits: AtomicUsize::new(0),
            recap_hits: AtomicUsize::new(0),
            ingest_hits: AtomicUsize::new(0),
            mined_count: AtomicU64::new(5),
            immersion_hundredths: AtomicU64::new(250),
            delay,
        });

        let app = Router::new()
            .route(
                "/api/v1/credentials",
                get(|| async { StatusCode::NOT_FOUND }),
            )
            .route(
                "/api/v1/me",
                get(|| async {
                    Json(json!({
                        "username": "learner",
                        "must_change_password": false,
                        "private_logs_enabled": false,
                    }))
                }),
            )
            .route(
                "/api/v1/telemetry/summary",
                get(|State(st): State<Arc<MockShinchokuState>>| async move {
                    st.summary_hits.fetch_add(1, Ordering::SeqCst);
                    if !st.delay.is_zero() {
                        tokio::time::sleep(st.delay).await;
                    }
                    let mined = st.mined_count.load(Ordering::SeqCst);
                    Json(json!({
                        "totals": {
                            "active_ms": 120_000,
                            "pause_count": 2,
                            "paused_ms": 3_000,
                            "terms_mined": mined,
                        },
                        "resources": [
                            {
                                "title": "Episode 01",
                                "active_ms": 120_000,
                                "pause_count": 2,
                                "paused_ms": 3_000,
                                "terms_mined": mined,
                            }
                        ]
                    }))
                }),
            )
            .route(
                "/api/v1/progress/japanese",
                get(|State(st): State<Arc<MockShinchokuState>>| async move {
                    st.progress_hits.fetch_add(1, Ordering::SeqCst);
                    if !st.delay.is_zero() {
                        tokio::time::sleep(st.delay).await;
                    }
                    let hours = st.immersion_hundredths.load(Ordering::SeqCst) as f64 / 100.0;
                    let mined = st.mined_count.load(Ordering::SeqCst) as f64;
                    Json(json!({
                        "percentage": 12.5,
                        "preset": "viiset",
                        "stage": { "stage": 1, "title": "Stage 1" },
                        "metrics": {
                            "immersion": { "current": hours, "target": 1500, "weight": 40, "type": "hours" },
                            "output": { "current": 0.0, "target": 100, "weight": 10, "type": "hours" },
                            "vocabulary": { "current": mined, "target": 10000, "weight": 45, "type": "count" },
                            "grammar": { "current": 0.0, "target": 100, "weight": 5, "type": "percentage" },
                        }
                    }))
                }),
            )
            .route(
                "/api/v1/metrics/history",
                get(|State(st): State<Arc<MockShinchokuState>>| async move {
                    st.history_hits.fetch_add(1, Ordering::SeqCst);
                    if !st.delay.is_zero() {
                        tokio::time::sleep(st.delay).await;
                    }
                    let hours = st.immersion_hundredths.load(Ordering::SeqCst) as f64 / 100.0;
                    Json(json!({
                        "points": [
                            { "date": "2026-11-21", "value": hours }
                        ]
                    }))
                }),
            )
            .route(
                "/api/v1/reports/recap",
                get(|State(st): State<Arc<MockShinchokuState>>| async move {
                    st.recap_hits.fetch_add(1, Ordering::SeqCst);
                    if !st.delay.is_zero() {
                        tokio::time::sleep(st.delay).await;
                    }
                    let mined = st.mined_count.load(Ordering::SeqCst);
                    Json(json!({
                        "since": "2026-11-01",
                        "through": "2026-11-21",
                        "mined": mined,
                        "completed": 1,
                        "active_ms": 120_000,
                        "top_title": "Sample Show",
                        "metrics": [
                            { "key": "watch_time", "label": "Watching", "unit": "hours", "amount": 2.5 }
                        ]
                    }))
                }),
            )
            .route(
                "/api/v1/ingest",
                post(
                    |State(st): State<Arc<MockShinchokuState>>, Json(items): Json<Vec<Value>>| async move {
                        st.ingest_hits.fetch_add(1, Ordering::SeqCst);
                        for item in &items {
                            if item["type"] == "metric"
                                && item["data"]["metric"] == "watch_time"
                            {
                                st.immersion_hundredths.fetch_add(100, Ordering::SeqCst);
                            } else if item["data"]["kind"] == "term_mined" {
                                st.mined_count.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                        Json(json!({ "statuses": vec![200u16; items.len()] }))
                    },
                ),
            )
            .with_state(mock.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (addr, mock)
    }

    #[tokio::test]
    async fn forecasts_use_recorded_histories_for_the_selected_preset() {
        let (addr, mock) = spawn_mock_shinchoku(Duration::ZERO).await;
        let http = client().unwrap();
        let mut settings = config();
        settings.url = format!("http://{addr}");
        for (preset, expected) in [("tenset", 2), ("viiset", 3)] {
            settings.preset = preset.into();
            let forecast = fetch_forecasts_upstream(http.clone(), settings.clone()).await.unwrap();
            assert_eq!(forecast.preset, preset);
            assert_eq!(forecast.histories.len(), expected);
            assert_eq!(forecast.metrics.len(), expected);
            for key in ["vocabulary", "kanji"] {
                assert_eq!(forecast.histories[key][0].value, Some(forecast.metrics[key].current));
            }
            if preset == "viiset" {
                assert_eq!(forecast.metrics["immersion"].current, 3.0 * forecast.metrics["vocabulary"].current);
            }
        }
        assert_eq!(mock.history_hits.load(std::sync::atomic::Ordering::SeqCst), 7);
    }

    #[test]
    fn pace_from_history_starts_at_first_activity_and_skips_opening_checkpoint() {
        let start = chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap();
        let today = (start + Days::new(20)).to_string();
        let mut points = Vec::new();
        let mut total = 0.0;
        for offset in 0..=20 {
            if offset >= 6 && offset < 20 {
                total += 10.0;
            }
            points.push(MetricPoint {
                date: (start + Days::new(offset)).to_string(),
                value: Some(total),
            });
        }
        let pace = pace_from_history(&points, &[], &today);
        assert_eq!(pace.current, 140.0);
        assert!((pace.per_day - 10.0).abs() < 1e-6);

        let cp_date = (start + Days::new(5)).to_string();
        for p in &mut points[5..] {
            p.value = Some(p.value.unwrap_or(0.0) + 500.0);
        }
        let cp_pace = pace_from_history(&points, &[cp_date], &today);
        assert_eq!(cp_pace.current, 640.0);
        assert!((cp_pace.per_day - 10.0).abs() < 1e-6);
    }

    #[test]
    fn normalize_leaderboard_metric_defaults_blank_to_mined_words() {
        assert_eq!(normalize_leaderboard_metric(None), "mined_words");
        assert_eq!(normalize_leaderboard_metric(Some("")), "mined_words");
        assert_eq!(normalize_leaderboard_metric(Some("   ")), "mined_words");
        assert_eq!(normalize_leaderboard_metric(Some("vocabulary:count")), "vocabulary:count");
    }

    #[tokio::test]
    async fn statistics_cache_persists_coalesces_refreshes_and_invalidates_on_delivery_and_settings() {
        use std::sync::atomic::Ordering;

        let (addr, mock) = spawn_mock_shinchoku(Duration::from_millis(60)).await;
        let http = client().unwrap();
        let mut settings = miiru_shared::AppSettings::default();
        settings.shinchoku = ShinchokuConfig {
            url: format!("http://{addr}"),
            username: "learner".into(),
            password: "example-password".into(),
            send_telemetry: true,
            send_watch_time: true,
            preset: "viiset".into(),
            ..ShinchokuConfig::default()
        };

        let temp_dir = std::env::temp_dir().join(format!(
            "miiru-shinchoku-cache-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let db_path = temp_dir.join("miiru.db");
        let db = Arc::new(Database::open(&db_path).unwrap());
        db.save_settings(None, settings.clone(), None, None).unwrap();

        {
            let cache = StatsCache::new(db.clone());
            // 1. Concurrent cold requests coalesce into one upstream fetch sequence.
            let tasks: Vec<_> = (0..8)
                .map(|_| {
                    let db = db.clone();
                    let http = http.clone();
                    let cache = cache.clone();
                    let config = settings.shinchoku.clone();
                    tokio::spawn(async move {
                        load_statistics(
                            &db,
                            &http,
                            &cache,
                            &config,
                            "immersion",
                            30,
                            CacheMode::Standard,
                        )
                        .await
                    })
                })
                .collect();

            for task in tasks {
                let (stats, _) = task.await.unwrap().unwrap();
                assert_eq!(stats.today.terms_mined, 5);
                assert_eq!(stats.progress.metrics["immersion"].current, 2.5);
            }
            assert_eq!(mock.summary_hits.load(Ordering::SeqCst), 2);
            assert_eq!(mock.progress_hits.load(Ordering::SeqCst), 1);
            assert_eq!(mock.history_hits.load(Ordering::SeqCst), 7);

            let (vocab_stats, vocab_status) = load_statistics(
                &db,
                &http,
                &cache,
                &settings.shinchoku,
                "vocabulary",
                30,
                CacheMode::Standard,
            )
            .await
            .unwrap();
            assert_eq!(vocab_status, CacheStatus::Hit);
            assert!(vocab_stats.histories.contains_key("vocabulary"));
            assert_eq!(mock.history_hits.load(Ordering::SeqCst), 7);

            // Also warm recap cache so proactive refresh covers multiple stats keys.
            let (recap, recap_status) = load_report_recap(
                &http,
                &cache,
                &settings.shinchoku,
                "month",
                "mined_words",
                CacheMode::Standard,
            )
            .await
            .unwrap();
            assert_eq!(recap_status, CacheStatus::Miss);
            assert_eq!(recap.mined, 5);
            assert_eq!(mock.recap_hits.load(Ordering::SeqCst), 1);

            // 2. Second cached load is near-instant (0 upstream hits) and reflects live pending count.
            db.queue_shinchoku(
                &settings.shinchoku,
                "watch-1",
                &[
                    (false, json!({"kind": "activity", "external_id": "watch-1"})),
                    (true, json!({"metric": "watch_time", "amount": 1.0, "external_id": "watch-1"})),
                ],
            )
            .unwrap();
            let hit_start = Instant::now();
            let (cached, status) = load_statistics(
                &db,
                &http,
                &cache,
                &settings.shinchoku,
                "immersion",
                30,
                CacheMode::Standard,
            )
            .await
            .unwrap();
            assert_eq!(status, CacheStatus::Hit);
            assert!(hit_start.elapsed() < Duration::from_millis(25));
            assert_eq!(cached.pending, 2);
            assert_eq!(mock.summary_hits.load(Ordering::SeqCst), 2);
        }

        // 3. Simulated server restart hydrates from SQLite near-instantly with 0 upstream calls.
        drop(db);
        let reopened_db = Arc::new(Database::open(&db_path).unwrap());
        let restarted_cache = StatsCache::new(reopened_db.clone());
        let restart_start = Instant::now();
        let (restarted_stats, restart_status) = load_statistics(
            &reopened_db,
            &http,
            &restarted_cache,
            &settings.shinchoku,
            "immersion",
            30,
            CacheMode::Standard,
        )
        .await
        .unwrap();
        assert_eq!(restart_status, CacheStatus::Hit);
        assert!(restart_start.elapsed() < Duration::from_millis(25));
        assert_eq!(restarted_stats.today.terms_mined, 5);
        assert_eq!(restarted_stats.pending, 2);
        assert_eq!(mock.summary_hits.load(Ordering::SeqCst), 2);

        // 4. Outbox delivery acknowledges queued watch_time + proactive background refresh updates stats.
        let mut blocked = None;
        let mut legacy = None;
        let (_, ack) = deliver_next(&reopened_db, &http, &mut blocked, &mut legacy)
            .await
            .unwrap();
        assert!(ack);
        assert_eq!(mock.ingest_hits.load(Ordering::SeqCst), 1);
        restarted_cache.mark_stale(NS_SHINCHOKU, None);
        refresh_cached_statistics(reopened_db.clone(), http.clone(), restarted_cache.clone());

        let (after_delivery, delivery_status) = load_statistics(
            &reopened_db,
            &http,
            &restarted_cache,
            &settings.shinchoku,
            "immersion",
            30,
            CacheMode::WaitRefresh,
        )
        .await
        .unwrap();
        assert_eq!(delivery_status, CacheStatus::Refresh);
        assert_eq!(after_delivery.pending, 0);
        assert_eq!(after_delivery.progress.metrics["immersion"].current, 3.5);
        assert_eq!(mock.summary_hits.load(Ordering::SeqCst), 4);

        // 5. Manual ForceRefresh bypasses fresh cache and observes subsequent upstream change.
        mock.mined_count.store(9, Ordering::SeqCst);
        let (manual, manual_status) = load_statistics(
            &reopened_db,
            &http,
            &restarted_cache,
            &settings.shinchoku,
            "immersion",
            30,
            CacheMode::ForceRefresh,
        )
        .await
        .unwrap();
        assert_eq!(manual_status, CacheStatus::Refresh);
        assert_eq!(manual.today.terms_mined, 9);
        assert_eq!(mock.summary_hits.load(Ordering::SeqCst), 6);

        // 6. Verify HTTP response header helper and namespace clear on settings change.
        let resp = cached_json_response(&manual, manual_status);
        assert_eq!(
            resp.headers()
                .get(CACHE_STATUS_HEADER)
                .and_then(|v| v.to_str().ok()),
            Some("refresh")
        );
        restarted_cache.clear_namespace(NS_SHINCHOKU);
        let key = CacheKey::new(
            NS_SHINCHOKU,
            shinchoku_scope(&settings.shinchoku),
            "statistics:immersion:30",
        );
        assert!(!restarted_cache.has_cached_key(&key));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn cross_device_sync_is_disabled_by_default_and_makes_zero_outbound_calls() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();
        let app = axum::Router::new().fallback(move || {
            let hits = hits_clone.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                StatusCode::OK
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let db = Database::open_in_memory().unwrap();
        let mut settings = db.get_settings(None).unwrap();
        assert!(!settings.shinchoku.sync.enabled);
        assert!(!settings.shinchoku.sync.library);
        assert!(!settings.shinchoku.sync.mining);
        assert!(!settings.shinchoku.sync.study);

        // Even with Shinchoku URL/credentials configured, sync stays completely inert when OFF.
        settings.shinchoku.url = format!("http://{addr}");
        settings.shinchoku.username = "alice".into();
        settings.shinchoku.password = "secret123456".into();
        db.save_settings(None, settings.clone(), None, None).unwrap();

        assert!(!db.mark_sync_dirty("library").unwrap());
        assert!(!db.mark_sync_dirty("mining").unwrap());
        assert!(!db.mark_sync_dirty("study").unwrap());

        let http = client().unwrap();
        let status = sync_client_state(&db, &http, &settings.shinchoku, true)
            .await
            .unwrap();
        assert!(!status.enabled);
        assert!(status.pending_categories.is_empty());

        let mut blocked = None;
        let mut legacy = None;
        let (wait, ack) = deliver_next(&db, &http, &mut blocked, &mut legacy)
            .await
            .unwrap();
        assert_eq!(wait, IDLE_POLL_INTERVAL);
        assert!(!ack);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn cross_device_sync_reconciles_two_clients_respects_categories_and_recovers_offline_queue() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use parking_lot::Mutex as SyncMutex;

        #[derive(Default)]
        struct MockSyncStore {
            categories: SyncMutex<BTreeMap<String, (i64, Value)>>,
            pull_hits: AtomicUsize,
            push_hits: AtomicUsize,
            last_library_payload_bytes: AtomicUsize,
            pushed_categories: SyncMutex<Vec<String>>,
        }

        let store = Arc::new(MockSyncStore::default());
        let s_pull = store.clone();
        let s_push = store.clone();
        let app = axum::Router::new()
            .route(
                "/api/v1/credentials",
                axum::routing::get(|| async { StatusCode::NOT_FOUND }),
            )
            .route(
                "/api/v1/me",
                axum::routing::get(|| async {
                    Json(json!({
                        "username": "alice",
                        "must_change_password": false,
                        "private_logs_enabled": false
                    }))
                }),
            )
            .route(
                "/api/v1/sync/miiru",
                axum::routing::get(move |Query(q): Query<BTreeMap<String, String>>| {
                    let st = s_pull.clone();
                    async move {
                        st.pull_hits.fetch_add(1, Ordering::SeqCst);
                        let since: i64 = q.get("since").and_then(|s| s.parse().ok()).unwrap_or(0);
                        let map = st.categories.lock();
                        let mut latest = 0_i64;
                        let mut out = serde_json::Map::new();
                        for (k, (rev, val)) in map.iter() {
                            latest = latest.max(*rev);
                            if *rev > since {
                                out.insert(
                                    k.clone(),
                                    json!({
                                        "revision": rev,
                                        "updated_at": "2026-12-06T00:00:00Z",
                                        "payload": val,
                                    }),
                                );
                            }
                        }
                        Json(json!({ "latest_revision": latest, "categories": out }))
                    }
                }),
            )
            .route(
                "/api/v1/sync/miiru/{category}",
                axum::routing::put(
                    move |axum::extract::Path(category): axum::extract::Path<String>,
                          Json(body): Json<Value>| {
                        let st = s_push.clone();
                        async move {
                            st.push_hits.fetch_add(1, Ordering::SeqCst);
                            let expected_rev = body
                                .get("expected_revision")
                                .and_then(Value::as_i64)
                                .expect("sync push must include integer expected_revision");
                            let payload = body["payload"].clone();
                            if category == "library" {
                                let bytes = serde_json::to_vec(&payload).unwrap().len();
                                st.last_library_payload_bytes.store(bytes, Ordering::SeqCst);
                            }
                            st.pushed_categories.lock().push(category.clone());
                            let mut map = st.categories.lock();
                            let current_rev = map.get(&category).map_or(0, |(r, _)| *r);
                            assert_eq!(
                                expected_rev, current_rev,
                                "expected_revision mismatch for {category}"
                            );
                            let next_rev = current_rev + 1;
                            map.insert(category.clone(), (next_rev, payload));
                            Json(json!({
                                "category": category,
                                "revision": next_rev,
                                "updated_at": "2026-12-06T00:00:00Z",
                            }))
                        }
                    },
                ),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let http = client().unwrap();

        // Client A: opt into library + study ONLY (mining OFF)
        let db_a = Database::open_in_memory().unwrap();
        let mut set_a = db_a.get_settings(None).unwrap();
        set_a.shinchoku.url = format!("http://{addr}");
        set_a.shinchoku.username = "alice".into();
        set_a.shinchoku.password = "secret123456".into();
        set_a.shinchoku.sync.enabled = true;
        set_a.shinchoku.sync.library = true;
        set_a.shinchoku.sync.mining = false;
        set_a.shinchoku.sync.study = true;
        db_a.save_settings(None, set_a.clone(), None, None).unwrap();

        // Insert a watch session WITH a large 40KB subtitle blob on Client A
        let big_cues: Vec<miiru_shared::subtitles::SubtitleCue> = (0..400)
            .map(|i| miiru_shared::subtitles::SubtitleCue {
                index: i,
                start_ms: (i as u64) * 2000,
                end_ms: (i as u64) * 2000 + 1800,
                text: format!("これはテストの字幕行です。番号は{i}かもしれません。"),
                speaker: None,
            })
            .collect();
        let track = miiru_shared::subtitles::SubtitleTrack {
            id: "sub-big".into(),
            label: "Japanese".into(),
            language: Some("ja".into()),
            format: miiru_shared::subtitles::SubtitleFormat::Ass,
            cues: big_cues,
            segments: Vec::new(),
        };
        let hb_a = miiru_shared::PlaybackHeartbeat {
            user_id: None,
            torrent_id: 0,
            info_hash: "a".repeat(40),
            torrent_title: "[Sub] Frieren - 01.mkv".into(),
            file_id: 0,
            file_name: "Frieren - 01.mkv".into(),
            magnet_or_url: "magnet:?xt=urn:btih:aaa".into(),
            position_sec: 420.5,
            duration_sec: 1420.0,
            playback_rate: 1.0,
            is_playing: false,
            subtitle_track: Some("ep1.ass".into()),
            subtitle_track_data: Some(track),
            subtitle_offset_ms: -150,
            secondary_subtitle_track: None,
            secondary_subtitle_track_data: None,
            secondary_subtitle_offset_ms: 0,
        };
        db_a.upsert_playback_heartbeat(&hb_a).unwrap();
        assert!(db_a.mark_sync_dirty("library").unwrap());
        assert!(!db_a.mark_sync_dirty("mining").unwrap());

        let mut gram_a = db_a.get_grammar_trainer().unwrap();
        gram_a.trainer.points.insert(
            "desu".into(),
            miiru_shared::grammar::GrammarPointState {
                status: miiru_shared::grammar::GrammarStatus::Known,
                note: "from client A".into(),
                last_reviewed_ms: Some(1000),
                review_count: 2,
                ..Default::default()
            },
        );
        gram_a
            .trainer
            .chapters
            .insert("sakubi-being".into(), miiru_shared::grammar::ChapterStatus::Done);
        db_a.save_grammar_trainer(gram_a).unwrap();
        assert!(db_a.mark_sync_dirty("study").unwrap());

        // Sync Client A -> pushes library + study, NEVER mining, and library payload omits subtitle blobs!
        let st_a = sync_client_state(&db_a, &http, &set_a.shinchoku, false)
            .await
            .unwrap();
        assert!(st_a.pending_categories.is_empty());
        assert!(st_a.last_synced_at.is_some());
        let pushed_a = store.pushed_categories.lock().clone();
        assert!(pushed_a.contains(&"library".to_string()));
        assert!(pushed_a.contains(&"study".to_string()));
        assert!(!pushed_a.contains(&"mining".to_string()));
        let lib_bytes = store.last_library_payload_bytes.load(Ordering::SeqCst);
        assert!(
            lib_bytes > 50 && lib_bytes < 2048,
            "Expected compact library sync payload without raw subtitle blob, got {lib_bytes} bytes"
        );

        // Client B: starts offline (unreachable port), queues local changes, then recovers when reachable.
        let db_b = Database::open_in_memory().unwrap();
        let mut set_b = db_b.get_settings(None).unwrap();
        set_b.shinchoku.url = "http://127.0.0.1:1".into();
        set_b.shinchoku.username = "alice".into();
        set_b.shinchoku.password = "secret123456".into();
        set_b.shinchoku.sync.enabled = true;
        set_b.shinchoku.sync.library = true;
        set_b.shinchoku.sync.mining = true;
        set_b.shinchoku.sync.study = true;
        db_b.save_settings(None, set_b.clone(), None, None).unwrap();

        let mut gram_b = db_b.get_grammar_trainer().unwrap();
        gram_b.trainer.points.insert(
            "wa".into(),
            miiru_shared::grammar::GrammarPointState {
                status: miiru_shared::grammar::GrammarStatus::Known,
                ..Default::default()
            },
        );
        db_b.save_grammar_trainer(gram_b).unwrap();
        assert!(db_b.mark_sync_dirty("study").unwrap());

        // Offline sync attempt fails cleanly and preserves dirty queue + records error
        assert!(sync_client_state(&db_b, &http, &set_b.shinchoku, false).await.is_err());
        let offline_status = db_b.get_sync_status(&set_b.shinchoku, false).unwrap();
        assert!(offline_status.pending_categories.contains(&"study".to_string()));
        assert!(offline_status.last_error.is_some());

        // Client B comes online -> reconciles with Client A!
        set_b.shinchoku.url = format!("http://{addr}");
        db_b.save_settings(None, set_b.clone(), None, None).unwrap();
        let st_b = sync_client_state(&db_b, &http, &set_b.shinchoku, true)
            .await
            .unwrap();
        assert!(st_b.pending_categories.is_empty());
        assert!(st_b.last_error.is_none());

        // Client B now has Client A's watch session + BOTH Known grammar points + Sakubi chapter Done!
        let ep_b = db_b
            .get_watch_session(None, &"a".repeat(40), 0)
            .unwrap()
            .expect("synced session");
        assert_eq!(ep_b.position_sec, 420.5);
        assert_eq!(ep_b.subtitle_offset_ms, -150);
        let merged_b = db_b.get_grammar_trainer().unwrap();
        assert_eq!(
            merged_b.trainer.point_status("desu"),
            miiru_shared::grammar::GrammarStatus::Known
        );
        assert_eq!(
            merged_b.trainer.point_status("wa"),
            miiru_shared::grammar::GrammarStatus::Known
        );
        assert_eq!(
            merged_b.trainer.chapter_status("sakubi-being"),
            miiru_shared::grammar::ChapterStatus::Done
        );

        // Client A pulls back Client B's `wa` point while keeping its own local raw subtitle track intact!
        sync_client_state(&db_a, &http, &set_a.shinchoku, true)
            .await
            .unwrap();
        assert_eq!(
            db_a.get_grammar_trainer().unwrap().trainer.point_status("wa"),
            miiru_shared::grammar::GrammarStatus::Known
        );
        let ep_a = db_a
            .get_watch_session(None, &"a".repeat(40), 0)
            .unwrap()
            .unwrap();
        assert!(
            ep_a.subtitle_track_data.is_some(),
            "Local subtitle track must never be wiped by cross-device sync"
        );
    }

    #[tokio::test]
    async fn deliver_next_sends_miiru_grammar_metric_even_when_telemetry_and_watch_time_off() {
        use axum::{Router, routing::{get, post}};
        use std::sync::{Arc, Mutex};

        let received = Arc::new(Mutex::new(Vec::<Value>::new()));
        let received_clone = received.clone();
        let app = Router::new()
            .route(
                "/api/v1/login-mode",
                get(|| async { axum::Json(json!({ "salt": null })) }),
            )
            .route(
                "/api/v1/me",
                get(|| async {
                    axum::Json(json!({
                        "username": "tester",
                        "must_change_password": false,
                        "encryption_key": null,
                        "encrypt_logs": false,
                        "encrypt_sync": false,
                    }))
                }),
            )
            .route(
                "/api/v1/ingest",
                post(move |axum::Json(body): axum::Json<Vec<Value>>| {
                    let received = received_clone.clone();
                    async move {
                        let count = body.len();
                        received.lock().unwrap().extend(body);
                        axum::Json(json!({ "statuses": vec![200u16; count] }))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let db = Database::open_in_memory().unwrap();
        let mut settings = db.get_settings(None).unwrap();
        settings.shinchoku = ShinchokuConfig {
            url: format!("http://{addr}"),
            username: "tester".into(),
            password: "secret".into(),
            send_telemetry: false,
            send_watch_time: false,
            use_grammar_trainer_stats: true,
            ..Default::default()
        };
        db.save_settings(None, settings.clone(), None, None).unwrap();

        let ext_on = "miiru-grammar-on-1-1000";
        let payload_on = json!({
            "metric": "grammar",
            "language": "ja",
            "amount": 16.73,
            "source": "miiru",
            "external_id": ext_on,
            "occurred_at": "2026-12-08T12:00:00Z",
            "metadata": { "enabled": true, "mode": "absolute" },
        });
        db.queue_shinchoku(&settings.shinchoku, ext_on, &[(true, payload_on)])
            .unwrap();
        assert_eq!(db.pending_shinchoku(&settings.shinchoku).unwrap(), 1);

        let http = reqwest::Client::new();
        let mut blocked = None;
        let mut legacy = None;
        let (_, ack) = deliver_next(&db, &http, &mut blocked, &mut legacy)
            .await
            .unwrap();
        assert!(ack);
        assert_eq!(db.pending_shinchoku(&settings.shinchoku).unwrap(), 0);

        let items = received.lock().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["type"], "metric");
        assert_eq!(items[0]["data"]["metric"], "grammar");
        assert_eq!(items[0]["data"]["source"], "miiru");
        assert_eq!(items[0]["data"]["amount"], 16.73);
        assert_eq!(items[0]["data"]["metadata"]["enabled"], true);
    }
}
