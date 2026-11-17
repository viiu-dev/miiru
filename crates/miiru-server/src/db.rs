use std::{collections::HashSet, path::Path};

use anyhow::{Context, Result};
use miiru_shared::{
    default_trackers, subtitles::SubtitleTrack, AppSettings, PlaybackHeartbeat, TrackerConfig,
    WatchSessionRecord,
};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};

pub const DEFAULT_USER_ID: &str = "local-default";

/// SQLite persistence layer for user preferences, trackers, and active playback tracking.
/// Designed with `user_id` scoping so authentication/accounts can be added cleanly later.
pub struct Database {
    conn: Mutex<Connection>,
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
                updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%d %H:%M:%f', 'now')),
                UNIQUE(user_id, info_hash, file_id)
            );
            "#,
        )?;

        // Idempotent schema migrations for existing miiru.db files
        for stmt in [
            "ALTER TABLE watch_sessions ADD COLUMN subtitle_track_json TEXT",
            "ALTER TABLE watch_sessions ADD COLUMN subtitle_offset_ms INTEGER NOT NULL DEFAULT 0",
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
        let mut parsed: AppSettings = serde_json::from_str(&raw).unwrap_or_default();
        ensure_builtin_trackers(&mut parsed.trackers);
        if matches!(parsed.subtitles.bottom_offset_px, 72 | 18) {
            parsed.subtitles.bottom_offset_px = 16;
            if let Ok(updated_json) = serde_json::to_string(&parsed) {
                let _ = conn.execute(
                    "UPDATE user_settings SET settings_json = ?2, updated_at = datetime('now') WHERE user_id = ?1",
                    params![uid, updated_json],
                );
            }
        }
        Ok(parsed)
    }

    pub fn save_settings(
        &self,
        user_id: Option<&str>,
        mut settings: AppSettings,
    ) -> Result<AppSettings> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        ensure_builtin_trackers(&mut settings.trackers);
        let json = serde_json::to_string(&settings)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR IGNORE INTO users (id, display_name) VALUES (?1, ?2)",
            params![uid, uid],
        )?;
        conn.execute(
            r#"
            INSERT INTO user_settings (user_id, settings_json, updated_at)
            VALUES (?1, ?2, datetime('now'))
            ON CONFLICT(user_id) DO UPDATE SET
                settings_json = excluded.settings_json,
                updated_at = datetime('now')
            "#,
            params![uid, json],
        )?;
        Ok(settings)
    }

    pub fn upsert_playback_heartbeat(&self, hb: &PlaybackHeartbeat) -> Result<WatchSessionRecord> {
        let uid = hb.user_id.as_deref().unwrap_or(DEFAULT_USER_ID);
        let subtitle_track_json = hb
            .subtitle_track_data
            .as_ref()
            .and_then(|t| serde_json::to_string(t).ok());
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR IGNORE INTO users (id, display_name) VALUES (?1, ?2)",
            params![uid, uid],
        )?;
        conn.execute(
            r#"
            INSERT INTO watch_sessions (
                user_id, info_hash, torrent_title, file_id, file_name,
                magnet_or_url, position_sec, duration_sec, playback_rate,
                is_playing, subtitle_track, subtitle_track_json, subtitle_offset_ms, updated_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, strftime('%Y-%m-%d %H:%M:%f', 'now'))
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
            ],
        )?;

        let rec = conn.query_row(
            r#"
            SELECT id, user_id, info_hash, torrent_title, file_id, file_name,
                   magnet_or_url, position_sec, duration_sec, playback_rate,
                   is_playing, subtitle_track, subtitle_track_json, subtitle_offset_ms, updated_at
            FROM watch_sessions
            WHERE user_id = ?1 AND info_hash = ?2 AND file_id = ?3
            "#,
            params![uid, hb.info_hash, hb.file_id as i64],
            row_to_watch_session,
        )?;
        Ok(rec)
    }

    pub fn get_watch_session(
        &self,
        user_id: Option<&str>,
        info_hash: &str,
        file_id: usize,
    ) -> Result<Option<WatchSessionRecord>> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        let rec = conn
            .query_row(
                r#"
                SELECT id, user_id, info_hash, torrent_title, file_id, file_name,
                       magnet_or_url, position_sec, duration_sec, playback_rate,
                       is_playing, subtitle_track, subtitle_track_json, subtitle_offset_ms, updated_at
                FROM watch_sessions
                WHERE user_id = ?1 AND info_hash = ?2 AND file_id = ?3
                "#,
                params![uid, info_hash, file_id as i64],
                row_to_watch_session,
            )
            .optional()?;
        Ok(rec)
    }

    /// Lists recent animes grouped by `info_hash`, keeping only the most recently watched episode per anime.
    pub fn list_watch_sessions(&self, user_id: Option<&str>) -> Result<Vec<WatchSessionRecord>> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, user_id, info_hash, torrent_title, file_id, file_name,
                   magnet_or_url, position_sec, duration_sec, playback_rate,
                   is_playing, subtitle_track, subtitle_track_json, subtitle_offset_ms, updated_at
            FROM watch_sessions
            WHERE user_id = ?1
            ORDER BY updated_at DESC, id DESC
            "#,
        )?;
        let rows = stmt
            .query_map(params![uid], row_to_watch_session)?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut seen_hashes = HashSet::new();
        let mut grouped = Vec::new();
        for rec in rows {
            if seen_hashes.insert(rec.info_hash.clone()) {
                grouped.push(rec);
                if grouped.len() >= 24 {
                    break;
                }
            }
        }
        Ok(grouped)
    }

    /// Deletes the anime group (all episode records sharing the same `info_hash` as `session_id`).
    pub fn delete_watch_session(&self, user_id: Option<&str>, session_id: i64) -> Result<()> {
        let uid = user_id.unwrap_or(DEFAULT_USER_ID);
        let conn = self.conn.lock();
        let info_hash: Option<String> = conn
            .query_row(
                "SELECT info_hash FROM watch_sessions WHERE id = ?1 AND user_id = ?2",
                params![session_id, uid],
                |row| row.get(0),
            )
            .optional()?;

        if let Some(hash) = info_hash {
            conn.execute(
                "DELETE FROM watch_sessions WHERE user_id = ?1 AND info_hash = ?2",
                params![uid, hash],
            )?;
        }
        Ok(())
    }
}

