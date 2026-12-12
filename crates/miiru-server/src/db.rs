use std::{collections::HashSet, path::Path};

use anyhow::{Context, Result};
use miiru_shared::{
    clean_anime_title, default_trackers, normalize_anime_group_key, subtitles::SubtitleTrack,
    AppSettings, BookmarkedCueRecord, CreateBookmarkRequest, FavouriteRecord, MinedWordRecord,
    PlaybackHeartbeat, PlaybackSubtitleSync, TrackerConfig, UpsertFavouriteRequest, WatchSessionRecord,
    shinchoku::{
        LibrarySyncPayload, MiningSyncPayload, ShinchokuConfig, ShinchokuSyncStatus,
        StudySyncPayload, SyncedFavourite, SyncedWatchSession,
    },
};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};

pub const DEFAULT_USER_ID: &str = "local-default";

/// SQLite persistence layer for user preferences, trackers, and active playback tracking.
/// Designed with `user_id` scoping so authentication/accounts can be added cleanly later.
pub struct Database {
    conn: Mutex<Connection>,
}

pub struct ShinchokuEntry {
    pub id: i64,
    pub is_metric: bool,
    pub payload: String,
    pub attempts: u32,
}

#[derive(Clone, Debug)]
pub struct PersistedStatsCacheEntry {
    pub payload: String,
    pub updated_at_ms: i64,
    pub stale: bool,
}

