use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    future::Future,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use axum::http::StatusCode;
use parking_lot::Mutex;
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::watch;

use crate::db::Database;

pub const NS_SHINCHOKU: &str = "shinchoku";
pub const NS_ANKI_KNOWN_WORDS: &str = "anki_known_words";
pub const CACHE_STATUS_HEADER: &str = "x-miiru-stats-cache";
pub const DEFAULT_STATS_TTL: Duration = Duration::from_secs(60);
pub const DEFAULT_FAILURE_COOLDOWN: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub namespace: String,
    pub scope: String,
    pub key: String,
}

impl CacheKey {
    pub fn new(
        namespace: impl Into<String>,
        scope: impl Into<String>,
        key: impl Into<String>,
    ) -> Self {
        Self {
            namespace: namespace.into(),
            scope: scope.into(),
            key: key.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheMode {
    Standard,
    WaitRefresh,
    ForceRefresh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheStatus {
    Hit,
    Stale,
    Miss,
    Refresh,
}

impl CacheStatus {
    pub fn as_header_value(self) -> &'static str {
        match self {
            Self::Hit => "hit",
            Self::Stale => "stale",
            Self::Miss => "miss",
            Self::Refresh => "refresh",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FetchError {
    pub status: StatusCode,
    pub message: String,
}

impl FetchError {
    pub fn bad_request(err: impl std::fmt::Display) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: err.to_string(),
        }
    }

    pub fn bad_gateway(err: impl std::fmt::Display) -> Self {
        Self {
            status: StatusCode::BAD_GATEWAY,
            message: err.to_string(),
        }
    }

    pub fn internal(err: impl std::fmt::Display) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: err.to_string(),
        }
    }
}

pub fn is_truthy_param(value: Option<&str>) -> bool {
    let Some(raw) = value.map(str::trim) else {
        return false;
    };
    raw == "1" || raw.eq_ignore_ascii_case("true") || raw.eq_ignore_ascii_case("yes")
}

pub fn cache_mode(refresh: Option<&str>, wait_refresh: Option<&str>) -> CacheMode {
    if is_truthy_param(refresh) {
        CacheMode::ForceRefresh
    } else if is_truthy_param(wait_refresh) {
        CacheMode::WaitRefresh
    } else {
        CacheMode::Standard
    }
}

pub fn sha256_hex(input: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, input.as_bytes());
    let mut hex = String::with_capacity(digest.as_ref().len() * 2);
    for byte in digest.as_ref() {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

#[derive(Clone, Debug)]
struct MemEntry {
    payload: String,
    updated_at_ms: i64,
    stale: bool,
    last_failed_at: Option<Instant>,
}

#[derive(Clone)]
struct InFlight {
    id: u64,
    started_epoch: u64,
    rx: watch::Receiver<Option<Result<String, FetchError>>>,
}

#[derive(Default)]
struct CacheState {
    entries: HashMap<CacheKey, MemEntry>,
    in_flight: HashMap<CacheKey, InFlight>,
    next_flight_id: u64,
    namespace_epoch: HashMap<String, u64>,
    namespace_clear_epoch: HashMap<String, u64>,
    known_all_stale_in_db: HashSet<String>,
}

impl CacheState {
    fn epoch(&self, namespace: &str) -> u64 {
        self.namespace_epoch.get(namespace).copied().unwrap_or(0)
    }

    fn clear_epoch(&self, namespace: &str) -> u64 {
        self.namespace_clear_epoch
            .get(namespace)
            .copied()
            .unwrap_or(0)
    }
}

struct StatsCacheInner {
    db: Arc<Database>,
    state: Mutex<CacheState>,
    ttl: Duration,
    failure_cooldown: Duration,
}

#[derive(Clone)]
pub struct StatsCache {
    inner: Arc<StatsCacheInner>,
}

struct InFlightGuard {
    inner: Arc<StatsCacheInner>,
    key: CacheKey,
    id: u64,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut state = self.inner.state.lock();
        if state
            .in_flight
            .get(&self.key)
            .is_some_and(|flight| flight.id == self.id)
        {
            state.in_flight.remove(&self.key);
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

fn is_expired(entry: &MemEntry, now: i64, ttl: Duration) -> bool {
    if entry.stale || now < entry.updated_at_ms {
        return true;
    }
    let ttl_ms = ttl.as_millis().min(u64::MAX as u128) as u64;
    (now - entry.updated_at_ms) as u64 >= ttl_ms
}

async fn await_flight(
    mut rx: watch::Receiver<Option<Result<String, FetchError>>>,
) -> Result<String, FetchError> {
    loop {
        if let Some(result) = rx.borrow_and_update().clone() {
            return result;
        }
        if rx.changed().await.is_err() {
            return rx.borrow().clone().unwrap_or_else(|| {
                Err(FetchError::internal(
                    "Background statistics refresh cancelled unexpectedly.",
                ))
            });
        }
    }
}

impl StatsCache {
    pub fn new(db: Arc<Database>) -> Self {
        Self::with_ttls(db, DEFAULT_STATS_TTL, DEFAULT_FAILURE_COOLDOWN)
    }

    pub fn with_ttls(db: Arc<Database>, ttl: Duration, failure_cooldown: Duration) -> Self {
        Self {
            inner: Arc::new(StatsCacheInner {
                db,
                state: Mutex::new(CacheState::default()),
                ttl,
                failure_cooldown,
            }),
        }
    }

    fn ensure_hydrated(&self, key: &CacheKey) {
        let (epoch_before, clear_epoch_before) = {
            let state = self.inner.state.lock();
            if state.entries.contains_key(key) {
                return;
            }
            (
                state.epoch(&key.namespace),
                state.clear_epoch(&key.namespace),
            )
        };

        let persisted = match self
            .inner
            .db
            .get_stats_cache(&key.namespace, &key.scope, &key.key)
        {
            Ok(Some(entry)) => entry,
            Ok(None) => return,
            Err(error) => {
                tracing::warn!("Failed reading stats cache from SQLite: {error:#}");
                return;
            }
        };

        let mut state = self.inner.state.lock();
        if state.clear_epoch(&key.namespace) != clear_epoch_before {
            return;
        }
        let invalidated_during_read = state.epoch(&key.namespace) > epoch_before;
        state.entries.entry(key.clone()).or_insert_with(|| MemEntry {
            payload: persisted.payload,
            updated_at_ms: persisted.updated_at_ms,
            stale: persisted.stale || invalidated_during_read,
            last_failed_at: None,
        });
    }

    fn delete_corrupt_entry(&self, key: &CacheKey) {
        let mut state = self.inner.state.lock();
        state.entries.remove(key);
        if let Err(error) =
            self.inner
                .db
                .delete_stats_cache_entry(&key.namespace, &key.scope, &key.key)
        {
            tracing::warn!("Failed deleting corrupt stats cache entry: {error:#}");
        }
    }

    fn start_in_flight_locked<T, F, Fut>(
        &self,
        state: &mut CacheState,
        key: CacheKey,
        fetcher: F,
    ) -> watch::Receiver<Option<Result<String, FetchError>>>
    where
        T: Serialize + Send + 'static,
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FetchError>> + Send + 'static,
    {
        state.next_flight_id = state.next_flight_id.wrapping_add(1);
        let id = state.next_flight_id;
        let started_epoch = state.epoch(&key.namespace);
        let started_clear_epoch = state.clear_epoch(&key.namespace);
        let (tx, rx) = watch::channel(None);
        state.in_flight.insert(
            key.clone(),
            InFlight {
                id,
                started_epoch,
                rx: rx.clone(),
            },
        );

        let inner = self.inner.clone();
        tokio::spawn(async move {
            let _guard = InFlightGuard {
                inner: inner.clone(),
                key: key.clone(),
                id,
            };

            let encoded = match fetcher().await {
                Ok(value) => serde_json::to_string(&value).map_err(FetchError::internal),
                Err(error) => Err(error),
            };

            let finished_at_ms = now_ms();
            {
                let mut state = inner.state.lock();
                match &encoded {
                    Ok(payload) => {
                        if state.clear_epoch(&key.namespace) == started_clear_epoch {
                            let mutated = state.epoch(&key.namespace) > started_epoch;
                            state.entries.insert(
                                key.clone(),
                                MemEntry {
                                    payload: payload.clone(),
                                    updated_at_ms: finished_at_ms,
                                    stale: mutated,
                                    last_failed_at: None,
                                },
                            );
                            if !mutated {
                                state.known_all_stale_in_db.remove(&key.namespace);
                            }
                            if let Err(error) = inner.db.put_stats_cache(
                                &key.namespace,
                                &key.scope,
                                &key.key,
                                payload,
                                finished_at_ms,
                                mutated,
                            ) {
                                tracing::warn!("Failed persisting stats cache entry: {error:#}");
                            }
                        }
                    }
                    Err(_) => {
                        if let Some(entry) = state.entries.get_mut(&key) {
                            entry.last_failed_at = Some(Instant::now());
                        }
                    }
                }
                if state
                    .in_flight
                    .get(&key)
                    .is_some_and(|flight| flight.id == id)
                {
                    state.in_flight.remove(&key);
                }
            }

            let _ = tx.send(Some(encoded));
        });

        rx
    }

    pub fn trigger_refresh<T, F, Fut>(&self, key: CacheKey, fetcher: F)
    where
        T: Serialize + Send + 'static,
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FetchError>> + Send + 'static,
    {
        let mut state = self.inner.state.lock();
        let current_epoch = state.epoch(&key.namespace);
        let already_running = state
            .in_flight
            .get(&key)
            .is_some_and(|flight| flight.started_epoch == current_epoch);
        if !already_running {
            let _ = self.start_in_flight_locked(&mut state, key, fetcher);
        }
    }

    pub async fn get_or_fetch<T, F, Fut>(
        &self,
        key: CacheKey,
        mode: CacheMode,
        fetcher: F,
    ) -> Result<(T, CacheStatus), FetchError>
    where
        T: Serialize + DeserializeOwned + Send + 'static,
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FetchError>> + Send + 'static,
    {
        match mode {
            CacheMode::Standard => self.get_standard(key, fetcher).await,
            CacheMode::WaitRefresh => self.get_wait_refresh(key, fetcher).await,
            CacheMode::ForceRefresh => self.get_force_refresh(key, fetcher).await,
        }
    }

    async fn get_standard<T, F, Fut>(
        &self,
        key: CacheKey,
        fetcher: F,
    ) -> Result<(T, CacheStatus), FetchError>
    where
        T: Serialize + DeserializeOwned + Send + 'static,
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FetchError>> + Send + 'static,
    {
        self.ensure_hydrated(&key);
        let now = now_ms();

        let rx_to_await = {
            let mut state = self.inner.state.lock();
            let current_epoch = state.epoch(&key.namespace);
            if let Some(entry) = state.entries.get(&key).cloned() {
                let expired = is_expired(&entry, now, self.inner.ttl);
                let should_refresh = expired
                    && state
                        .in_flight
                        .get(&key)
                        .is_none_or(|flight| flight.started_epoch != current_epoch)
                    && entry
                        .last_failed_at
                        .is_none_or(|t| t.elapsed() >= self.inner.failure_cooldown);
                match serde_json::from_str::<T>(&entry.payload) {
                    Ok(value) => {
                        if should_refresh {
                            let _ = self.start_in_flight_locked(&mut state, key.clone(), fetcher);
                        }
                        let status = if expired {
                            CacheStatus::Stale
                        } else {
                            CacheStatus::Hit
                        };
                        return Ok((value, status));
                    }
                    Err(_) => {
                        drop(state);
                        self.delete_corrupt_entry(&key);
                        let mut state = self.inner.state.lock();
                        if let Some(flight) = state
                            .in_flight
                            .get(&key)
                            .filter(|flight| flight.started_epoch == current_epoch)
                        {
                            flight.rx.clone()
                        } else {
                            self.start_in_flight_locked(&mut state, key.clone(), fetcher)
                        }
                    }
                }
            } else if let Some(flight) = state
                .in_flight
                .get(&key)
                .filter(|flight| flight.started_epoch == current_epoch)
            {
                flight.rx.clone()
            } else {
                self.start_in_flight_locked(&mut state, key.clone(), fetcher)
            }
        };

        let payload = await_flight(rx_to_await).await?;
        let value = serde_json::from_str::<T>(&payload).map_err(FetchError::internal)?;
        Ok((value, CacheStatus::Miss))
    }

    async fn get_wait_refresh<T, F, Fut>(
        &self,
        key: CacheKey,
        fetcher: F,
    ) -> Result<(T, CacheStatus), FetchError>
    where
        T: Serialize + DeserializeOwned + Send + 'static,
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FetchError>> + Send + 'static,
    {
        self.ensure_hydrated(&key);
        let now = now_ms();

        let existing_flight = {
            let state = self.inner.state.lock();
            let current_epoch = state.epoch(&key.namespace);
            state
                .in_flight
                .get(&key)
                .map(|flight| (flight.started_epoch == current_epoch, flight.rx.clone()))
        };

        if let Some((is_current, rx)) = existing_flight {
            if is_current {
                match await_flight(rx).await {
                    Ok(payload) => {
                        if let Ok(value) = serde_json::from_str::<T>(&payload) {
                            return Ok((value, CacheStatus::Refresh));
                        }
                    }
                    Err(error) => {
                        if let Some(fallback) = self.read_valid_cached::<T>(&key) {
                            return Ok((fallback, CacheStatus::Hit));
                        }
                        return Err(error);
                    }
                }
            } else {
                let _ = await_flight(rx).await;
            }
        }

        let rx_to_await = {
            let mut state = self.inner.state.lock();
            let current_epoch = state.epoch(&key.namespace);
            if let Some(flight) = state
                .in_flight
                .get(&key)
                .filter(|flight| flight.started_epoch == current_epoch)
            {
                Some(flight.rx.clone())
            } else if let Some(entry) = state.entries.get(&key).cloned()
                && (!is_expired(&entry, now, self.inner.ttl)
                    || entry
                        .last_failed_at
                        .is_some_and(|t| t.elapsed() < self.inner.failure_cooldown))
            {
                if let Ok(value) = serde_json::from_str::<T>(&entry.payload) {
                    return Ok((value, CacheStatus::Hit));
                }
                drop(state);
                self.delete_corrupt_entry(&key);
                let mut state = self.inner.state.lock();
                Some(self.start_in_flight_locked(&mut state, key.clone(), fetcher))
            } else {
                Some(self.start_in_flight_locked(&mut state, key.clone(), fetcher))
            }
        };

        let rx = rx_to_await.expect("wait_refresh receiver");
        match await_flight(rx).await {
            Ok(payload) => {
                let value = serde_json::from_str::<T>(&payload).map_err(FetchError::internal)?;
                Ok((value, CacheStatus::Refresh))
            }
            Err(error) => {
                if let Some(fallback) = self.read_valid_cached::<T>(&key) {
                    return Ok((fallback, CacheStatus::Hit));
                }
                Err(error)
            }
        }
    }

    async fn get_force_refresh<T, F, Fut>(
        &self,
        key: CacheKey,
        fetcher: F,
    ) -> Result<(T, CacheStatus), FetchError>
    where
        T: Serialize + DeserializeOwned + Send + 'static,
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, FetchError>> + Send + 'static,
    {
        let mut fetcher = Some(fetcher);
        for attempt in 0..2 {
            enum Action {
                AwaitCurrent(watch::Receiver<Option<Result<String, FetchError>>>),
                WaitOlderThenRetry(watch::Receiver<Option<Result<String, FetchError>>>),
            }

            let action = {
                let mut state = self.inner.state.lock();
                let current_epoch = state.epoch(&key.namespace);
                if let Some(flight) = state.in_flight.get(&key).cloned() {
                    if flight.started_epoch == current_epoch || attempt == 1 {
                        Action::AwaitCurrent(flight.rx)
                    } else {
                        Action::WaitOlderThenRetry(flight.rx)
                    }
                } else {
                    let f = fetcher.take().expect("fetcher available");
                    let rx = self.start_in_flight_locked(&mut state, key.clone(), f);
                    Action::AwaitCurrent(rx)
                }
            };

            match action {
                Action::WaitOlderThenRetry(rx) => {
                    let _ = await_flight(rx).await;
                }
                Action::AwaitCurrent(rx) => {
                    let payload = await_flight(rx).await?;
                    let value =
                        serde_json::from_str::<T>(&payload).map_err(FetchError::internal)?;
                    return Ok((value, CacheStatus::Refresh));
                }
            }
        }
        Err(FetchError::internal(
            "Unable to start statistics refresh.",
        ))
    }

    fn read_valid_cached<T: DeserializeOwned>(&self, key: &CacheKey) -> Option<T> {
        let payload = {
            let state = self.inner.state.lock();
            state.entries.get(key).map(|entry| entry.payload.clone())
        }?;
        if let Ok(value) = serde_json::from_str::<T>(&payload) {
            Some(value)
        } else {
            self.delete_corrupt_entry(key);
            None
        }
    }

    pub fn mark_stale(&self, namespace: &str, scope: Option<&str>) {
        let mut state = self.inner.state.lock();
        let next_epoch = state.epoch(namespace).wrapping_add(1);
        state
            .namespace_epoch
            .insert(namespace.to_string(), next_epoch);
        for (key, entry) in &mut state.entries {
            if key.namespace == namespace && scope.is_none_or(|s| key.scope == s) {
                entry.stale = true;
                entry.last_failed_at = None;
            }
        }
        if scope.is_none() {
            state.known_all_stale_in_db.insert(namespace.to_string());
        }
        if let Err(error) = self.inner.db.mark_stats_cache_stale(namespace, scope) {
            tracing::warn!("Failed marking stats cache stale: {error:#}");
        }
    }

    pub fn mark_stale_if_fresh(&self, namespace: &str, scope: Option<&str>) {
        let needs_db_mark = {
            let state = self.inner.state.lock();
            let has_fresh_mem = state.entries.iter().any(|(key, entry)| {
                key.namespace == namespace
                    && scope.is_none_or(|s| key.scope == s)
                    && !entry.stale
            });
            has_fresh_mem || scope.is_some() || !state.known_all_stale_in_db.contains(namespace)
        };
        if needs_db_mark {
            self.mark_stale(namespace, scope);
        }
    }

    pub fn clear_namespace(&self, namespace: &str) {
        let mut state = self.inner.state.lock();
        let next_epoch = state.epoch(namespace).wrapping_add(1);
        let next_clear = state.clear_epoch(namespace).wrapping_add(1);
        state
            .namespace_epoch
            .insert(namespace.to_string(), next_epoch);
        state
            .namespace_clear_epoch
            .insert(namespace.to_string(), next_clear);
        state.entries.retain(|key, _| key.namespace != namespace);
        state.known_all_stale_in_db.insert(namespace.to_string());
        if let Err(error) = self.inner.db.clear_stats_cache(namespace) {
            tracing::warn!("Failed clearing stats cache: {error:#}");
        }
    }

    pub fn cached_keys_for_scope(&self, namespace: &str, scope: &str) -> Vec<String> {
        let mut by_key: HashMap<String, i64> = self
            .inner
            .db
            .list_stats_cache_keys(namespace, scope)
            .unwrap_or_default()
            .into_iter()
            .collect();
        {
            let state = self.inner.state.lock();
            for (key, entry) in &state.entries {
                if key.namespace == namespace && key.scope == scope {
                    by_key
                        .entry(key.key.clone())
                        .and_modify(|ts| *ts = (*ts).max(entry.updated_at_ms))
                        .or_insert(entry.updated_at_ms);
                }
            }
        }
        let mut ranked: Vec<(String, i64)> = by_key.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        ranked.into_iter().map(|(key, _)| key).collect()
    }

    pub fn has_cached_key(&self, key: &CacheKey) -> bool {
        if self.inner.state.lock().entries.contains_key(key) {
            return true;
        }
        self.inner
            .db
            .get_stats_cache(&key.namespace, &key.scope, &key.key)
            .ok()
            .flatten()
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde::{Deserialize, Serialize};
    use tokio::sync::Notify;

    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct SamplePayload {
        count: usize,
    }

    #[tokio::test]
    async fn cold_miss_caches_in_memory_and_persists_across_restart() {
        let temp_dir = std::env::temp_dir().join(format!(
            "miiru-stats-cache-persist-{}",
            now_ms()
        ));
        let db_path = temp_dir.join("miiru.db");
        let calls = Arc::new(AtomicUsize::new(0));

        {
            let db = Arc::new(Database::open(&db_path).unwrap());
            let cache = StatsCache::new(db);
            let key = CacheKey::new("test", "scope-1", "k1");

            let calls_1 = calls.clone();
            let (first, status_1) = cache
                .get_or_fetch(key.clone(), CacheMode::Standard, move || async move {
                    calls_1.fetch_add(1, Ordering::SeqCst);
                    Ok(SamplePayload { count: 42 })
                })
                .await
                .unwrap();
            assert_eq!(status_1, CacheStatus::Miss);
            assert_eq!(first, SamplePayload { count: 42 });
            assert_eq!(calls.load(Ordering::SeqCst), 1);

            let calls_2 = calls.clone();
            let (second, status_2) = cache
                .get_or_fetch(key, CacheMode::Standard, move || async move {
                    calls_2.fetch_add(1, Ordering::SeqCst);
                    Ok(SamplePayload { count: 99 })
                })
                .await
                .unwrap();
            assert_eq!(status_2, CacheStatus::Hit);
            assert_eq!(second, SamplePayload { count: 42 });
            assert_eq!(calls.load(Ordering::SeqCst), 1);
        }

        // Simulate restart: new StatsCache backed by the same SQLite file.
        let reopened_db = Arc::new(Database::open(&db_path).unwrap());
        let restarted_cache = StatsCache::new(reopened_db);
        let key = CacheKey::new("test", "scope-1", "k1");
        let calls_3 = calls.clone();
        let started = Instant::now();
        let (reloaded, status_3) = restarted_cache
            .get_or_fetch(key, CacheMode::Standard, move || async move {
                tokio::time::sleep(Duration::from_millis(120)).await;
                calls_3.fetch_add(1, Ordering::SeqCst);
                Ok(SamplePayload { count: 100 })
            })
            .await
            .unwrap();
        assert_eq!(status_3, CacheStatus::Hit);
        assert_eq!(reloaded, SamplePayload { count: 42 });
        assert!(started.elapsed() < Duration::from_millis(40));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn stale_while_revalidate_returns_immediately_and_wait_refresh_coalesces() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let cache = StatsCache::with_ttls(
            db,
            Duration::from_millis(25),
            Duration::from_millis(50),
        );
        let key = CacheKey::new("test", "scope", "k1");
        let calls = Arc::new(AtomicUsize::new(0));

        let calls_1 = calls.clone();
        let (initial, s1) = cache
            .get_or_fetch(key.clone(), CacheMode::Standard, move || async move {
                let n = calls_1.fetch_add(1, Ordering::SeqCst) + 1;
                Ok(SamplePayload { count: n })
            })
            .await
            .unwrap();
        assert_eq!(s1, CacheStatus::Miss);
        assert_eq!(initial.count, 1);

        tokio::time::sleep(Duration::from_millis(40)).await;

        let calls_swr = calls.clone();
        let swr_started = Instant::now();
        let (stale_val, s2) = cache
            .get_or_fetch(key.clone(), CacheMode::Standard, move || async move {
                tokio::time::sleep(Duration::from_millis(80)).await;
                let n = calls_swr.fetch_add(1, Ordering::SeqCst) + 1;
                Ok(SamplePayload { count: n })
            })
            .await
            .unwrap();
        assert_eq!(s2, CacheStatus::Stale);
        assert_eq!(stale_val.count, 1);
        assert!(swr_started.elapsed() < Duration::from_millis(25));

        // Follow-up WaitRefresh joins the exact in-flight SWR fetch (does not trigger a 3rd call).
        let calls_wait = calls.clone();
        let (fresh_val, s3) = cache
            .get_or_fetch(key.clone(), CacheMode::WaitRefresh, move || async move {
                calls_wait.fetch_add(1, Ordering::SeqCst);
                Ok(SamplePayload { count: 999 })
            })
            .await
            .unwrap();
        assert_eq!(s3, CacheStatus::Refresh);
        assert_eq!(fresh_val.count, 2);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn singleflight_coalesces_concurrent_cold_and_forced_requests() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let cache = StatsCache::new(db);
        let key = CacheKey::new("test", "scope", "singleflight");
        let calls = Arc::new(AtomicUsize::new(0));

        let cold_tasks: Vec<_> = (0..10)
            .map(|_| {
                let cache = cache.clone();
                let key = key.clone();
                let calls = calls.clone();
                tokio::spawn(async move {
                    cache
                        .get_or_fetch(key, CacheMode::Standard, move || async move {
                            tokio::time::sleep(Duration::from_millis(60)).await;
                            let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                            Ok(SamplePayload { count: n })
                        })
                        .await
                })
            })
            .collect();

        for task in cold_tasks {
            let (val, _) = task.await.unwrap().unwrap();
            assert_eq!(val.count, 1);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // 10 concurrent ForceRefresh callers bypass the fresh cache but still coalesce into 1 upstream call.
        let forced_tasks: Vec<_> = (0..10)
            .map(|_| {
                let cache = cache.clone();
                let key = key.clone();
                let calls = calls.clone();
                tokio::spawn(async move {
                    cache
                        .get_or_fetch(key, CacheMode::ForceRefresh, move || async move {
                            tokio::time::sleep(Duration::from_millis(60)).await;
                            let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                            Ok(SamplePayload { count: n })
                        })
                        .await
                })
            })
            .collect();

        for task in forced_tasks {
            let (val, status) = task.await.unwrap().unwrap();
            assert_eq!(status, CacheStatus::Refresh);
            assert_eq!(val.count, 2);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn mark_stale_and_clear_handle_in_flight_mutations_cleanly() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let cache = StatsCache::new(db.clone());
        let key = CacheKey::new(NS_SHINCHOKU, "scope-a", "k1");

        // 1. Mutation during in-flight fetch leaves stored entry marked stale.
        let gate = Arc::new(Notify::new());
        let started = Arc::new(Notify::new());
        let gate_task = gate.clone();
        let started_task = started.clone();
        let cache_task = cache.clone();
        let key_task = key.clone();
        let handle = tokio::spawn(async move {
            cache_task
                .get_or_fetch(key_task, CacheMode::Standard, move || async move {
                    started_task.notify_one();
                    gate_task.notified().await;
                    Ok(SamplePayload { count: 10 })
                })
                .await
        });

        started.notified().await;
        cache.mark_stale(NS_SHINCHOKU, None);
        gate.notify_one();
        let (first, _) = handle.await.unwrap().unwrap();
        assert_eq!(first.count, 10);

        // Next Standard read MUST see stale and trigger background refresh.
        let (second, s2) = cache
            .get_or_fetch(key.clone(), CacheMode::Standard, || async {
                Ok(SamplePayload { count: 20 })
            })
            .await
            .unwrap();
        assert_eq!(s2, CacheStatus::Stale);
        assert_eq!(second.count, 10);

        // 2. clear_namespace during an in-flight fetch discards stale-account payload completely.
        let gate2 = Arc::new(Notify::new());
        let started2 = Arc::new(Notify::new());
        let gate2_task = gate2.clone();
        let started2_task = started2.clone();
        let cache2 = cache.clone();
        let key2 = CacheKey::new(NS_SHINCHOKU, "old-account", "k2");
        let key2_task = key2.clone();
        let handle2 = tokio::spawn(async move {
            cache2
                .get_or_fetch(key2_task, CacheMode::ForceRefresh, move || async move {
                    started2_task.notify_one();
                    gate2_task.notified().await;
                    Ok(SamplePayload { count: 77 })
                })
                .await
        });
        started2.notified().await;
        cache.clear_namespace(NS_SHINCHOKU);
        gate2.notify_one();
        let _ = handle2.await.unwrap().unwrap();
        assert!(!cache.has_cached_key(&key2));
        assert!(
            db.get_stats_cache(NS_SHINCHOKU, "old-account", "k2")
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn errors_are_never_cached_and_corrupt_entries_self_heal() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let cache = StatsCache::with_ttls(
            db.clone(),
            Duration::from_millis(15),
            Duration::from_secs(5),
        );
        let key = CacheKey::new("test", "scope", "err");

        let err = cache
            .get_or_fetch(key.clone(), CacheMode::Standard, || async {
                Err::<SamplePayload, _>(FetchError::bad_gateway("upstream down"))
            })
            .await
            .unwrap_err();
        assert_eq!(err.status, StatusCode::BAD_GATEWAY);
        assert!(!cache.has_cached_key(&key));

        // Populate valid entry, then corrupt SQLite row and verify fresh CacheMode::Standard heals it.
        db.put_stats_cache("test", "scope", "corrupt", "{not-json", now_ms(), false)
            .unwrap();
        let corrupt_key = CacheKey::new("test", "scope", "corrupt");
        let (healed, status) = cache
            .get_or_fetch(corrupt_key.clone(), CacheMode::Standard, || async {
                Ok(SamplePayload { count: 5 })
            })
            .await
            .unwrap();
        assert_eq!(status, CacheStatus::Miss);
        assert_eq!(healed.count, 5);
    }

    #[tokio::test]
    async fn failure_cooldown_suppresses_swr_storm_while_force_refresh_retries() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let cache = StatsCache::with_ttls(
            db,
            Duration::from_millis(10),
            Duration::from_secs(30),
        );
        let key = CacheKey::new("test", "scope", "cooldown");
        cache
            .get_or_fetch(key.clone(), CacheMode::Standard, || async {
                Ok(SamplePayload { count: 1 })
            })
            .await
            .unwrap();

        tokio::time::sleep(Duration::from_millis(20)).await;
        let swr_calls = Arc::new(AtomicUsize::new(0));
        let c1 = swr_calls.clone();
        let (stale, s1) = cache
            .get_or_fetch(key.clone(), CacheMode::Standard, move || async move {
                c1.fetch_add(1, Ordering::SeqCst);
                Err::<SamplePayload, _>(FetchError::bad_gateway("still down"))
            })
            .await
            .unwrap();
        assert_eq!(s1, CacheStatus::Stale);
        assert_eq!(stale.count, 1);

        // Wait briefly for background SWR failure to record last_failed_at.
        tokio::time::sleep(Duration::from_millis(25)).await;
        assert_eq!(swr_calls.load(Ordering::SeqCst), 1);

        // Second Standard read inside cooldown still returns cached payload without hitting upstream.
        let c2 = swr_calls.clone();
        let (still_stale, s2) = cache
            .get_or_fetch(key.clone(), CacheMode::Standard, move || async move {
                c2.fetch_add(1, Ordering::SeqCst);
                Ok(SamplePayload { count: 2 })
            })
            .await
            .unwrap();
        assert_eq!(s2, CacheStatus::Stale);
        assert_eq!(still_stale.count, 1);
        tokio::time::sleep(Duration::from_millis(15)).await;
        assert_eq!(swr_calls.load(Ordering::SeqCst), 1);

        // ForceRefresh bypasses failure cooldown and recovers fresh payload.
        let (recovered, s3) = cache
            .get_or_fetch(key, CacheMode::ForceRefresh, || async {
                Ok(SamplePayload { count: 3 })
            })
            .await
            .unwrap();
        assert_eq!(s3, CacheStatus::Refresh);
        assert_eq!(recovered.count, 3);
    }
}
