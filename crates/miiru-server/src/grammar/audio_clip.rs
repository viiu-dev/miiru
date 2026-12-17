use std::{collections::BTreeMap, sync::OnceLock};

use axum::{
    body::Bytes,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use parking_lot::Mutex;

const AUDIO_CACHE_LIMIT: usize = 32;
type ClipCache = BTreeMap<String, Bytes>;

static AUDIO_CLIP_CACHE: OnceLock<Mutex<ClipCache>> = OnceLock::new();

fn audio_cache() -> &'static Mutex<ClipCache> {
    AUDIO_CLIP_CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

pub(super) fn cached_response(key: &str) -> Option<Response> {
    let clip = audio_cache().lock().get(key).cloned()?;
    Some(clip_response(clip))
}

pub(super) fn store_response(key: String, stdout: Vec<u8>) -> Response {
    // Drop any spare Vec capacity before retaining the MP3 in the cache.
    let clip = Bytes::from(stdout.into_boxed_slice());
    insert_clip(&mut audio_cache().lock(), key, clip.clone());
    clip_response(clip)
}

fn insert_clip(cache: &mut ClipCache, key: String, clip: Bytes) {
    if cache.len() >= AUDIO_CACHE_LIMIT
        && let Some(first) = cache.keys().next().cloned()
    {
        cache.remove(&first);
    }
    cache.insert(key, clip);
}

fn clip_response(clip: Bytes) -> Response {
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("audio/mpeg")),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=300"),
            ),
        ],
        clip,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use axum::{body::to_bytes, http::StatusCode};

    use super::*;

    #[tokio::test]
    async fn cold_and_cached_responses_share_payload_allocation() {
        let mut mp3 = Vec::with_capacity(512);
        mp3.extend_from_slice(b"synthetic clip bytes");
        let expected_body = mp3.clone();
        let key = "grammar-audio-allocation-test";
        assert!(cached_response(key).is_none());
        let cold = store_response(key.to_owned(), mp3);
        let warm = cached_response(key).unwrap();
        // An in-flight response must keep the clip after the cache drops it.
        audio_cache().lock().remove(key);
        for response in [&cold, &warm] {
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[header::CONTENT_TYPE], "audio/mpeg");
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                "private, max-age=300"
            );
        }
        let cold_body = to_bytes(cold.into_body(), 512).await.unwrap();
        let warm_body = to_bytes(warm.into_body(), 512).await.unwrap();
        assert_eq!(cold_body.as_ref(), expected_body);
        assert_eq!(warm_body.as_ref(), expected_body);
        assert_eq!(cold_body.as_ptr(), warm_body.as_ptr());
    }

    #[test]
    fn preserves_capacity_and_lexical_eviction() {
        let mut cache = ClipCache::new();
        let clip = Bytes::from_static(b"clip");
        for index in (0..AUDIO_CACHE_LIMIT).rev() {
            insert_clip(&mut cache, format!("episode-{index:02}"), clip.clone());
        }
        insert_clip(&mut cache, "new-episode".into(), clip);
        assert_eq!(cache.len(), AUDIO_CACHE_LIMIT);
        assert!(!cache.contains_key("episode-00"));
        assert!(cache.contains_key("episode-31"));
        assert!(cache.contains_key("new-episode"));
    }
}