fn row_to_watch_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<WatchSessionRecord> {
    let file_id_i64: i64 = row.get(4)?;
    let is_playing_int: i64 = row.get(10)?;
    let sub_json: Option<String> = row.get(12)?;
    let subtitle_track_data: Option<SubtitleTrack> =
        sub_json.and_then(|s| serde_json::from_str(&s).ok());
    let subtitle_offset_ms: i64 = row.get(13)?;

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
        updated_at: row.get(14)?,
    })
}

fn ensure_builtin_trackers(trackers: &mut Vec<TrackerConfig>) {
    for builtin in default_trackers() {
        if !trackers.iter().any(|t| t.id == builtin.id) {
            trackers.push(builtin);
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
    fn default_settings_include_requested_trackers_and_themes() {
        let db = Database::open_in_memory().unwrap();
        let settings = db.get_settings(None).unwrap();
        assert_eq!(settings.theme, ThemeId::CatppuccinMocha);
        assert!(settings.general.auto_fetch_subtitles);
        let ids: Vec<_> = settings.trackers.iter().map(|t| t.id.as_str()).collect();
        assert!(ids.contains(&"nyaa"));
        assert!(ids.contains(&"magnet"));
        assert!(ids.contains(&"1337x"));
    }

    #[test]
    fn saves_custom_trackers_theme_and_jimaku_key() {
        let db = Database::open_in_memory().unwrap();
        let mut settings = db.get_settings(None).unwrap();
        settings.theme = ThemeId::RosePineMoon;
        settings.subtitles.jimaku_api_key = "secret-jimaku-key".to_string();
        settings.general.auto_fetch_subtitles = false;
        settings.trackers.push(TrackerConfig {
            id: "custom-subsplease".into(),
            name: "SubsPlease".into(),
            kind: TrackerKind::CustomRss,
            base_url: "https://subsplease.org/rss/?t&r=1080".into(),
            enabled: true,
            use_flaresolverr: false,
            api_key: None,
            categories: None,
            is_builtin: false,
        });

        db.save_settings(None, settings).unwrap();
        let reloaded = db.get_settings(None).unwrap();
        assert_eq!(reloaded.theme, ThemeId::RosePineMoon);
        assert_eq!(reloaded.subtitles.jimaku_api_key, "secret-jimaku-key");
        assert!(!reloaded.general.auto_fetch_subtitles);
        assert!(reloaded
            .trackers
            .iter()
            .any(|t| t.id == "custom-subsplease"));
    }

    #[test]
    fn tracks_playback_heartbeats_groups_by_anime_and_persists_subtitles() {
        let db = Database::open_in_memory().unwrap();
        let track1 = SubtitleTrack {
            id: "ep1".into(),
            label: "Bocchi Ep 1.ass".into(),
            language: Some("ja".into()),
            format: SubtitleFormat::Ass,
            cues: vec![SubtitleCue {
                index: 0,
                start_ms: 1000,
                end_ms: 3000,
                text: "ギター".into(),
            }],
        };

        db.upsert_playback_heartbeat(&PlaybackHeartbeat {
            user_id: None,
            torrent_id: 1,
            info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            torrent_title: "Bocchi the Rock!".into(),
            file_id: 0,
            file_name: "Bocchi - 01.mkv".into(),
            magnet_or_url: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into(),
            position_sec: 120.5,
            duration_sec: 1420.0,
            playback_rate: 1.25,
            is_playing: true,
            subtitle_track: Some("Bocchi Ep 1.ass".into()),
            subtitle_track_data: Some(track1.clone()),
            subtitle_offset_ms: -500,
        })
        .unwrap();

        std::thread::sleep(std::time::Duration::from_millis(5));

        let track3 = SubtitleTrack {
            id: "ep3".into(),
            label: "Bocchi Ep 3.ass".into(),
            language: Some("ja".into()),
            format: SubtitleFormat::Ass,
            cues: vec![SubtitleCue {
                index: 0,
                start_ms: 2000,
                end_ms: 4000,
                text: "結束バンド".into(),
            }],
        };

        db.upsert_playback_heartbeat(&PlaybackHeartbeat {
            user_id: None,
            torrent_id: 1,
            info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            torrent_title: "Bocchi the Rock!".into(),
            file_id: 2,
            file_name: "Bocchi - 03.mkv".into(),
            magnet_or_url: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into(),
            position_sec: 45.0,
            duration_sec: 1420.0,
            playback_rate: 1.0,
            is_playing: false,
            subtitle_track: Some("Bocchi Ep 3.ass".into()),
            subtitle_track_data: Some(track3),
            subtitle_offset_ms: 1000,
        })
        .unwrap();

        let list = db.list_watch_sessions(None).unwrap();
        assert_eq!(list.len(), 1, "episodes of same anime must group into 1 entry");
        assert_eq!(list[0].file_id, 2);
        assert_eq!(list[0].file_name, "Bocchi - 03.mkv");
        assert_eq!(list[0].subtitle_offset_ms, 1000);
        assert_eq!(
            list[0].subtitle_track_data.as_ref().unwrap().cues[0].text,
            "結束バンド"
        );

        let ep1_saved = db
            .get_watch_session(None, "0123456789abcdef0123456789abcdef01234567", 0)
            .unwrap()
            .unwrap();
        assert_eq!(ep1_saved.position_sec, 120.5);
        assert_eq!(ep1_saved.subtitle_offset_ms, -500);
        assert_eq!(ep1_saved.subtitle_track_data.unwrap(), track1);

        db.delete_watch_session(None, list[0].id).unwrap();
        assert!(db.list_watch_sessions(None).unwrap().is_empty());
    }
}