#[derive(Clone, Debug)]
pub struct SubtitleSessionRow {
    pub info_hash: String,
    pub torrent_title: String,
    pub file_id: usize,
    pub file_name: String,
    pub magnet_or_url: String,
    pub subtitle_track_json: Option<String>,
    pub subtitle_offset_ms: i64,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path).with_context(|| format!("open db {}", path.display()))?;
        Self::init_conn(conn)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_conn(conn)
    }

    fn init_conn(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS users (
                id TEXT PRIMARY KEY,
                display_name TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT (datetime('now'))
            );

            CREATE TABLE IF NOT EXISTS user_settings (
                user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
                settings_json TEXT NOT NULL,
                updated_at TEXT NOT NULL DEFAULT (datetime('now'))
            );

            CREATE TABLE IF NOT EXISTS kana_trainer (
                user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
                revision INTEGER NOT NULL,
                trainer_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS grammar_trainer (
                user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
                revision INTEGER NOT NULL,
                trainer_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS conjugation_trainer (
                user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
                revision INTEGER NOT NULL,
                trainer_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS conjugation_anki_cache (
                user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
                words_json TEXT NOT NULL,
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
            );

            CREATE TABLE IF NOT EXISTS watch_sessions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                info_hash TEXT NOT NULL,
                torrent_title TEXT NOT NULL,
                file_id INTEGER NOT NULL,
                file_name TEXT NOT NULL,
                magnet_or_url TEXT NOT NULL,
                position_sec REAL NOT NULL DEFAULT 0,
                duration_sec REAL NOT NULL DEFAULT 0,
                playback_rate REAL NOT NULL DEFAULT 1.0,
                is_playing INTEGER NOT NULL DEFAULT 0,
                subtitle_track TEXT,
                subtitle_track_json TEXT,
                subtitle_offset_ms INTEGER NOT NULL DEFAULT 0,
                secondary_subtitle_track TEXT,
                secondary_subtitle_track_json TEXT,
                secondary_subtitle_offset_ms INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%d %H:%M:%f', 'now')),
                UNIQUE(user_id, info_hash, file_id)
            );

            CREATE INDEX IF NOT EXISTS idx_watch_sessions_recent
                ON watch_sessions (user_id, updated_at DESC, id DESC);

            CREATE TABLE IF NOT EXISTS favourites (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                anime_key TEXT NOT NULL,
                anime_title TEXT NOT NULL,
                torrent_title TEXT NOT NULL,
                magnet_or_url TEXT NOT NULL,
                tracker_id TEXT,
                page_url TEXT,
                size_formatted TEXT,
                cover_url TEXT,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%d %H:%M:%f', 'now')),
                UNIQUE(user_id, anime_key)
            );

            CREATE TABLE IF NOT EXISTS anime_metadata_cache (
                anime_key TEXT PRIMARY KEY,
                anime_title TEXT NOT NULL,
                cover_url TEXT,
                updated_at TEXT NOT NULL DEFAULT (datetime('now'))
            );

            CREATE TABLE IF NOT EXISTS mined_words (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                anime_key TEXT NOT NULL,
                anime_title TEXT NOT NULL,
                info_hash TEXT NOT NULL,
                file_id INTEGER NOT NULL,
                file_name TEXT NOT NULL,
                episode_number INTEGER,
                note_id INTEGER NOT NULL,
                word TEXT NOT NULL,
                reading TEXT,
                sentence TEXT NOT NULL,
                timestamp_ms INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
                UNIQUE(user_id, note_id)
            );
            CREATE INDEX IF NOT EXISTS idx_mined_words_anime ON mined_words (user_id, anime_key);

            CREATE INDEX IF NOT EXISTS idx_mined_words_episode
                ON mined_words (user_id, info_hash, file_id);
            CREATE INDEX IF NOT EXISTS idx_mined_words_recent
                ON mined_words (user_id, id DESC);

            CREATE TABLE IF NOT EXISTS episode_cast_cache (
                anime_key TEXT PRIMARY KEY,
                payload TEXT NOT NULL,
                expires_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS episode_vocabulary_coverage (
                anime_key TEXT NOT NULL,
                episode_key TEXT NOT NULL,
                captured_at INTEGER NOT NULL,
                known INTEGER NOT NULL,
                total INTEGER NOT NULL,
                PRIMARY KEY (anime_key, episode_key)
            );

            CREATE TABLE IF NOT EXISTS shinchoku_mine_uploads (
                destination TEXT NOT NULL,
                note_id INTEGER NOT NULL,
                PRIMARY KEY (destination, note_id)
            );

            CREATE TABLE IF NOT EXISTS shinchoku_outbox (
                id INTEGER PRIMARY KEY,
                destination TEXT NOT NULL,
                external_id TEXT NOT NULL,
                is_metric INTEGER NOT NULL,
                payload TEXT NOT NULL,
                attempts INTEGER NOT NULL DEFAULT 0,
                retry_at INTEGER NOT NULL DEFAULT 0,
                UNIQUE(destination, external_id, is_metric)
            );
            CREATE INDEX IF NOT EXISTS idx_shinchoku_due
                ON shinchoku_outbox (destination, retry_at, id);

            CREATE TABLE IF NOT EXISTS stats_cache (
                namespace TEXT NOT NULL,
                scope TEXT NOT NULL,
                cache_key TEXT NOT NULL,
                payload TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                stale INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (namespace, scope, cache_key)
            );
            CREATE INDEX IF NOT EXISTS idx_stats_cache_ns_scope
                ON stats_cache (namespace, scope, updated_at_ms DESC);

            CREATE TABLE IF NOT EXISTS bookmarked_cues (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                anime_key TEXT NOT NULL,
                anime_title TEXT NOT NULL,
                info_hash TEXT NOT NULL,
                torrent_title TEXT NOT NULL,
                file_id INTEGER NOT NULL,
                file_name TEXT NOT NULL,
                episode_number INTEGER,
                start_ms INTEGER NOT NULL,
                end_ms INTEGER NOT NULL,
                timestamp_ms INTEGER NOT NULL,
                sentence TEXT NOT NULL,
                secondary_text TEXT,
                created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
                UNIQUE(user_id, info_hash, file_id, start_ms, sentence)
            );
            CREATE INDEX IF NOT EXISTS idx_bookmarked_cues_anime ON bookmarked_cues (user_id, anime_key);

            CREATE TABLE IF NOT EXISTS shinchoku_sync_state (
                destination TEXT NOT NULL,
                category TEXT NOT NULL,
                remote_revision INTEGER NOT NULL DEFAULT 0,
                dirty INTEGER NOT NULL DEFAULT 0,
                last_synced_at TEXT,
                last_error TEXT,
                PRIMARY KEY (destination, category)
            );

            CREATE TABLE IF NOT EXISTS subtitle_grammar_index (
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                info_hash TEXT NOT NULL,
                file_id INTEGER NOT NULL,
                subtitle_fingerprint TEXT NOT NULL,
                counts_json TEXT NOT NULL,
                PRIMARY KEY (user_id, info_hash, file_id)
            );

            CREATE TABLE IF NOT EXISTS episode_readiness_cache (
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                info_hash TEXT NOT NULL,
                file_id INTEGER NOT NULL,
                subtitle_fingerprint TEXT NOT NULL,
                vocab_sig TEXT NOT NULL,
                grammar_sig TEXT NOT NULL,
                total_words INTEGER NOT NULL,
                known_words INTEGER NOT NULL,
                known_pct INTEGER NOT NULL,
                learning_grammar_count INTEGER NOT NULL,
                PRIMARY KEY (user_id, info_hash, file_id)
            );
            "#,
        )?;

        // Idempotent schema migrations for existing miiru.db files
        for stmt in [
            "ALTER TABLE watch_sessions ADD COLUMN subtitle_revision TEXT",
            "ALTER TABLE watch_sessions ADD COLUMN subtitle_track_json TEXT",
            "ALTER TABLE watch_sessions ADD COLUMN subtitle_offset_ms INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE watch_sessions ADD COLUMN secondary_subtitle_track TEXT",
            "ALTER TABLE watch_sessions ADD COLUMN secondary_subtitle_track_json TEXT",
            "ALTER TABLE watch_sessions ADD COLUMN secondary_subtitle_offset_ms INTEGER NOT NULL DEFAULT 0",
        ] {
            let _ = conn.execute(stmt, []);
        }

        conn.execute(
            "INSERT OR IGNORE INTO users (id, display_name) VALUES (?1, ?2)",
            params![DEFAULT_USER_ID, "Local User"],
        )?;

        let db = Self {
            conn: Mutex::new(conn),
        };
        db.ensure_default_settings(DEFAULT_USER_ID)?;
        Ok(db)
    }

    fn ensure_default_settings(&self, user_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        let existing: Option<String> = conn
            .query_row(
                "SELECT settings_json FROM user_settings WHERE user_id = ?1",
                params![user_id],
                |row| row.get(0),
            )
            .optional()?;

        if existing.is_none() {
            let defaults = serde_json::to_string(&AppSettings::default())?;
            conn.execute(
                "INSERT INTO user_settings (user_id, settings_json) VALUES (?1, ?2)",
                params![user_id, defaults],
            )?;
        }
        Ok(())
    }

    pub fn get_settings(&self, user_id: Option<&str>) -> Result<AppSettings> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        self.ensure_default_settings(uid)?;
        let conn = self.conn.lock();
        let raw: String = conn.query_row(
            "SELECT settings_json FROM user_settings WHERE user_id = ?1",
            params![uid],
            |row| row.get(0),
        )?;
        let (mut parsed, parsed_cleanly) = match serde_json::from_str::<AppSettings>(&raw) {
            Ok(s) => (s, true),
            Err(err) => {
                tracing::warn!("Recovering user_settings after partial schema mismatch: {err}");
                (recover_settings_from_raw(&raw), false)
            }
        };
        ensure_builtin_trackers(&mut parsed.trackers);
        let mut dirty = false;
        if matches!(parsed.subtitles.bottom_offset_px, 72 | 18) {
            parsed.subtitles.bottom_offset_px = 16;
            dirty = true;
        }
        if parsed.watch_together.client_id.trim().is_empty() {
            parsed.watch_together.client_id = generate_client_id();
            dirty = true;
        }
        // Only write back automatic migrations when the stored JSON parsed cleanly,
        // never overwriting user_settings if deserialization had to fall back.
        if dirty && parsed_cleanly {
            if let Ok(updated_json) = serde_json::to_string(&parsed) {
                let _ = conn.execute(
                    "UPDATE user_settings SET settings_json = ?2, updated_at = datetime('now') WHERE user_id = ?1",
                    params![uid, updated_json],
                );
            }
        }
        Ok(parsed)
    }

    pub fn get_kana_trainer(&self) -> Result<miiru_shared::kana::SavedTrainer> {
        let conn = self.conn.lock();
        let saved = conn.query_row(
            "SELECT revision, trainer_json FROM kana_trainer WHERE user_id = ?1",
            [DEFAULT_USER_ID],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        ).optional()?;
        match saved {
            Some((revision, raw)) => Ok(miiru_shared::kana::SavedTrainer {
                revision: u64::try_from(revision)?,
                trainer: serde_json::from_str(&raw)?,
            }),
            None => Ok(miiru_shared::kana::SavedTrainer::default()),
        }
    }

    pub fn save_kana_trainer(&self, mut saved: miiru_shared::kana::SavedTrainer) -> Result<Option<u64>> {
        saved.trainer.normalize();
        let raw = serde_json::to_string(&saved.trainer)?;
        let conn = self.conn.lock();
        let revision: Option<i64> = conn.query_row(
            "INSERT INTO kana_trainer (user_id, revision, trainer_json)
             SELECT ?1, 1, ?2 WHERE ?3 = 0 OR EXISTS (
                 SELECT 1 FROM kana_trainer WHERE user_id = ?1 AND revision = ?3
             )
             ON CONFLICT(user_id) DO UPDATE SET
                 revision = kana_trainer.revision + 1, trainer_json = excluded.trainer_json
             WHERE kana_trainer.revision = ?3 RETURNING revision",
            params![DEFAULT_USER_ID, raw, i64::try_from(saved.revision)?],
            |row| row.get(0),
        ).optional()?;
        Ok(revision.map(u64::try_from).transpose()?)
    }

    pub fn get_grammar_trainer(&self) -> Result<miiru_shared::grammar::SavedGrammarTrainer> {
        let conn = self.conn.lock();
        let saved = conn
            .query_row(
                "SELECT revision, trainer_json FROM grammar_trainer WHERE user_id = ?1",
                [DEFAULT_USER_ID],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        match saved {
            Some((revision, raw)) => Ok(miiru_shared::grammar::SavedGrammarTrainer {
                revision: u64::try_from(revision)?,
                trainer: serde_json::from_str(&raw)?,
            }),
            None => Ok(miiru_shared::grammar::SavedGrammarTrainer::default()),
        }
    }

    pub fn save_grammar_trainer(
        &self,
        mut saved: miiru_shared::grammar::SavedGrammarTrainer,
    ) -> Result<Option<u64>> {
        saved.trainer.normalize();
        let raw = serde_json::to_string(&saved.trainer)?;
        let conn = self.conn.lock();
        let revision: Option<i64> = conn
            .query_row(
                "INSERT INTO grammar_trainer (user_id, revision, trainer_json)
                 SELECT ?1, 1, ?2 WHERE ?3 = 0 OR EXISTS (
                     SELECT 1 FROM grammar_trainer WHERE user_id = ?1 AND revision = ?3
                 )
                 ON CONFLICT(user_id) DO UPDATE SET
                     revision = grammar_trainer.revision + 1, trainer_json = excluded.trainer_json
                 WHERE grammar_trainer.revision = ?3 RETURNING revision",
                params![DEFAULT_USER_ID, raw, i64::try_from(saved.revision)?],
                |row| row.get(0),
            )
            .optional()?;
        Ok(revision.map(u64::try_from).transpose()?)
    }

    pub fn get_conjugation_trainer(
        &self,
    ) -> Result<miiru_shared::conjugation::SavedConjugationTrainer> {
        let conn = self.conn.lock();
        let saved = conn
            .query_row(
                "SELECT revision, trainer_json FROM conjugation_trainer WHERE user_id = ?1",
                [DEFAULT_USER_ID],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        match saved {
            Some((revision, raw)) => {
                let mut trainer: miiru_shared::conjugation::ConjugationTrainer =
                    serde_json::from_str(&raw)?;
                trainer.normalize();
                Ok(miiru_shared::conjugation::SavedConjugationTrainer {
                    revision: u64::try_from(revision)?,
                    trainer,
                })
            }
            None => Ok(miiru_shared::conjugation::SavedConjugationTrainer::default()),
        }
    }

    pub fn save_conjugation_trainer(
        &self,
        mut saved: miiru_shared::conjugation::SavedConjugationTrainer,
    ) -> Result<Option<u64>> {
        saved.trainer.normalize();
        let raw = serde_json::to_string(&saved.trainer)?;
        let conn = self.conn.lock();
        let revision: Option<i64> = conn
            .query_row(
                "INSERT INTO conjugation_trainer (user_id, revision, trainer_json)
                 SELECT ?1, 1, ?2 WHERE ?3 = 0 OR EXISTS (
                     SELECT 1 FROM conjugation_trainer WHERE user_id = ?1 AND revision = ?3
                 )
                 ON CONFLICT(user_id) DO UPDATE SET
                     revision = conjugation_trainer.revision + 1, trainer_json = excluded.trainer_json
                 WHERE conjugation_trainer.revision = ?3 RETURNING revision",
                params![DEFAULT_USER_ID, raw, i64::try_from(saved.revision)?],
                |row| row.get(0),
            )
            .optional()?;
        Ok(revision.map(u64::try_from).transpose()?)
    }

    pub fn restore_conjugation_trainer(
        &self,
        mut trainer: miiru_shared::conjugation::ConjugationTrainer,
    ) -> Result<()> {
        trainer.normalize();
        let raw = serde_json::to_string(&trainer)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO conjugation_trainer (user_id, revision, trainer_json)
             VALUES (?1, 1, ?2)
             ON CONFLICT(user_id) DO UPDATE SET
                 revision = conjugation_trainer.revision + 1,
                 trainer_json = excluded.trainer_json",
            params![DEFAULT_USER_ID, raw],
        )?;
        Ok(())
    }

    pub fn get_conjugation_anki_cache(
        &self,
    ) -> Result<Vec<miiru_shared::conjugation::ConjugationWord>> {
        let conn = self.conn.lock();
        let raw: Option<String> = conn
            .query_row(
                "SELECT words_json FROM conjugation_anki_cache WHERE user_id = ?1",
                [DEFAULT_USER_ID],
                |row| row.get(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(serde_json::from_str(&s).unwrap_or_default()),
            None => Ok(Vec::new()),
        }
    }

    pub fn save_conjugation_anki_cache(
        &self,
        words: &[miiru_shared::conjugation::ConjugationWord],
    ) -> Result<()> {
        let raw = serde_json::to_string(words)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO conjugation_anki_cache (user_id, words_json, updated_at)
             VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
             ON CONFLICT(user_id) DO UPDATE SET
                 words_json = excluded.words_json,
                 updated_at = excluded.updated_at",
            params![DEFAULT_USER_ID, raw],
        )?;
        Ok(())
    }

    pub fn subtitle_sessions_fingerprint(&self) -> Result<(i64, String)> {
        let conn = self.conn.lock();
        let fp = conn.query_row(
            "SELECT COUNT(*), COALESCE(MAX(updated_at), '')
             FROM watch_sessions
             WHERE user_id = ?1 AND subtitle_track_json IS NOT NULL",
            [DEFAULT_USER_ID],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )?;
        Ok(fp)
    }

    pub fn list_subtitle_session_fingerprints(
        &self,
        limit: usize,
    ) -> Result<Vec<(String, usize, String)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT info_hash, file_id,
                    COALESCE(subtitle_revision, '') || ':' || LENGTH(subtitle_track_json) || ':' || updated_at
             FROM watch_sessions
             WHERE user_id = ?1 AND subtitle_track_json IS NOT NULL AND subtitle_track_json != ''
             ORDER BY updated_at DESC, id DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![DEFAULT_USER_ID, limit as i64], |row| {
            let file_id: i64 = row.get(1)?;
            Ok((
                row.get::<_, String>(0)?,
                file_id.max(0) as usize,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_subtitle_session_by_key(
        &self,
        info_hash: &str,
        file_id: usize,
    ) -> Result<Option<SubtitleSessionRow>> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT info_hash, torrent_title, file_id, file_name, magnet_or_url,
                    subtitle_track_json, subtitle_offset_ms
             FROM watch_sessions
             WHERE user_id = ?1 AND info_hash = ?2 AND file_id = ?3
               AND subtitle_track_json IS NOT NULL AND subtitle_track_json != ''",
            params![DEFAULT_USER_ID, info_hash, file_id as i64],
            |row| {
                let fid: i64 = row.get(2)?;
                Ok(SubtitleSessionRow {
                    info_hash: row.get(0)?,
                    torrent_title: row.get(1)?,
                    file_id: fid.max(0) as usize,
                    file_name: row.get(3)?,
                    magnet_or_url: row.get(4)?,
                    subtitle_track_json: row.get(5)?,
                    subtitle_offset_ms: row.get(6)?,
                })
            },
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn load_episode_readiness_cache(
        &self,
    ) -> Result<
        std::collections::HashMap<
            (String, usize),
            (String, String, String, miiru_shared::EpisodeReadiness),
        >,
    > {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT info_hash, file_id, subtitle_fingerprint, vocab_sig, grammar_sig,
                    total_words, known_words, known_pct, learning_grammar_count
             FROM episode_readiness_cache
             WHERE user_id = ?1",
        )?;
        let rows = stmt.query_map(params![DEFAULT_USER_ID], |row| {
            let info_hash: String = row.get(0)?;
            let file_id = row.get::<_, i64>(1)?.max(0) as usize;
            let fp: String = row.get(2)?;
            let vocab_sig: String = row.get(3)?;
            let grammar_sig: String = row.get(4)?;
            let total_words = row.get::<_, i64>(5)?.max(0) as u32;
            let known_words = row.get::<_, i64>(6)?.max(0) as u32;
            let known_pct = row.get::<_, i64>(7)?.clamp(0, 100) as u8;
            let learning_grammar_count = row.get::<_, i64>(8)?.max(0) as u32;
            Ok((
                (info_hash.clone(), file_id),
                (
                    fp,
                    vocab_sig,
                    grammar_sig,
                    miiru_shared::EpisodeReadiness {
                        info_hash,
                        file_id,
                        total_words,
                        known_words,
                        known_pct,
                        learning_grammar_count,
                    },
                ),
            ))
        })?;
        let mut out = std::collections::HashMap::new();
        for row in rows {
            let (k, v) = row?;
            out.insert(k, v);
        }
        Ok(out)
    }

    pub fn upsert_episode_readiness_cache(
        &self,
        subtitle_fingerprint: &str,
        vocab_sig: &str,
        grammar_sig: &str,
        item: &miiru_shared::EpisodeReadiness,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO episode_readiness_cache (
                user_id, info_hash, file_id, subtitle_fingerprint, vocab_sig, grammar_sig,
                total_words, known_words, known_pct, learning_grammar_count
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(user_id, info_hash, file_id) DO UPDATE SET
                subtitle_fingerprint = excluded.subtitle_fingerprint,
                vocab_sig = excluded.vocab_sig,
                grammar_sig = excluded.grammar_sig,
                total_words = excluded.total_words,
                known_words = excluded.known_words,
                known_pct = excluded.known_pct,
                learning_grammar_count = excluded.learning_grammar_count",
            params![
                DEFAULT_USER_ID,
                item.info_hash,
                item.file_id as i64,
                subtitle_fingerprint,
                vocab_sig,
                grammar_sig,
                i64::from(item.total_words),
                i64::from(item.known_words),
                i64::from(item.known_pct),
                i64::from(item.learning_grammar_count),
            ],
        )?;
        Ok(())
    }

    pub fn load_subtitle_grammar_index(
        &self,
    ) -> Result<
        std::collections::HashMap<(String, usize), (String, std::collections::BTreeMap<String, u32>)>,
    > {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT info_hash, file_id, subtitle_fingerprint, counts_json
             FROM subtitle_grammar_index
             WHERE user_id = ?1",
        )?;
        let rows = stmt.query_map(params![DEFAULT_USER_ID], |row| {
            let info_hash: String = row.get(0)?;
            let file_id: i64 = row.get(1)?;
            let fp: String = row.get(2)?;
            let raw: String = row.get(3)?;
            Ok((info_hash, file_id.max(0) as usize, fp, raw))
        })?;
        let mut out = std::collections::HashMap::new();
        for row in rows {
            let (info_hash, file_id, fp, raw) = row?;
            if let Ok(counts) =
                serde_json::from_str::<std::collections::BTreeMap<String, u32>>(&raw)
            {
                out.insert((info_hash, file_id), (fp, counts));
            }
        }
        Ok(out)
    }

    pub fn upsert_subtitle_grammar_index(
        &self,
        info_hash: &str,
        file_id: usize,
        fingerprint: &str,
        counts: &std::collections::BTreeMap<String, u32>,
    ) -> Result<()> {
        let raw = serde_json::to_string(counts)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO subtitle_grammar_index (user_id, info_hash, file_id, subtitle_fingerprint, counts_json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(user_id, info_hash, file_id) DO UPDATE SET
               subtitle_fingerprint = excluded.subtitle_fingerprint,
               counts_json = excluded.counts_json",
            params![DEFAULT_USER_ID, info_hash, file_id as i64, fingerprint, raw],
        )?;
        Ok(())
    }

    pub fn mark_sync_dirty(&self, category: &str) -> Result<bool> {
        let config = self.get_settings(None)?.shinchoku;
        if !config.is_configured() || !config.sync.category_enabled(category) {
            return Ok(false);
        }
        let destination = config.destination();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO shinchoku_sync_state (destination, category, remote_revision, dirty)
             VALUES (?1, ?2, 0, 1)
             ON CONFLICT(destination, category) DO UPDATE SET dirty = 1",
            params![destination, category],
        )?;
        Ok(true)
    }

    pub fn sync_category_meta(
        &self,
        destination: &str,
        category: &str,
    ) -> Result<(i64, bool, Option<String>, Option<String>)> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT remote_revision, dirty, last_synced_at, last_error
                 FROM shinchoku_sync_state
                 WHERE destination = ?1 AND category = ?2",
                params![destination, category],
                |row| {
                    let rev: i64 = row.get(0)?;
                    let dirty: i64 = row.get(1)?;
                    Ok((rev, dirty != 0, row.get(2)?, row.get(3)?))
                },
            )
            .optional()?;
        Ok(row.unwrap_or((0, false, None, None)))
    }

    pub fn record_sync_ok(
        &self,
        destination: &str,
        category: &str,
        remote_revision: i64,
        synced_at: &str,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO shinchoku_sync_state (destination, category, remote_revision, dirty, last_synced_at, last_error)
             VALUES (?1, ?2, ?3, 0, ?4, NULL)
             ON CONFLICT(destination, category) DO UPDATE SET
               remote_revision = MAX(remote_revision, excluded.remote_revision),
               dirty = 0,
               last_synced_at = excluded.last_synced_at,
               last_error = NULL",
            params![destination, category, remote_revision, synced_at],
        )?;
        Ok(())
    }

    pub fn record_sync_error(
        &self,
        destination: &str,
        category: &str,
        error: &str,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO shinchoku_sync_state (destination, category, remote_revision, dirty, last_error)
             VALUES (?1, ?2, 0, 1, ?3)
             ON CONFLICT(destination, category) DO UPDATE SET
               last_error = excluded.last_error",
            params![destination, category, error],
        )?;
        Ok(())
    }

    pub fn get_sync_status(
        &self,
        config: &ShinchokuConfig,
        syncing: bool,
    ) -> Result<ShinchokuSyncStatus> {
        let enabled = config.is_configured() && config.sync.any_enabled();
        if !config.is_configured() {
            return Ok(ShinchokuSyncStatus {
                enabled: false,
                syncing: false,
                pending_categories: Vec::new(),
                last_synced_at: None,
                last_error: None,
            });
        }
        let destination = config.destination();
        let mut pending_categories = Vec::new();
        let mut last_synced_at: Option<String> = None;
        let mut last_error: Option<String> = None;
        for cat in ["library", "mining", "study"] {
            if !config.sync.category_enabled(cat) {
                continue;
            }
            let (_, dirty, synced, err) = self.sync_category_meta(&destination, cat)?;
            if dirty {
                pending_categories.push(cat.to_owned());
            }
            if let Some(ts) = synced
                && last_synced_at.as_deref().is_none_or(|cur| ts.as_str() > cur)
            {
                last_synced_at = Some(ts);
            }
            if last_error.is_none() && err.is_some() {
                last_error = err;
            }
        }
        Ok(ShinchokuSyncStatus {
            enabled,
            syncing,
            pending_categories,
            last_synced_at,
            last_error,
        })
    }

    pub fn export_library_sync(&self) -> Result<LibrarySyncPayload> {
        let conn = self.conn.lock();
        let mut s_stmt = conn.prepare(
            "SELECT info_hash, torrent_title, file_id, file_name, magnet_or_url,
                    position_sec, duration_sec, playback_rate, is_playing,
                    subtitle_offset_ms, secondary_subtitle_offset_ms, updated_at
             FROM watch_sessions
             WHERE user_id = ?1
             ORDER BY updated_at DESC
             LIMIT 200",
        )?;
        let sessions = s_stmt
            .query_map(params![DEFAULT_USER_ID], |row| {
                let fid: i64 = row.get(2)?;
                let playing: i64 = row.get(8)?;
                Ok(SyncedWatchSession {
                    info_hash: row.get(0)?,
                    torrent_title: row.get(1)?,
                    file_id: fid.max(0) as usize,
                    file_name: row.get(3)?,
                    magnet_or_url: row.get(4)?,
                    position_sec: row.get(5)?,
                    duration_sec: row.get(6)?,
                    playback_rate: row.get(7)?,
                    is_playing: playing != 0,
                    subtitle_offset_ms: row.get(9)?,
                    secondary_subtitle_offset_ms: row.get(10)?,
                    updated_at: row.get(11)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut f_stmt = conn.prepare(
            "SELECT anime_key, anime_title, torrent_title, magnet_or_url, tracker_id,
                    page_url, size_formatted, cover_url, created_at
             FROM favourites
             WHERE user_id = ?1
             ORDER BY created_at DESC",
        )?;
        let favourites = f_stmt
            .query_map(params![DEFAULT_USER_ID], |row| {
                Ok(SyncedFavourite {
                    anime_key: row.get(0)?,
                    anime_title: row.get(1)?,
                    torrent_title: row.get(2)?,
                    magnet_or_url: row.get(3)?,
                    tracker_id: row.get(4)?,
                    page_url: row.get(5)?,
                    size_formatted: row.get(6)?,
                    cover_url: row.get(7)?,
                    created_at: row.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(LibrarySyncPayload {
            sessions,
            favourites,
        })
    }

    pub fn apply_library_sync(&self, payload: &LibrarySyncPayload) -> Result<()> {
        let conn = self.conn.lock();
        for s in &payload.sessions {
            conn.execute(
                "INSERT INTO watch_sessions (
                    user_id, info_hash, torrent_title, file_id, file_name, magnet_or_url,
                    position_sec, duration_sec, playback_rate, is_playing,
                    subtitle_offset_ms, secondary_subtitle_offset_ms, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(user_id, info_hash, file_id) DO UPDATE SET
                    torrent_title = excluded.torrent_title,
                    file_name = excluded.file_name,
                    magnet_or_url = excluded.magnet_or_url,
                    position_sec = excluded.position_sec,
                    duration_sec = excluded.duration_sec,
                    playback_rate = excluded.playback_rate,
                    is_playing = excluded.is_playing,
                    subtitle_offset_ms = excluded.subtitle_offset_ms,
                    secondary_subtitle_offset_ms = excluded.secondary_subtitle_offset_ms,
                    updated_at = excluded.updated_at
                 WHERE excluded.updated_at > watch_sessions.updated_at",
                params![
                    DEFAULT_USER_ID,
                    s.info_hash,
                    s.torrent_title,
                    s.file_id as i64,
                    s.file_name,
                    s.magnet_or_url,
                    s.position_sec,
                    s.duration_sec,
                    s.playback_rate,
                    i64::from(s.is_playing),
                    s.subtitle_offset_ms,
                    s.secondary_subtitle_offset_ms,
                    s.updated_at,
                ],
            )?;
        }
        for f in &payload.favourites {
            conn.execute(
                "INSERT INTO favourites (
                    user_id, anime_key, anime_title, torrent_title, magnet_or_url,
                    tracker_id, page_url, size_formatted, cover_url, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(user_id, anime_key) DO UPDATE SET
                    anime_title = excluded.anime_title,
                    torrent_title = excluded.torrent_title,
                    magnet_or_url = excluded.magnet_or_url,
                    tracker_id = excluded.tracker_id,
                    page_url = excluded.page_url,
                    size_formatted = excluded.size_formatted,
                    cover_url = COALESCE(excluded.cover_url, favourites.cover_url),
                    created_at = excluded.created_at
                 WHERE excluded.created_at > favourites.created_at",
                params![
                    DEFAULT_USER_ID,
                    f.anime_key,
                    f.anime_title,
                    f.torrent_title,
                    f.magnet_or_url,
                    f.tracker_id,
                    f.page_url,
                    f.size_formatted,
                    f.cover_url,
                    f.created_at,
                ],
            )?;
        }
        Ok(())
    }

    pub fn export_mining_sync(&self) -> Result<MiningSyncPayload> {
        let mined_words = self.list_mined_words(None, None, None, None)?;
        let bookmarks = self.list_bookmarked_cues(None, None, None, None)?;
        Ok(MiningSyncPayload {
            mined_words,
            bookmarks,
        })
    }

    pub fn apply_mining_sync(&self, payload: &MiningSyncPayload) -> Result<()> {
        let conn = self.conn.lock();
        for w in &payload.mined_words {
            conn.execute(
                "INSERT INTO mined_words (
                    user_id, anime_key, anime_title, info_hash, file_id, file_name,
                    episode_number, note_id, word, reading, sentence, timestamp_ms, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(user_id, note_id) DO NOTHING",
                params![
                    DEFAULT_USER_ID,
                    w.anime_key,
                    w.anime_title,
                    w.info_hash,
                    w.file_id as i64,
                    w.file_name,
                    w.episode_number.map(i64::from),
                    w.note_id as i64,
                    w.word,
                    w.reading,
                    w.sentence,
                    w.timestamp_ms as i64,
                    w.created_at,
                ],
            )?;
        }
        for b in &payload.bookmarks {
            conn.execute(
                "INSERT INTO bookmarked_cues (
                    user_id, anime_key, anime_title, info_hash, torrent_title, file_id, file_name,
                    episode_number, start_ms, end_ms, timestamp_ms, sentence, secondary_text, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                 ON CONFLICT(user_id, info_hash, file_id, start_ms, sentence) DO NOTHING",
                params![
                    DEFAULT_USER_ID,
                    b.anime_key,
                    b.anime_title,
                    b.info_hash,
                    b.torrent_title,
                    b.file_id as i64,
                    b.file_name,
                    b.episode_number.map(i64::from),
                    b.start_ms as i64,
                    b.end_ms as i64,
                    b.timestamp_ms as i64,
                    b.sentence,
                    b.secondary_text,
                    b.created_at,
                ],
            )?;
        }
        Ok(())
    }

    pub fn export_study_sync(&self) -> Result<StudySyncPayload> {
        let grammar = self.get_grammar_trainer()?.trainer;
        let kana = self.get_kana_trainer()?.trainer;
        let conjugation = self.get_conjugation_trainer()?.trainer;
        Ok(StudySyncPayload {
            grammar,
            kana,
            conjugation,
            updated_at_ms: chrono::Utc::now().timestamp_millis(),
        })
    }

    pub fn apply_study_sync(&self, payload: &StudySyncPayload) -> Result<()> {
        let mut g_saved = self.get_grammar_trainer()?;
        g_saved.trainer = payload.grammar.clone();
        let _ = self.save_grammar_trainer(g_saved)?;

        let mut k_saved = self.get_kana_trainer()?;
        k_saved.trainer = payload.kana.clone();
        let _ = self.save_kana_trainer(k_saved)?;

        let mut c_saved = self.get_conjugation_trainer()?;
        c_saved.trainer = payload.conjugation.clone();
        let _ = self.save_conjugation_trainer(c_saved)?;
        Ok(())
    }

    pub fn save_settings(
        &self,
        user_id: Option<&str>,
        mut settings: AppSettings,
        mut trainer: Option<miiru_shared::kana::Trainer>,
        mut grammar_trainer: Option<miiru_shared::grammar::GrammarTrainerState>,
    ) -> Result<AppSettings> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        // Guard against an uninitialized client accidentally pushing `AppSettings::default()`
        // before its initial `GET /api/settings` finished.
        if settings.watch_together.client_id.trim().is_empty()
            && settings.subtitles.jimaku_api_key.trim().is_empty()
            && let Ok(existing) = self.get_settings(Some(uid))
        {
            if !existing.subtitles.jimaku_api_key.trim().is_empty() {
                settings.subtitles.jimaku_api_key = existing.subtitles.jimaku_api_key;
            }
            if !existing.watch_together.client_id.trim().is_empty() {
                settings.watch_together.client_id = existing.watch_together.client_id;
            }
            if !existing.watch_together.api_key.trim().is_empty() && settings.watch_together.api_key.is_empty()
            {
                settings.watch_together.api_key = existing.watch_together.api_key;
                settings.watch_together.url = existing.watch_together.url;
            }
            if !existing.shinchoku.password.is_empty() && settings.shinchoku.password.is_empty() {
                settings.shinchoku = existing.shinchoku;
            }
        }
        ensure_builtin_trackers(&mut settings.trackers);
        if settings.watch_together.client_id.trim().is_empty() {
            settings.watch_together.client_id = generate_client_id();
        }
        let json = serde_json::to_string(&settings)?;
        let mut conn = self.conn.lock();
        let transaction = conn.transaction()?;
        transaction.execute(
            "INSERT OR IGNORE INTO users (id, display_name) VALUES (?1, ?2)",
            params![uid, uid],
        )?;
        transaction.execute(
            r#"
            INSERT INTO user_settings (user_id, settings_json, updated_at)
            VALUES (?1, ?2, datetime('now'))
            ON CONFLICT(user_id) DO UPDATE SET
                settings_json = excluded.settings_json,
                updated_at = datetime('now')
            "#,
            params![uid, json],
        )?;
        if let Some(trainer) = trainer.as_mut() {
            trainer.normalize();
            transaction.execute(
                "INSERT INTO kana_trainer (user_id, revision, trainer_json) VALUES (?1, 1, ?2)
                 ON CONFLICT(user_id) DO UPDATE SET revision = kana_trainer.revision + 1,
                     trainer_json = excluded.trainer_json",
                params![uid, serde_json::to_string(trainer)?],
            )?;
        }
        if let Some(grammar) = grammar_trainer.as_mut() {
            grammar.normalize();
            transaction.execute(
                "INSERT INTO grammar_trainer (user_id, revision, trainer_json) VALUES (?1, 1, ?2)
                 ON CONFLICT(user_id) DO UPDATE SET revision = grammar_trainer.revision + 1,
                     trainer_json = excluded.trainer_json",
                params![uid, serde_json::to_string(grammar)?],
            )?;
        }
        transaction.commit()?;
        Ok(settings)
    }

    #[cfg(test)]
    pub fn upsert_playback_heartbeat(&self, hb: &PlaybackHeartbeat) -> Result<WatchSessionRecord> {
        self.save_playback_heartbeat(hb, None)?
            .context("legacy playback heartbeat always writes a session")
    }

    pub fn save_playback_heartbeat(
        &self,
        hb: &PlaybackHeartbeat,
        sync: Option<&PlaybackSubtitleSync>,
    ) -> Result<Option<WatchSessionRecord>> {
        let uid = hb.user_id.as_deref().unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        let reuse = matches!(sync, Some(PlaybackSubtitleSync::Reuse(_)));
        if let Some(PlaybackSubtitleSync::Reuse(revision)) = sync {
            let updated = conn.execute(
                "UPDATE watch_sessions SET torrent_title = ?5, file_name = ?6,
                    magnet_or_url = ?7, position_sec = ?8,
                    duration_sec = CASE WHEN ?9 > 0 THEN ?9 ELSE duration_sec END,
                    playback_rate = ?10, is_playing = ?11, subtitle_offset_ms = ?12,
                    secondary_subtitle_offset_ms = ?13,
                    updated_at = strftime('%Y-%m-%d %H:%M:%f', 'now')
                 WHERE user_id = ?1 AND info_hash = ?2 AND file_id = ?3 AND subtitle_revision = ?4",
                params![
                    uid, hb.info_hash, hb.file_id as i64, revision, hb.torrent_title,
                    hb.file_name, hb.magnet_or_url, hb.position_sec, hb.duration_sec,
                    hb.playback_rate, i64::from(hb.is_playing), hb.subtitle_offset_ms,
                    hb.secondary_subtitle_offset_ms,
                ],
            )?;
            if updated == 0 {
                return Ok(None);
            }
        } else {
            let revision = match sync {
                Some(PlaybackSubtitleSync::Full(revision)) => Some(revision.as_str()),
                _ => None,
            };
            let subtitle_track_json = hb
                .subtitle_track_data
                .as_ref()
                .and_then(|t| serde_json::to_string(t).ok());
            let secondary_subtitle_track_json = hb
                .secondary_subtitle_track_data
                .as_ref()
                .and_then(|t| serde_json::to_string(t).ok());
            conn.execute(
                "INSERT OR IGNORE INTO users (id, display_name) VALUES (?1, ?2)",
                params![uid, uid],
            )?;
            conn.execute(
                r#"
                INSERT INTO watch_sessions (
                    user_id, info_hash, torrent_title, file_id, file_name,
                    magnet_or_url, position_sec, duration_sec, playback_rate,
                    is_playing, subtitle_track, subtitle_track_json, subtitle_offset_ms,
                    secondary_subtitle_track, secondary_subtitle_track_json, secondary_subtitle_offset_ms,
                    subtitle_revision, updated_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, strftime('%Y-%m-%d %H:%M:%f', 'now'))
                ON CONFLICT(user_id, info_hash, file_id) DO UPDATE SET
                    torrent_title = excluded.torrent_title,
                    file_name = excluded.file_name,
                    magnet_or_url = excluded.magnet_or_url,
                    position_sec = excluded.position_sec,
                    duration_sec = CASE
                        WHEN excluded.duration_sec > 0 THEN excluded.duration_sec
                        ELSE watch_sessions.duration_sec
                    END,
                    playback_rate = excluded.playback_rate,
                    is_playing = excluded.is_playing,
                    subtitle_track = COALESCE(excluded.subtitle_track, watch_sessions.subtitle_track),
                    subtitle_track_json = COALESCE(excluded.subtitle_track_json, watch_sessions.subtitle_track_json),
                    subtitle_offset_ms = excluded.subtitle_offset_ms,
                    secondary_subtitle_track = excluded.secondary_subtitle_track,
                    secondary_subtitle_track_json = excluded.secondary_subtitle_track_json,
                    secondary_subtitle_offset_ms = excluded.secondary_subtitle_offset_ms,
                    subtitle_revision = excluded.subtitle_revision,
                    updated_at = strftime('%Y-%m-%d %H:%M:%f', 'now')
                "#,
                params![
                    uid,
                    hb.info_hash,
                    hb.torrent_title,
                    hb.file_id as i64,
                    hb.file_name,
                    hb.magnet_or_url,
                    hb.position_sec,
                    hb.duration_sec,
                    hb.playback_rate,
                    if hb.is_playing { 1i64 } else { 0i64 },
                    hb.subtitle_track,
                    subtitle_track_json,
                    hb.subtitle_offset_ms,
                    hb.secondary_subtitle_track,
                    secondary_subtitle_track_json,
                    hb.secondary_subtitle_offset_ms,
                    revision,
                ],
            )?;

        }

        let mut rec = conn.query_row(
            r#"
            SELECT id, user_id, info_hash, torrent_title, file_id, file_name,
                   magnet_or_url, position_sec, duration_sec, playback_rate,
                   is_playing, subtitle_track, CASE WHEN ?4 THEN NULL ELSE subtitle_track_json END, subtitle_offset_ms,
                   secondary_subtitle_track, CASE WHEN ?4 THEN NULL ELSE secondary_subtitle_track_json END, secondary_subtitle_offset_ms,
                   updated_at
            FROM watch_sessions
            WHERE user_id = ?1 AND info_hash = ?2 AND file_id = ?3
            "#,
            params![uid, hb.info_hash, hb.file_id as i64, reuse],
            row_to_watch_session,
        )?;
        attach_session_metadata(&conn, &mut rec)?;
        Ok(Some(rec))
    }

    pub fn get_watch_session(
        &self,
        user_id: Option<&str>,
        info_hash: &str,
        file_id: usize,
    ) -> Result<Option<WatchSessionRecord>> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        Self::episode_session(&conn, uid, info_hash, file_id)
    }

    fn episode_session(
        conn: &Connection,
        uid: &str,
        info_hash: &str,
        file_id: usize,
    ) -> Result<Option<WatchSessionRecord>> {
        let mut rec = conn
            .query_row(
                r#"
                SELECT id, user_id, info_hash, torrent_title, file_id, file_name,
                       magnet_or_url, position_sec, duration_sec, playback_rate,
                       is_playing, subtitle_track, subtitle_track_json, subtitle_offset_ms,
                       secondary_subtitle_track, secondary_subtitle_track_json, secondary_subtitle_offset_ms,
                       updated_at
                FROM watch_sessions
                WHERE user_id = ?1 AND info_hash = ?2 AND file_id = ?3
                "#,
                params![uid, info_hash, file_id as i64],
                row_to_watch_session,
            )
            .optional()?;
        if let Some(ref mut r) = rec {
            attach_session_metadata(conn, r)?;
        }
        Ok(rec)
    }

    fn resume_episode(
        conn: &Connection,
        uid: &str,
        row: &rusqlite::Row<'_>,
    ) -> Result<WatchSessionRecord> {
        if miiru_shared::is_bonus_video(row.get_ref(5)?.as_str()?) {
            let hash = row.get_ref(2)?.as_str()?;
            let mut stmt = conn.prepare_cached(
                "SELECT file_id, file_name FROM watch_sessions
                 WHERE user_id = ?1 AND info_hash = ?2 AND position_sec > 0
                   AND updated_at >= datetime('now', '-14 days')
                 ORDER BY updated_at DESC, id DESC",
            )?;
            let mut candidates = stmt.query(params![uid, hash])?;
            while let Some(candidate) = candidates.next()? {
                let file_id = candidate.get::<_, i64>(0)?.try_into()?;
                if !miiru_shared::is_bonus_video(candidate.get_ref(1)?.as_str()?)
                    && let Some(main) = Self::episode_session(conn, uid, hash, file_id)?
                {
                    return Ok(main);
                }
            }
        }
        let mut rec = row_to_watch_session(row)?;
        attach_session_metadata(conn, &mut rec)?;
        Ok(rec)
    }

    pub fn list_watch_sessions(&self, user_id: Option<&str>) -> Result<Vec<WatchSessionRecord>> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, user_id, info_hash, torrent_title, file_id, file_name,
                   magnet_or_url, position_sec, duration_sec, playback_rate,
                   is_playing, subtitle_track, subtitle_track_json, subtitle_offset_ms,
                   secondary_subtitle_track, secondary_subtitle_track_json, secondary_subtitle_offset_ms,
                   updated_at
            FROM watch_sessions
            WHERE user_id = ?1
            ORDER BY updated_at DESC, id DESC
            "#,
        )?;
        let mut rows = stmt.query(params![uid])?;
        let mut seen_hashes = HashSet::new();
        let mut seen_names = HashSet::new();
        let mut grouped = Vec::new();
        while let Some(row) = rows.next()? {
            let hash_ok = seen_hashes.insert(row.get::<_, String>(2)?);
            let title = row.get_ref(3)?.as_str()?;
            let name_ok = seen_names.insert(normalize_anime_group_key(title));
            if hash_ok && name_ok {
                grouped.push(Self::resume_episode(&conn, uid, row)?);
                if grouped.len() >= 24 {
                    break;
                }
            }
        }
        Ok(grouped)
    }

    pub fn latest_watched_episodes(&self) -> Result<std::collections::BTreeMap<String, u32>> {
        let conn = self.conn.lock();
        let mut stmt =
            conn.prepare("SELECT torrent_title, file_name FROM watch_sessions WHERE user_id = ?1")?;
        let titles = stmt.query_map(params![DEFAULT_USER_ID], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut episodes = std::collections::BTreeMap::<String, u32>::new();
        for result in titles {
            let (title, filename) = result?;
            if let Some(ep) = miiru_shared::parse_episode_number(&filename) {
                let watched = episodes
                    .entry(normalize_anime_group_key(&title))
                    .or_default();
                *watched = (*watched).max(ep);
            }
        }
        Ok(episodes)
    }

    /// Deletes the anime group (all episode records sharing the same `info_hash`
    /// or normalized anime title as `session_id`).
    pub fn delete_watch_session(&self, user_id: Option<&str>, session_id: i64) -> Result<()> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        let target: Option<(String, String)> = conn
            .query_row(
                "SELECT info_hash, torrent_title FROM watch_sessions WHERE id = ?1 AND user_id = ?2",
                params![session_id, uid],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;

        if let Some((hash, title)) = target {
            let target_key = normalize_anime_group_key(&title);
            let mut stmt = conn.prepare(
                "SELECT id, info_hash, torrent_title FROM watch_sessions WHERE user_id = ?1",
            )?;
            let ids_to_delete: Vec<i64> = stmt
                .query_map(params![uid], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?
                .filter_map(|res| res.ok())
                .filter(|(_, r_hash, r_title)| {
                    r_hash == &hash || normalize_anime_group_key(r_title) == target_key
                })
                .map(|(id, _, _)| id)
                .collect();

            for id in ids_to_delete {
                conn.execute(
                    "DELETE FROM watch_sessions WHERE id = ?1 AND user_id = ?2",
                    params![id, uid],
                )?;
            }
        }
        Ok(())
    }

    pub fn get_cached_anime_metadata(
        &self,
        anime_key: &str,
    ) -> Result<Option<(String, Option<String>)>> {
        let conn = self.conn.lock();
        get_cached_metadata_with_conn(&conn, anime_key)
    }

    pub fn save_cached_anime_metadata(
        &self,
        anime_key: &str,
        anime_title: &str,
        cover_url: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            r#"
            INSERT INTO anime_metadata_cache (anime_key, anime_title, cover_url, updated_at)
            VALUES (?1, ?2, ?3, datetime('now'))
            ON CONFLICT(anime_key) DO UPDATE SET
                anime_title = excluded.anime_title,
                cover_url = COALESCE(excluded.cover_url, anime_metadata_cache.cover_url),
                updated_at = datetime('now')
            "#,
            params![anime_key, anime_title, cover_url],
        )?;
        Ok(())
    }

    pub fn list_favourites(&self, user_id: Option<&str>) -> Result<Vec<FavouriteRecord>> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            r#"
            SELECT f.id, f.user_id, f.anime_key, f.anime_title, f.torrent_title,
                   f.magnet_or_url, f.tracker_id, f.page_url, f.size_formatted,
                   COALESCE(f.cover_url, m.cover_url), f.created_at
            FROM favourites f
            LEFT JOIN anime_metadata_cache m ON m.anime_key = f.anime_key
            WHERE f.user_id = ?1
            ORDER BY f.created_at DESC, f.id DESC
            "#,
        )?;
        let rows = stmt
            .query_map(params![uid], row_to_favourite)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn upsert_favourite(
        &self,
        user_id: Option<&str>,
        req: &UpsertFavouriteRequest,
        anime_title: &str,
        cover_url: Option<&str>,
    ) -> Result<FavouriteRecord> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let anime_key = normalize_anime_group_key(&req.torrent_title);
        let display_title = if anime_title.trim().is_empty() {
            clean_anime_title(&req.torrent_title)
        } else {
            anime_title.to_string()
        };
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR IGNORE INTO users (id, display_name) VALUES (?1, ?2)",
            params![uid, uid],
        )?;
        conn.execute(
            r#"
            INSERT INTO favourites (
                user_id, anime_key, anime_title, torrent_title, magnet_or_url,
                tracker_id, page_url, size_formatted, cover_url, created_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, strftime('%Y-%m-%d %H:%M:%f', 'now'))
            ON CONFLICT(user_id, anime_key) DO UPDATE SET
                anime_title = excluded.anime_title,
                torrent_title = excluded.torrent_title,
                magnet_or_url = excluded.magnet_or_url,
                tracker_id = COALESCE(excluded.tracker_id, favourites.tracker_id),
                page_url = COALESCE(excluded.page_url, favourites.page_url),
                size_formatted = COALESCE(excluded.size_formatted, favourites.size_formatted),
                cover_url = COALESCE(excluded.cover_url, favourites.cover_url),
                created_at = strftime('%Y-%m-%d %H:%M:%f', 'now')
            "#,
            params![
                uid,
                anime_key,
                display_title,
                req.torrent_title,
                req.magnet_or_url,
                req.tracker_id,
                req.page_url,
                req.size_formatted,
                cover_url,
            ],
        )?;

        let rec = conn.query_row(
            r#"
            SELECT id, user_id, anime_key, anime_title, torrent_title,
                   magnet_or_url, tracker_id, page_url, size_formatted, cover_url, created_at
            FROM favourites
            WHERE user_id = ?1 AND anime_key = ?2
            "#,
            params![uid, anime_key],
            row_to_favourite,
        )?;
        Ok(rec)
    }

    pub fn update_favourite_metadata(
        &self,
        id: i64,
        anime_title: &str,
        cover_url: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE favourites SET anime_title = ?2, cover_url = COALESCE(?3, cover_url) WHERE id = ?1",
            params![id, anime_title, cover_url],
        )?;
        Ok(())
    }

    pub fn delete_favourite(&self, user_id: Option<&str>, id: i64) -> Result<()> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM favourites WHERE id = ?1 AND user_id = ?2",
            params![id, uid],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_mined_word(
        &self,
        user_id: Option<&str>,
        anime_key: &str,
        anime_title: &str,
        info_hash: &str,
        file_id: usize,
        file_name: &str,
        episode_number: Option<u32>,
        note_id: u64,
        word: &str,
        reading: Option<&str>,
        sentence: &str,
        timestamp_ms: u64,
        shinchoku: Option<(&ShinchokuConfig, Option<&str>, Option<u32>)>,
    ) -> Result<MinedWordRecord> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let shinchoku =
            shinchoku.filter(|(config, _, _)| config.send_telemetry && config.is_configured());
        let first_capture = if shinchoku.is_some() {
            !tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM mined_words WHERE user_id = ?1 AND note_id = ?2)",
                params![uid, note_id as i64],
                |row| row.get::<_, bool>(0),
            )?
        } else {
            false
        };
        let display_title = get_cached_metadata_with_conn(&tx, anime_key)?
            .map(|(t, _)| t)
            .unwrap_or_else(|| anime_title.to_string());

        tx.execute(
            r#"
            INSERT INTO mined_words (
                user_id, anime_key, anime_title, info_hash, file_id, file_name,
                episode_number, note_id, word, reading, sentence, timestamp_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            ON CONFLICT(user_id, note_id) DO UPDATE SET
                anime_key = excluded.anime_key,
                anime_title = excluded.anime_title,
                info_hash = excluded.info_hash,
                file_id = excluded.file_id,
                file_name = excluded.file_name,
                episode_number = excluded.episode_number,
                word = excluded.word,
                reading = excluded.reading,
                sentence = excluded.sentence,
                timestamp_ms = excluded.timestamp_ms
            "#,
            params![
                uid,
                anime_key,
                display_title,
                info_hash,
                file_id as i64,
                file_name,
                episode_number.map(|e| e as i64),
                note_id as i64,
                word,
                reading,
                sentence,
                timestamp_ms as i64,
            ],
        )?;

        let rec = tx.query_row(
            r#"
            SELECT id, anime_key, anime_title, info_hash, file_id, file_name,
                   episode_number, note_id, word, reading, sentence, timestamp_ms, created_at
            FROM mined_words
            WHERE user_id = ?1 AND note_id = ?2
            "#,
            params![uid, note_id as i64],
            row_to_mined_word,
        )?;
        if let Some((config, source, local_hour)) = shinchoku
            && first_capture
        {
            queue_mined(&tx, config, &rec, source, local_hour)?;
        }
        tx.commit()?;
        Ok(rec)
    }

    pub fn backfill_mined(
        &self,
        config: &ShinchokuConfig,
        records: &[(MinedWordRecord, String)],
    ) -> Result<usize> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let mut count = 0;
        for (record, url) in records {
            count += usize::from(queue_mined(&tx, config, record, Some(url), None)?);
        }
        tx.commit()?;
        Ok(count)
    }

    pub fn cached_cast(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.lock().query_row(
            "SELECT payload FROM episode_cast_cache WHERE anime_key = ?1 AND expires_at > unixepoch()",
            [key], |row| row.get(0),
        ).optional()?)
    }

    pub fn cache_cast(&self, key: &str, payload: &str) -> Result<()> {
        self.conn.lock().execute(
            "INSERT OR REPLACE INTO episode_cast_cache VALUES (?1, ?2, unixepoch() + 604800)",
            params![key, payload],
        )?;
        Ok(())
    }

    pub fn save_coverage(
        &self,
        key: &str,
        episode: &str,
        at: i64,
        known: u32,
        total: u32,
    ) -> Result<()> {
        self.conn.lock().execute(
            "INSERT INTO episode_vocabulary_coverage VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(anime_key, episode_key) DO UPDATE SET
                captured_at = excluded.captured_at, known = excluded.known, total = excluded.total
             WHERE excluded.captured_at > episode_vocabulary_coverage.captured_at",
            params![key, episode, at, known, total],
        )?;
        Ok(())
    }

    pub fn vocabulary_coverage(&self) -> Result<Vec<miiru_shared::shinchoku::VocabularyCoverage>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT anime_key, sum(known), sum(total)
            FROM episode_vocabulary_coverage GROUP BY anime_key",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(miiru_shared::shinchoku::VocabularyCoverage {
                anime_key: row.get(0)?,
                known: row.get::<_, i64>(1)? as u64,
                total: row.get::<_, i64>(2)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn queue_telemetry_batch(
        &self,
        config: &ShinchokuConfig,
        events: &[(String, serde_json::Value)],
    ) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let destination = config.destination();
        {
            let mut insert = tx.prepare(
                "INSERT INTO shinchoku_outbox (destination, external_id, is_metric, payload)
                 VALUES (?1, ?2, 0, ?3)
                 ON CONFLICT(destination, external_id, is_metric) DO NOTHING",
            )?;
            for (id, payload) in events {
                insert.execute(params![destination, id, payload.to_string()])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn queue_shinchoku(
        &self,
        config: &ShinchokuConfig,
        external_id: &str,
        entries: &[(bool, serde_json::Value)],
    ) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let destination = config.destination();
        for (is_metric, payload) in entries {
            tx.execute(
                "INSERT INTO shinchoku_outbox (destination, external_id, is_metric, payload)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(destination, external_id, is_metric) DO NOTHING",
                params![destination, external_id, is_metric, payload.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    #[cfg(test)]
    pub fn next_shinchoku(&self, config: &ShinchokuConfig) -> Result<Option<ShinchokuEntry>> {
        Ok(self.shinchoku_batch(config, 1)?.into_iter().next())
    }

    pub fn shinchoku_batch(
        &self,
        config: &ShinchokuConfig,
        limit: i64,
    ) -> Result<Vec<ShinchokuEntry>> {
        let conn = self.conn.lock();
        let mut query = conn.prepare(
            "SELECT id, is_metric, payload, attempts FROM shinchoku_outbox
             WHERE destination = ?1 AND retry_at <= unixepoch()
               AND ((is_metric = 1 AND (?2 OR external_id LIKE 'miiru-grammar-%')) OR (is_metric = 0 AND ?3))
             ORDER BY retry_at, id LIMIT ?4",
        )?;
        let entries = query.query_map(
            params![
                config.destination(),
                config.send_watch_time,
                config.send_telemetry,
                limit
            ],
            |row| {
                Ok(ShinchokuEntry {
                    id: row.get(0)?,
                    is_metric: row.get(1)?,
                    payload: row.get(2)?,
                    attempts: row.get(3)?,
                })
            },
        )?;
        Ok(entries.collect::<rusqlite::Result<_>>()?)
    }

    pub fn pending_shinchoku(&self, config: &ShinchokuConfig) -> Result<u64> {
        Ok(self.conn.lock().query_row(
            "SELECT count(*) FROM shinchoku_outbox WHERE destination = ?1
               AND ((is_metric = 1 AND (?2 OR external_id LIKE 'miiru-grammar-%')) OR (is_metric = 0 AND ?3))",
            params![
                config.destination(),
                config.send_watch_time,
                config.send_telemetry
            ],
            |row| row.get::<_, i64>(0),
        )? as u64)
    }

    pub fn finish_shinchoku(&self, id: i64) -> Result<()> {
        self.conn
            .lock()
            .execute("DELETE FROM shinchoku_outbox WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn retry_shinchoku(&self, id: i64, attempts: u32, retry_after: i64) -> Result<()> {
        let delay = (2_i64.pow(attempts.min(8) + 1)).max(retry_after.clamp(0, 86_400));
        self.conn.lock().execute(
            "UPDATE shinchoku_outbox SET attempts = attempts + 1, retry_at = unixepoch() + ?2 WHERE id = ?1",
            params![id, delay],
        )?;
        Ok(())
    }

    pub fn list_mined_words(
        &self,
        user_id: Option<&str>,
        anime_key: Option<&str>,
        info_hash: Option<&str>,
        file_id: Option<usize>,
    ) -> Result<Vec<MinedWordRecord>> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        list_study_records(
            &conn,
            "SELECT id, anime_key, anime_title, info_hash, file_id, file_name,
                   episode_number, note_id, word, reading, sentence, timestamp_ms, created_at
            FROM mined_words",
            uid, anime_key, info_hash, file_id, row_to_mined_word,
        )
    }

    pub fn delete_mined_word(&self, user_id: Option<&str>, id: i64) -> Result<bool> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        let changed = conn.execute(
            "DELETE FROM mined_words WHERE id = ?1 AND user_id = ?2",
            params![id, uid],
        )?;
        Ok(changed > 0)
    }

    pub fn upsert_bookmarked_cue(
        &self,
        user_id: Option<&str>,
        req: &CreateBookmarkRequest,
    ) -> Result<BookmarkedCueRecord> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let anime_key = normalize_anime_group_key(&req.torrent_title);
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR IGNORE INTO users (id, display_name) VALUES (?1, ?2)",
            params![uid, uid],
        )?;
        let display_title = get_cached_metadata_with_conn(&conn, &anime_key)?
            .map(|(t, _)| t)
            .unwrap_or_else(|| clean_anime_title(&req.torrent_title));

        conn.execute(
            r#"
            INSERT INTO bookmarked_cues (
                user_id, anime_key, anime_title, info_hash, torrent_title,
                file_id, file_name, episode_number, start_ms, end_ms,
                timestamp_ms, sentence, secondary_text
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
            ON CONFLICT(user_id, info_hash, file_id, start_ms, sentence) DO UPDATE SET
                anime_title = excluded.anime_title,
                torrent_title = excluded.torrent_title,
                file_name = excluded.file_name,
                episode_number = excluded.episode_number,
                end_ms = excluded.end_ms,
                timestamp_ms = excluded.timestamp_ms,
                secondary_text = COALESCE(excluded.secondary_text, bookmarked_cues.secondary_text)
            "#,
            params![
                uid,
                anime_key,
                display_title,
                req.info_hash,
                req.torrent_title,
                req.file_id as i64,
                req.file_name,
                req.episode_number.map(|e| e as i64),
                req.start_ms as i64,
                req.end_ms as i64,
                req.timestamp_ms as i64,
                req.sentence,
                req.secondary_text,
            ],
        )?;

        let rec = conn.query_row(
            r#"
            SELECT id, anime_key, anime_title, info_hash, torrent_title,
                   file_id, file_name, episode_number, start_ms, end_ms,
                   timestamp_ms, sentence, secondary_text, created_at
            FROM bookmarked_cues
            WHERE user_id = ?1 AND info_hash = ?2 AND file_id = ?3 AND start_ms = ?4 AND sentence = ?5
            "#,
            params![
                uid,
                req.info_hash,
                req.file_id as i64,
                req.start_ms as i64,
                req.sentence,
            ],
            row_to_bookmarked_cue,
        )?;
        Ok(rec)
    }

    pub fn list_bookmarked_cues(
        &self,
        user_id: Option<&str>,
        anime_key: Option<&str>,
        info_hash: Option<&str>,
        file_id: Option<usize>,
    ) -> Result<Vec<BookmarkedCueRecord>> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        list_study_records(
            &conn,
            "SELECT id, anime_key, anime_title, info_hash, torrent_title,
                   file_id, file_name, episode_number, start_ms, end_ms,
                   timestamp_ms, sentence, secondary_text, created_at
            FROM bookmarked_cues",
            uid, anime_key, info_hash, file_id, row_to_bookmarked_cue,
        )
    }

    pub fn delete_bookmarked_cue(&self, user_id: Option<&str>, id: i64) -> Result<bool> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        let changed = conn.execute(
            "DELETE FROM bookmarked_cues WHERE id = ?1 AND user_id = ?2",
            params![id, uid],
        )?;
        Ok(changed > 0)
    }

    pub fn get_stats_cache(
        &self,
        namespace: &str,
        scope: &str,
        cache_key: &str,
    ) -> Result<Option<PersistedStatsCacheEntry>> {
        let conn = self.conn.lock();
        Ok(conn
            .query_row(
                "SELECT payload, updated_at_ms, stale FROM stats_cache
                 WHERE namespace = ?1 AND scope = ?2 AND cache_key = ?3",
                params![namespace, scope, cache_key],
                |row| {
                    Ok(PersistedStatsCacheEntry {
                        payload: row.get(0)?,
                        updated_at_ms: row.get(1)?,
                        stale: row.get::<_, i64>(2)? != 0,
                    })
                },
            )
            .optional()?)
    }

    pub fn put_stats_cache(
        &self,
        namespace: &str,
        scope: &str,
        cache_key: &str,
        payload: &str,
        updated_at_ms: i64,
        stale: bool,
    ) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO stats_cache (namespace, scope, cache_key, payload, updated_at_ms, stale)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(namespace, scope, cache_key) DO UPDATE SET
                 payload = excluded.payload,
                 updated_at_ms = excluded.updated_at_ms,
                 stale = excluded.stale",
            params![
                namespace,
                scope,
                cache_key,
                payload,
                updated_at_ms,
                i64::from(stale)
            ],
        )?;
        tx.execute(
            "DELETE FROM stats_cache
             WHERE namespace = ?1 AND scope = ?2
               AND cache_key NOT IN (
                   SELECT cache_key FROM stats_cache
                   WHERE namespace = ?1 AND scope = ?2
                   ORDER BY updated_at_ms DESC
                   LIMIT 64
               )",
            params![namespace, scope],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_stats_cache_entry(
        &self,
        namespace: &str,
        scope: &str,
        cache_key: &str,
    ) -> Result<()> {
        self.conn.lock().execute(
            "DELETE FROM stats_cache WHERE namespace = ?1 AND scope = ?2 AND cache_key = ?3",
            params![namespace, scope, cache_key],
        )?;
        Ok(())
    }

    pub fn mark_stats_cache_stale(&self, namespace: &str, scope: Option<&str>) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE stats_cache SET stale = 1 WHERE namespace = ?1 AND (?2 IS NULL OR scope = ?2)",
            params![namespace, scope],
        )?;
        Ok(())
    }

    pub fn clear_stats_cache(&self, namespace: &str) -> Result<()> {
        self.conn.lock().execute(
            "DELETE FROM stats_cache WHERE namespace = ?1",
            params![namespace],
        )?;
        Ok(())
    }

    pub fn list_stats_cache_keys(
        &self,
        namespace: &str,
        scope: &str,
    ) -> Result<Vec<(String, i64)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT cache_key, updated_at_ms FROM stats_cache
             WHERE namespace = ?1 AND scope = ?2
             ORDER BY updated_at_ms DESC",
        )?;
        let rows = stmt.query_map(params![namespace, scope], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn generate_client_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let pid = std::process::id() as u64;
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let mixed = nanos ^ (pid.rotate_left(17)) ^ (seq.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    format!("miiru-{:016x}", mixed)
}

fn get_cached_metadata_with_conn(
    conn: &Connection,
    anime_key: &str,
) -> Result<Option<(String, Option<String>)>> {
    conn.query_row(
        "SELECT anime_title, cover_url FROM anime_metadata_cache WHERE anime_key = ?1",
        params![anime_key],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map_err(Into::into)
}

fn attach_session_metadata(conn: &Connection, rec: &mut WatchSessionRecord) -> Result<()> {
    let key = normalize_anime_group_key(&rec.torrent_title);
    if let Some((title, cover)) = get_cached_metadata_with_conn(conn, &key)? {
        rec.anime_title = Some(title);
        rec.cover_url = cover;
    } else {
        rec.anime_title = Some(clean_anime_title(&rec.torrent_title));
    }
    Ok(())
}

fn queue_mined(
    tx: &rusqlite::Transaction<'_>,
    config: &ShinchokuConfig,
    record: &MinedWordRecord,
    source: Option<&str>,
    local_hour: Option<u32>,
) -> Result<bool> {
    let Some(payload) = crate::shinchoku::mined_payload(record, source, local_hour) else {
        return Ok(false);
    };
    let destination = config.destination();
    if tx.execute(
        "INSERT OR IGNORE INTO shinchoku_mine_uploads (destination, note_id) VALUES (?1, ?2)",
        params![destination, record.note_id as i64],
    )? == 0
    {
        return Ok(false);
    }
    let id = format!("mine-note-{}", record.note_id);
    tx.execute(
        "INSERT INTO shinchoku_outbox (destination, external_id, is_metric, payload)
         VALUES (?1, ?2, 0, json_set(?3, '$.external_id', ?2))",
        params![destination, id, payload.to_string()],
    )?;
    Ok(true)
}

fn list_study_records<T>(
    conn: &Connection,
    select: &str,
    user: &str,
    anime_key: Option<&str>,
    info_hash: Option<&str>,
    file_id: Option<usize>,
    decode: fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let file_id = file_id.map(|id| id as i64);
    let mut sql = format!("{select} WHERE user_id = ?");
    let mut bindings: Vec<&dyn rusqlite::ToSql> = vec![&user];
    if anime_key.is_some() {
        sql.push_str(" AND anime_key = ?");
        bindings.push(&anime_key);
    }
    if info_hash.is_some() {
        sql.push_str(" AND info_hash = ?");
        bindings.push(&info_hash);
    }
    if file_id.is_some() {
        sql.push_str(" AND file_id = ?");
        bindings.push(&file_id);
    }
    sql.push_str(" ORDER BY id DESC");
    let mut stmt = conn.prepare_cached(&sql)?;
    Ok(stmt.query_map(bindings.as_slice(), decode)?.collect::<rusqlite::Result<_>>()?)
}

fn row_to_favourite(row: &rusqlite::Row<'_>) -> rusqlite::Result<FavouriteRecord> {
    Ok(FavouriteRecord {
        id: row.get(0)?,
        user_id: row.get(1)?,
        anime_key: row.get(2)?,
        anime_title: row.get(3)?,
        torrent_title: row.get(4)?,
        magnet_or_url: row.get(5)?,
        tracker_id: row.get(6)?,
        page_url: row.get(7)?,
        size_formatted: row.get(8)?,
        cover_url: row.get(9)?,
        created_at: row.get(10)?,
    })
}

fn row_to_mined_word(row: &rusqlite::Row<'_>) -> rusqlite::Result<MinedWordRecord> {
    let file_id_i64: i64 = row.get(4)?;
    let ep_opt: Option<i64> = row.get(6)?;
    let note_id_i64: i64 = row.get(7)?;
    let ts_i64: i64 = row.get(11)?;
    Ok(MinedWordRecord {
        id: row.get(0)?,
        anime_key: row.get(1)?,
        anime_title: row.get(2)?,
        info_hash: row.get(3)?,
        file_id: file_id_i64.max(0) as usize,
        file_name: row.get(5)?,
        episode_number: ep_opt.and_then(|v| (v >= 0).then_some(v as u32)),
        note_id: note_id_i64.max(0) as u64,
        word: row.get(8)?,
        reading: row.get(9)?,
        sentence: row.get(10)?,
        timestamp_ms: ts_i64.max(0) as u64,
        created_at: row.get(12)?,
    })
}

fn row_to_bookmarked_cue(row: &rusqlite::Row<'_>) -> rusqlite::Result<BookmarkedCueRecord> {
    let file_id_i64: i64 = row.get(5)?;
    let ep_opt: Option<i64> = row.get(7)?;
    let start_i64: i64 = row.get(8)?;
    let end_i64: i64 = row.get(9)?;
    let ts_i64: i64 = row.get(10)?;
    Ok(BookmarkedCueRecord {
        id: row.get(0)?,
        anime_key: row.get(1)?,
        anime_title: row.get(2)?,
        info_hash: row.get(3)?,
        torrent_title: row.get(4)?,
        file_id: file_id_i64.max(0) as usize,
        file_name: row.get(6)?,
        episode_number: ep_opt.and_then(|v| (v >= 0).then_some(v as u32)),
        start_ms: start_i64.max(0) as u64,
        end_ms: end_i64.max(0) as u64,
        timestamp_ms: ts_i64.max(0) as u64,
        sentence: row.get(11)?,
        secondary_text: row.get(12)?,
        created_at: row.get(13)?,
    })
}

fn row_to_watch_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<WatchSessionRecord> {
    let file_id_i64: i64 = row.get(4)?;
    let is_playing_int: i64 = row.get(10)?;
    let sub_json: Option<String> = row.get(12)?;
    let subtitle_track_data: Option<SubtitleTrack> =
        sub_json.and_then(|s| serde_json::from_str(&s).ok());
    let subtitle_offset_ms: i64 = row.get(13)?;
    let sec_sub_json: Option<String> = row.get(15)?;
    let secondary_subtitle_track_data: Option<SubtitleTrack> =
        sec_sub_json.and_then(|s| serde_json::from_str(&s).ok());
    let secondary_subtitle_offset_ms: i64 = row.get(16)?;

    Ok(WatchSessionRecord {
        id: row.get(0)?,
        user_id: row.get(1)?,
        info_hash: row.get(2)?,
        torrent_title: row.get(3)?,
        file_id: file_id_i64.max(0) as usize,
        file_name: row.get(5)?,
        magnet_or_url: row.get(6)?,
        position_sec: row.get(7)?,
        duration_sec: row.get(8)?,
        playback_rate: row.get(9)?,
        is_playing: is_playing_int != 0,
        subtitle_track: row.get(11)?,
        subtitle_track_data,
        subtitle_offset_ms,
        secondary_subtitle_track: row.get(14)?,
        secondary_subtitle_track_data,
        secondary_subtitle_offset_ms,
        anime_title: None,
        cover_url: None,
        updated_at: row.get(17)?,
    })
}

fn recover_settings_from_raw(raw: &str) -> AppSettings {
    let mut out = AppSettings::default();
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return out;
    };
    if let Some(v) = val.get("theme").and_then(|v| serde_json::from_value(v.clone()).ok()) {
        out.theme = v;
    }
    if let Some(v) = val.get("trackers").and_then(|v| serde_json::from_value(v.clone()).ok()) {
        out.trackers = v;
    }
    if let Some(v) = val.get("flaresolverr").and_then(|v| serde_json::from_value(v.clone()).ok()) {
        out.flaresolverr = v;
    }
    if let Some(sub) = val.get("subtitles") {
        if let Ok(v) = serde_json::from_value(sub.clone()) {
            out.subtitles = v;
        } else if let Some(key) = sub.get("jimaku_api_key").and_then(|v| v.as_str()) {
            out.subtitles.jimaku_api_key = key.to_string();
        }
    }
    if let Some(v) = val.get("general").and_then(|v| serde_json::from_value(v.clone()).ok()) {
        out.general = v;
    }
    if let Some(v) = val.get("mining").and_then(|v| serde_json::from_value(v.clone()).ok()) {
        out.mining = v;
    }
    if let Some(v) = val.get("binds").and_then(|v| serde_json::from_value(v.clone()).ok()) {
        out.binds = v;
    }
    if let Some(v) = val
        .get("watch_together")
        .or_else(|| val.get("atsumaru"))
        .and_then(|v| serde_json::from_value(v.clone()).ok())
    {
        out.watch_together = v;
    }
    if let Some(v) = val.get("shinchoku").and_then(|v| serde_json::from_value(v.clone()).ok()) {
        out.shinchoku = v;
    }
    if let Some(v) = val.get("study").and_then(|v| serde_json::from_value(v.clone()).ok()) {
        out.study = v;
    }
    if let Some(v) = val.get("mcp").and_then(|v| serde_json::from_value(v.clone()).ok()) {
        out.mcp = v;
    }
    if let Some(v) = val.get("ui").and_then(|v| serde_json::from_value(v.clone()).ok()) {
        out.ui = v;
    }
    out
}

fn ensure_builtin_trackers(trackers: &mut Vec<TrackerConfig>) {
    for builtin in default_trackers() {
        if !trackers.iter().any(|t| t.id == builtin.id) {
            trackers.push(builtin);
        }
    }

    let local_path = crate::paths::resolve_trackers_file();
    if let Ok(raw) = std::fs::read_to_string(&local_path) {
        if let Ok(extra) = serde_json::from_str::<Vec<TrackerConfig>>(&raw) {
            for item in extra {
                if !trackers.iter().any(|t| t.id == item.id) {
                    trackers.push(item);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miiru_shared::{
        subtitles::{SubtitleCue, SubtitleFormat},
        theme::ThemeId,
        TrackerKind,
    };

    #[test]
    fn kana_settings_and_progress_survive_backup_round_trip() {
        use miiru_shared::{SettingsBackup, kana::{Font, Mode, Performance, Script}};

        let db = Database::open_in_memory().unwrap();
        let mut saved = db.get_kana_trainer().unwrap();
        assert_eq!(saved.revision, 0);
        assert_eq!(saved.trainer.preferences.selected.len(), 46);
        saved.trainer.preferences.script = Script::Katakana;
        saved.trainer.preferences.mode = Mode::Similar;
        saved.trainer.preferences.font = Font::Mincho;
        saved.trainer.preferences.adaptive = true;
        saved.trainer.preferences.selected.insert("sha".into());
        saved.trainer.stats.insert("シ".into(), Performance {
            attempts: 3, correct: 2, total_ms: 7_500, best_streak: 2,
        });
        assert_eq!(db.save_kana_trainer(saved.clone()).unwrap(), Some(1));
        assert_eq!(db.save_kana_trainer(saved.clone()).unwrap(), None);
        let reloaded = db.get_kana_trainer().unwrap();
        assert_eq!(reloaded.trainer, saved.trainer);
        assert_eq!(reloaded.trainer.stats["シ"].average_ms(), 2500);

        let legacy = serde_json::to_string(&db.get_settings(None).unwrap()).unwrap();
        let old: SettingsBackup = serde_json::from_str(&legacy).unwrap();
        db.save_settings(None, old.settings, old.kana_trainer, old.grammar_trainer).unwrap();
        assert_eq!(db.get_kana_trainer().unwrap(), reloaded);

        let exported = SettingsBackup {
            settings: db.get_settings(None).unwrap(),
            kana_trainer: Some(reloaded.trainer.clone()),
            grammar_trainer: None,
            conjugation_trainer: None,
        };
        let json = serde_json::to_string_pretty(&exported).unwrap();
        let mut previous: serde_json::Value = serde_json::from_str(&json).unwrap();
        previous["kana_trainer"]["preferences"]["audio"] = true.into();
        let imported: SettingsBackup = serde_json::from_value(previous).unwrap();
        let destination = Database::open_in_memory().unwrap();
        destination.save_settings(None, imported.settings.clone(), imported.kana_trainer.clone(), imported.grammar_trainer.clone()).unwrap();
        assert_eq!(destination.get_kana_trainer().unwrap(), reloaded);
        let stale = destination.get_kana_trainer().unwrap();
        destination.save_settings(None, imported.settings, imported.kana_trainer, imported.grammar_trainer).unwrap();
        assert_eq!(destination.save_kana_trainer(stale).unwrap(), None);
    }

    #[test]
    fn grammar_trainer_survives_sqlite_and_backup_round_trip() {
        use miiru_shared::{
            SettingsBackup,
            grammar::{
                AnswerMode, ChapterStatus, GrammarListOrder, GrammarPath, GrammarPointState,
                GrammarStatus, PracticeMode, StudyPageWidth, StudyTextSize,
            },
        };

        let db = Database::open_in_memory().unwrap();
        let mut saved = db.get_grammar_trainer().unwrap();
        assert_eq!(saved.revision, 0);
        saved.trainer.preferences.path = GrammarPath::N4;
        saved.trainer.preferences.practice_mode = PracticeMode::FillNuance;
        saved.trainer.preferences.answer_mode = AnswerMode::Choice;
        saved.trainer.preferences.show_furigana = true;
        saved.trainer.points.insert(
            "kamoshirenai".into(),
            GrammarPointState {
                status: GrammarStatus::Learning,
                note: "Heard in Frieren ep 1".into(),
                next_checkin_ms: Some(1_700_000_000_000),
                last_reviewed_ms: Some(1_699_900_000_000),
                review_count: 2,
                interval_hours: 24,
                synced_from_chapter: None,
            },
        );
        saved
            .trainer
            .chapters
            .insert("yokubi-lesson-1".into(), ChapterStatus::Done);
        saved.revision = db.save_grammar_trainer(saved.clone()).unwrap().unwrap();
        assert_eq!(saved.revision, 1);

        let reloaded = db.get_grammar_trainer().unwrap();
        assert_eq!(reloaded, saved);

        let mut settings = db.get_settings(None).unwrap();
        assert!(!settings.shinchoku.use_grammar_trainer_stats);
        assert!(!settings.shinchoku.include_grammar_in_forecasts);
        assert_eq!(
            settings.study.grammar_list_order,
            GrammarListOrder::CompletedAtBottom
        );
        assert_eq!(settings.study.text_size, StudyTextSize::Default);
        assert_eq!(settings.study.page_width, StudyPageWidth::Default);
        settings.subtitles.highlight_learning_grammar = true;
        settings.shinchoku.use_grammar_trainer_stats = true;
        settings.shinchoku.include_grammar_in_forecasts = true;
        settings.study.grammar_list_order = GrammarListOrder::LearningFirst;
        settings.study.text_size = StudyTextSize::Large;
        settings.study.page_width = StudyPageWidth::Wide;
        db.save_settings(None, settings.clone(), None, Some(reloaded.trainer.clone()))
            .unwrap();

        let exported = SettingsBackup {
            settings: db.get_settings(None).unwrap(),
            kana_trainer: None,
            grammar_trainer: Some(db.get_grammar_trainer().unwrap().trainer),
            conjugation_trainer: Some(db.get_conjugation_trainer().unwrap().trainer),
        };
        let raw = serde_json::to_string_pretty(&exported).unwrap();
        let imported: SettingsBackup = serde_json::from_str(&raw).unwrap();

        let dest = Database::open_in_memory().unwrap();
        dest.save_settings(
            None,
            imported.settings,
            imported.kana_trainer,
            imported.grammar_trainer,
        )
        .unwrap();
        let dest_settings = dest.get_settings(None).unwrap();
        assert!(dest_settings.subtitles.highlight_learning_grammar);
        assert!(dest_settings.shinchoku.use_grammar_trainer_stats);
        assert!(dest_settings.shinchoku.include_grammar_in_forecasts);
        assert_eq!(
            dest_settings.study.grammar_list_order,
            GrammarListOrder::LearningFirst
        );
        assert_eq!(dest_settings.study.text_size, StudyTextSize::Large);
        assert_eq!(dest_settings.study.page_width, StudyPageWidth::Wide);
        assert_eq!(dest.get_grammar_trainer().unwrap().trainer, reloaded.trainer);

        // Verify ConjugationPreferences.show_translation persists & round-trips via Backup & Restore.
        let mut conj = db.get_conjugation_trainer().unwrap();
        assert!(conj.trainer.preferences.show_translation);
        conj.trainer.preferences.show_translation = false;
        db.save_conjugation_trainer(conj.clone()).unwrap();
        let conj_reloaded = db.get_conjugation_trainer().unwrap();
        assert!(!conj_reloaded.trainer.preferences.show_translation);

        let conj_backup = SettingsBackup {
            settings: db.get_settings(None).unwrap(),
            kana_trainer: None,
            grammar_trainer: None,
            conjugation_trainer: Some(conj_reloaded.trainer.clone()),
        };
        let conj_raw = serde_json::to_string(&conj_backup).unwrap();
        let conj_imported: SettingsBackup = serde_json::from_str(&conj_raw).unwrap();
        let restored_conj = conj_imported.conjugation_trainer.unwrap();
        assert!(!restored_conj.preferences.show_translation);
        let mut dest_conj = dest.get_conjugation_trainer().unwrap();
        dest_conj.trainer = restored_conj;
        dest.save_conjugation_trainer(dest_conj).unwrap();
        assert!(!dest.get_conjugation_trainer().unwrap().trainer.preferences.show_translation);

        // Verify UiPreferences (nav customization, landing fallback, font scale, welcome guide) & show_pitch_accent.
        use miiru_shared::{NavSection, UiDensity, UiFontScale};
        let mut ui_settings = db.get_settings(None).unwrap();
        assert!(!ui_settings.subtitles.show_pitch_accent);
        assert!(!ui_settings.ui.welcome_completed);
        assert!(ui_settings.ui.show_episode_difficulty);
        assert_eq!(ui_settings.ui.font_scale, UiFontScale::Default);
        ui_settings.subtitles.show_pitch_accent = true;
        ui_settings.ui.nav.search = false;
        ui_settings.ui.nav.statistics = false;
        ui_settings.ui.default_landing = NavSection::Search;
        assert_eq!(ui_settings.ui.resolved_landing(), NavSection::Library);
        ui_settings.ui.density = UiDensity::Compact;
        ui_settings.ui.font_scale = UiFontScale::Large;
        ui_settings.ui.show_episode_difficulty = false;
        ui_settings.ui.welcome_completed = true;
        db.save_settings(None, ui_settings.clone(), None, None).unwrap();

        let ui_backup = SettingsBackup {
            settings: db.get_settings(None).unwrap(),
            kana_trainer: None,
            grammar_trainer: None,
            conjugation_trainer: None,
        };
        let ui_json = serde_json::to_string(&ui_backup).unwrap();
        let ui_imported: SettingsBackup = serde_json::from_str(&ui_json).unwrap();
        assert!(ui_imported.settings.subtitles.show_pitch_accent);
        assert!(!ui_imported.settings.ui.nav.search);
        assert!(!ui_imported.settings.ui.nav.statistics);
        assert_eq!(ui_imported.settings.ui.resolved_landing(), NavSection::Library);
        assert_eq!(ui_imported.settings.ui.density, UiDensity::Compact);
        assert_eq!(ui_imported.settings.ui.font_scale, UiFontScale::Large);
        assert!(!ui_imported.settings.ui.show_episode_difficulty);
        assert!(ui_imported.settings.ui.welcome_completed);

        // Legacy JSON containing removed `discord` field still deserializes cleanly.
        let legacy: AppSettings = serde_json::from_str(
            r#"{"theme":"catppuccin-mocha","discord":{"enabled":true,"client_id":"123"}}"#,
        )
        .unwrap();
        assert_eq!(legacy.theme, ThemeId::CatppuccinMocha);
    }

    #[test]
    fn default_settings_include_requested_trackers_and_themes() {
        let db = Database::open_in_memory().unwrap();
        let settings = db.get_settings(None).unwrap();
        assert_eq!(settings.theme, ThemeId::CatppuccinMocha);
        assert!(settings.general.auto_fetch_subtitles);
        assert!(!settings.general.pitch_black_video_borders);
        let ids: Vec<_> = settings.trackers.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["magnet"]);
    }

    #[test]
    fn saves_custom_trackers_theme_and_jimaku_key() {
        let db = Database::open_in_memory().unwrap();
        let mut settings = db.get_settings(None).unwrap();
        settings.theme = ThemeId::RosePineMoon;
        settings.subtitles.jimaku_api_key = "secret-jimaku-key".to_string();
        settings.general.auto_fetch_subtitles = false;
        settings.general.pitch_black_video_borders = true;
        settings.trackers.push(TrackerConfig {
            id: "custom-feed".into(),
            name: "Example RSS".into(),
            kind: TrackerKind::CustomRss,
            base_url: "https://tracker.example.org/rss?q={query}".into(),
            enabled: true,
            use_flaresolverr: false,
            api_key: None,
            categories: None,
            is_builtin: false,
        });

        db.save_settings(None, settings, None, None).unwrap();
        let reloaded = db.get_settings(None).unwrap();
        assert_eq!(reloaded.theme, ThemeId::RosePineMoon);
        assert_eq!(reloaded.subtitles.jimaku_api_key, "secret-jimaku-key");
        assert!(!reloaded.general.auto_fetch_subtitles);
        assert!(reloaded.general.pitch_black_video_borders);
        assert!(reloaded.trackers.iter().any(|t| t.id == "custom-feed"));
    }

    #[test]
    fn heartbeat_revision_preserves_tracks_and_requires_resync_after_legacy_write() {
        let db = Database::open_in_memory().unwrap();
        let track = miiru_shared::subtitles::parse_subtitle_content(
            "fixture", "日本語", Some("ja".into()), "fixture.srt",
            "1\n00:00:01,000 --> 00:00:02,000\n日本語\n", false,
        );
        let mut hb = PlaybackHeartbeat {
            user_id: None, torrent_id: 1, info_hash: "hash".into(), torrent_title: "Title".into(),
            file_id: 0, file_name: "Episode".into(), magnet_or_url: "local".into(),
            position_sec: 1.0, duration_sec: 2.0, playback_rate: 1.0, is_playing: true,
            subtitle_track: Some(track.label.clone()), subtitle_track_data: Some(track.clone()),
            subtitle_offset_ms: 0,
            secondary_subtitle_track: Some(track.label.clone()),
            secondary_subtitle_track_data: Some(track.clone()), secondary_subtitle_offset_ms: 0,
        };
        let full = PlaybackSubtitleSync::Full("first".into());
        let delta = PlaybackSubtitleSync::Reuse("first".into());
        assert!(db.save_playback_heartbeat(&hb, Some(&delta)).unwrap().is_none());
        let first = db.save_playback_heartbeat(&hb, Some(&full)).unwrap().unwrap();
        assert_eq!(first.subtitle_track_data.as_ref(), Some(&track));
        hb.subtitle_track_data = None;
        hb.secondary_subtitle_track_data = None;
        hb.subtitle_track = None;
        hb.secondary_subtitle_track = None;
        hb.position_sec = 1.5;
        hb.duration_sec = 0.0;
        hb.playback_rate = 1.25;
        hb.is_playing = false;
        hb.subtitle_offset_ms = -500;
        hb.secondary_subtitle_offset_ms = 250;
        let result = db.save_playback_heartbeat(&hb, Some(&delta)).unwrap().unwrap();
        assert_eq!(result.id, first.id);
        assert!(result.subtitle_track_data.is_none() && result.secondary_subtitle_track_data.is_none());
        let read = db.get_watch_session(None, "hash", 0).unwrap().unwrap();
        assert_eq!(read.subtitle_track_data.as_ref(), Some(&track));
        assert_eq!(read.secondary_subtitle_track_data.as_ref(), Some(&track));
        assert_eq!((read.position_sec, read.duration_sec, read.playback_rate, read.is_playing), (1.5, 2.0, 1.25, false));
        assert_eq!((read.subtitle_offset_ms, read.secondary_subtitle_offset_ms), (-500, 250));

        db.upsert_playback_heartbeat(&hb).unwrap();
        hb.position_sec = 0.25;
        assert!(db.save_playback_heartbeat(&hb, Some(&delta)).unwrap().is_none());
        assert_eq!(db.get_watch_session(None, "hash", 0).unwrap().unwrap().position_sec, 1.5);

        hb.subtitle_track = Some(track.label.clone());
        hb.subtitle_track_data = Some(track.clone());
        let next = PlaybackSubtitleSync::Full("next".into());
        let result = db.save_playback_heartbeat(&hb, Some(&next)).unwrap().unwrap();
        assert_eq!(result.subtitle_track_data, Some(track));
        assert!(result.secondary_subtitle_track_data.is_none());
        assert!(db.save_playback_heartbeat(&hb, Some(&delta)).unwrap().is_none());
    }

    #[test]
    fn tracks_playback_heartbeats_groups_by_anime_and_persists_subtitles() {
        let db = Database::open_in_memory().unwrap();
        let track1 = SubtitleTrack {
            id: "ep1".into(),
            label: "Sample Ep 1.ass".into(),
            language: Some("ja".into()),
            format: SubtitleFormat::Ass,
            segments: Vec::new(),
            cues: vec![SubtitleCue {
                speaker: None,
                index: 0,
                start_ms: 1000,
                end_ms: 3000,
                text: "音楽".into(),
            }],
        };

        let sec_track1 = SubtitleTrack {
            id: "ep1-en".into(),
            label: "Sample Ep 1.en.srt".into(),
            language: Some("en".into()),
            format: SubtitleFormat::Srt,
            segments: Vec::new(),
            cues: vec![SubtitleCue {
                speaker: None,
                index: 0,
                start_ms: 1000,
                end_ms: 3000,
                text: "Music".into(),
            }],
        };

        db.upsert_playback_heartbeat(&PlaybackHeartbeat {
            user_id: None,
            torrent_id: 1,
            info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            torrent_title: "Sample Series!".into(),
            file_id: 0,
            file_name: "Sample - 01.mkv".into(),
            magnet_or_url: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into(),
            position_sec: 120.5,
            duration_sec: 1420.0,
            playback_rate: 1.25,
            is_playing: true,
            subtitle_track: Some("Sample Ep 1.ass".into()),
            subtitle_track_data: Some(track1.clone()),
            subtitle_offset_ms: -500,
            secondary_subtitle_track: Some("Sample Ep 1.en.srt".into()),
            secondary_subtitle_track_data: Some(sec_track1.clone()),
            secondary_subtitle_offset_ms: 250,
        })
        .unwrap();

        std::thread::sleep(std::time::Duration::from_millis(5));

        let track3 = SubtitleTrack {
            id: "ep3".into(),
            label: "Sample Ep 3.ass".into(),
            language: Some("ja".into()),
            format: SubtitleFormat::Ass,
            segments: Vec::new(),
            cues: vec![SubtitleCue {
                speaker: None,
                index: 0,
                start_ms: 2000,
                end_ms: 4000,
                text: "日本語の練習".into(),
            }],
        };

        db.upsert_playback_heartbeat(&PlaybackHeartbeat {
            user_id: None,
            torrent_id: 1,
            info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            torrent_title: "Sample Series!".into(),
            file_id: 2,
            file_name: "Sample - 03.mkv".into(),
            magnet_or_url: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into(),
            position_sec: 45.0,
            duration_sec: 1420.0,
            playback_rate: 1.0,
            is_playing: false,
            subtitle_track: Some("Sample Ep 3.ass".into()),
            subtitle_track_data: Some(track3),
            subtitle_offset_ms: 1000,
            secondary_subtitle_track: None,
            secondary_subtitle_track_data: None,
            secondary_subtitle_offset_ms: 0,
        })
        .unwrap();

        let list = db.list_watch_sessions(None).unwrap();
        assert_eq!(list.len(), 1, "episodes of same series must group into 1 entry");
        assert_eq!(list[0].file_id, 2);
        assert_eq!(list[0].file_name, "Sample - 03.mkv");
        assert_eq!(list[0].subtitle_offset_ms, 1000);
        assert_eq!(
            list[0].subtitle_track_data.as_ref().unwrap().cues[0].text,
            "日本語の練習"
        );

        let ep1_saved = db
            .get_watch_session(None, "0123456789abcdef0123456789abcdef01234567", 0)
            .unwrap()
            .unwrap();
        assert_eq!(ep1_saved.position_sec, 120.5);
        assert_eq!(ep1_saved.subtitle_offset_ms, -500);
        assert_eq!(ep1_saved.subtitle_track_data.unwrap(), track1);
        assert_eq!(ep1_saved.secondary_subtitle_offset_ms, 250);
        assert_eq!(ep1_saved.secondary_subtitle_track_data.unwrap(), sec_track1);

        db.delete_watch_session(None, list[0].id).unwrap();
        assert!(db.list_watch_sessions(None).unwrap().is_empty());
    }

    #[test]
    fn series_resume_prefers_recent_regular_episode_and_preserves_special_progress() {
        let db = Database::open_in_memory().unwrap();
        db.conn.lock().execute_batch(
            "INSERT INTO watch_sessions
                (user_id, info_hash, torrent_title, file_id, file_name, magnet_or_url,
                 position_sec, duration_sec, updated_at)
             VALUES
                ('local-default','pack','Series',40,'Season 2/Series S02E08.mkv','url',
                 1334,1452,datetime('now','-4 days')),
                ('local-default','pack','Series',2,'OVAs/Series S00E13.mkv','url',
                 48,1438,datetime('now'))",
        ).unwrap();
        let resume = db.list_watch_sessions(None).unwrap();
        assert_eq!(resume.len(), 1);
        assert_eq!(resume[0].file_id, 40);
        assert_eq!(resume[0].position_sec, 1334.0);
        assert_eq!(db.get_watch_session(None, "pack", 2).unwrap().unwrap().position_sec, 48.0);

        let synced = Database::open_in_memory().unwrap();
        synced.apply_library_sync(&db.export_library_sync().unwrap()).unwrap();
        assert_eq!(synced.list_watch_sessions(None).unwrap()[0].file_id, 40);
        db.conn.lock().execute("UPDATE watch_sessions SET position_sec = 108 WHERE file_id = 2", []).unwrap();
        assert_eq!(db.list_watch_sessions(None).unwrap()[0].file_id, 40);
        db.conn.lock().execute("UPDATE watch_sessions SET position_sec = 900 WHERE file_id = 2", []).unwrap();
        assert_eq!(db.list_watch_sessions(None).unwrap()[0].file_id, 40);
        db.conn.lock().execute("UPDATE watch_sessions SET updated_at = datetime('now','-15 days') WHERE file_id = 40", []).unwrap();
        assert_eq!(db.list_watch_sessions(None).unwrap()[0].file_id, 2);
        synced.conn.lock().execute("DELETE FROM watch_sessions WHERE file_id = 40", []).unwrap();
        assert_eq!(synced.list_watch_sessions(None).unwrap()[0].file_id, 2);
    }

    #[test]
    fn groups_different_info_hashes_of_same_anime_and_manages_favourites() {
        let db = Database::open_in_memory().unwrap();
        db.upsert_playback_heartbeat(&PlaybackHeartbeat {
            user_id: None,
            torrent_id: 1,
            info_hash: "aaaa111111111111111111111111111111111111".into(),
            torrent_title: "[Studio] Sample Journey - 01 (1080p) [1111].mkv".into(),
            file_id: 0,
            file_name: "[Studio] Sample Journey - 01 (1080p).mkv".into(),
            magnet_or_url: "magnet:?xt=urn:btih:aaaa111111111111111111111111111111111111".into(),
            position_sec: 100.0,
            duration_sec: 1400.0,
            playback_rate: 1.0,
            is_playing: false,
            subtitle_track: None,
            subtitle_track_data: None,
            subtitle_offset_ms: 0,
            secondary_subtitle_track: None,
            secondary_subtitle_track_data: None,
            secondary_subtitle_offset_ms: 0,
        })
        .unwrap();

        std::thread::sleep(std::time::Duration::from_millis(5));

        db.upsert_playback_heartbeat(&PlaybackHeartbeat {
            user_id: None,
            torrent_id: 2,
            info_hash: "bbbb222222222222222222222222222222222222".into(),
            torrent_title: "[Studio] Sample Journey - 02 (1080p) [2222].mkv".into(),
            file_id: 0,
            file_name: "[Studio] Sample Journey - 02 (1080p).mkv".into(),
            magnet_or_url: "magnet:?xt=urn:btih:bbbb222222222222222222222222222222222222".into(),
            position_sec: 55.0,
            duration_sec: 1400.0,
            playback_rate: 1.0,
            is_playing: true,
            subtitle_track: None,
            subtitle_track_data: None,
            subtitle_offset_ms: 0,
            secondary_subtitle_track: None,
            secondary_subtitle_track_data: None,
            secondary_subtitle_offset_ms: 0,
        })
        .unwrap();

        let grouped = db.list_watch_sessions(None).unwrap();
        assert_eq!(grouped.len(), 1);
        assert_eq!(
            grouped[0].info_hash,
            "bbbb222222222222222222222222222222222222"
        );
        assert_eq!(grouped[0].anime_title.as_deref(), Some("Sample Journey"));

        db.delete_watch_session(None, grouped[0].id).unwrap();
        assert!(db.list_watch_sessions(None).unwrap().is_empty());

        let fav = db
            .upsert_favourite(
                None,
                &UpsertFavouriteRequest {
                    torrent_title: "[Studio] Sample Journey - 02 (1080p)".into(),
                    magnet_or_url: "magnet:?xt=urn:btih:bbbb222222222222222222222222222222222222".into(),
                    tracker_id: Some("custom-rss".into()),
                    page_url: None,
                    size_formatted: Some("1.2 GiB".into()),
                },
                "Sample Journey: Full Title",
                Some("https://example.com/poster.jpg"),
            )
            .unwrap();
        assert_eq!(fav.anime_key, "sample journey");
        assert_eq!(
            fav.cover_url.as_deref(),
            Some("https://example.com/poster.jpg")
        );

        let favs = db.list_favourites(None).unwrap();
        assert_eq!(favs.len(), 1);
        db.delete_favourite(None, fav.id).unwrap();
        assert!(db.list_favourites(None).unwrap().is_empty());
    }

    #[test]
    fn records_lists_and_deletes_mined_words() {
        let db = Database::open_in_memory().unwrap();
        let rec1 = db
            .record_mined_word(
                None,
                "sample series",
                "Sample Series!",
                "hash1",
                0,
                "[Studio] Sample Series! - 01.mkv",
                Some(1),
                1001,
                "練習",
                Some("れんしゅう"),
                "日本語の練習をする！",
                42_000,
                None,
            )
            .unwrap();
        let rec2 = db
            .record_mined_word(
                None,
                "sample series",
                "Sample Series!",
                "hash1",
                1,
                "[Studio] Sample Series! - 02.mkv",
                Some(2),
                1002,
                "緊張",
                Some("きんちょう"),
                "すごく緊張している。",
                95_000,
                None,
            )
            .unwrap();
        assert!(db.list_mined_words(None, Some("missing"), Some("hash1"), Some(0)).unwrap().is_empty());
        assert!(db.list_mined_words(Some("other"), None, None, None).unwrap().is_empty());
        assert_eq!(db.list_mined_words(None, None, None, Some(1)).unwrap()[0].id, rec2.id);
        assert_eq!(rec1.word, "練習");
        assert_eq!(rec2.episode_number, Some(2));

        let by_anime = db
            .list_mined_words(None, Some("sample series"), None, None)
            .unwrap();
        assert_eq!(by_anime.len(), 2);
        assert_eq!(by_anime[0].note_id, 1002);

        let ep1 = db
            .list_mined_words(None, None, Some("hash1"), Some(0))
            .unwrap();
        assert_eq!(ep1.len(), 1);
        assert_eq!(ep1[0].word, "練習");

        assert!(db.delete_mined_word(None, rec1.id).unwrap());
        assert!(!db.delete_mined_word(None, rec1.id).unwrap());
        assert_eq!(
            db.list_mined_words(None, Some("sample series"), None, None)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn records_lists_and_deletes_bookmarked_cues() {
        let db = Database::open_in_memory().unwrap();
        let b1 = db
            .upsert_bookmarked_cue(
                None,
                &CreateBookmarkRequest {
                    info_hash: "hash1".into(),
                    torrent_title: "[Studio] Sample Series! - 01.mkv".into(),
                    file_id: 0,
                    file_name: "[Studio] Sample Series! - 01.mkv".into(),
                    episode_number: Some(1),
                    start_ms: 12_000,
                    end_ms: 15_500,
                    timestamp_ms: 13_200,
                    sentence: "図書館に行こう！".into(),
                    secondary_text: Some("Let's go to the library!".into()),
                },
            )
            .unwrap();
        assert_eq!(b1.anime_key, "sample series");
        assert_eq!(b1.episode_number, Some(1));
        assert_eq!(
            b1.secondary_text.as_deref(),
            Some("Let's go to the library!")
        );

        let b2 = db
            .upsert_bookmarked_cue(
                None,
                &CreateBookmarkRequest {
                    info_hash: "hash1".into(),
                    torrent_title: "[Studio] Sample Series! - 02.mkv".into(),
                    file_id: 1,
                    file_name: "[Studio] Sample Series! - 02.mkv".into(),
                    episode_number: Some(2),
                    start_ms: 45_000,
                    end_ms: 48_000,
                    timestamp_ms: 46_000,
                    sentence: "毎日発音を練習しよう。".into(),
                    secondary_text: None,
                },
            )
            .unwrap();

        let all = db
            .list_bookmarked_cues(None, Some("sample series"), None, None)
            .unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, b2.id);

        let ep1 = db
            .list_bookmarked_cues(None, None, Some("hash1"), Some(0))
            .unwrap();
        assert_eq!(ep1.len(), 1);
        assert_eq!(ep1[0].sentence, "図書館に行こう！");

        assert!(db.delete_bookmarked_cue(None, b1.id).unwrap());
        assert!(!db.delete_bookmarked_cue(None, b1.id).unwrap());
        assert_eq!(
            db.list_bookmarked_cues(None, Some("sample series"), None, None)
                .unwrap()
                .len(),
            1
        );
    }
}
