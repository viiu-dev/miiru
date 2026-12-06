use std::collections::HashSet;

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use miiru_shared::conjugation::{
    CORE_WORDS, ConjugationPoolResponse, ConjugationWord, SavedConjugationTrainer,
    classify_external_word,
};

use crate::{AppState, db::Database, json_error, mining, shinchoku};

pub fn build_pool(db: &Database) -> anyhow::Result<ConjugationPoolResponse> {
    let mut mined_words = Vec::new();
    let mut seen_mined = HashSet::<String>::new();
    for rec in db.list_mined_words(None, None, None, None)? {
        if let Some(word) = classify_external_word(&rec.word, rec.reading.as_deref(), "")
            && seen_mined.insert(word.kanji.clone())
        {
            mined_words.push(word);
        }
    }
    let anki_words = db.get_conjugation_anki_cache()?;
    Ok(ConjugationPoolResponse {
        core_count: CORE_WORDS.len(),
        mined_count: mined_words.len(),
        anki_count: anki_words.len(),
        mined_words,
        anki_words,
    })
}

pub async fn get_conjugation_trainer(State(state): State<AppState>) -> Response {
    match state.db.get_conjugation_trainer() {
        Ok(saved) => Json(saved).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub async fn put_conjugation_trainer(
    State(state): State<AppState>,
    Json(saved): Json<SavedConjugationTrainer>,
) -> Response {
    match state.db.save_conjugation_trainer(saved) {
        Ok(Some(revision)) => {
            shinchoku::notify_sync_dirty(&state, "study");
            Json(revision).into_response()
        }
        Ok(None) => json_error(
            StatusCode::CONFLICT,
            "Conjugation data changed. Reopen Study to load the saved version.",
        ),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub async fn reset_conjugation_stats(State(state): State<AppState>) -> Response {
    let mut saved = match state.db.get_conjugation_trainer() {
        Ok(s) => s,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    saved.trainer.form_stats.clear();
    saved.trainer.word_stats.clear();
    match state.db.save_conjugation_trainer(saved) {
        Ok(Some(revision)) => {
            shinchoku::notify_sync_dirty(&state, "study");
            Json(revision).into_response()
        }
        Ok(None) => json_error(
            StatusCode::CONFLICT,
            "Conjugation data changed. Reopen Study and try again.",
        ),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub async fn get_conjugation_pool(State(state): State<AppState>) -> Response {
    match build_pool(&state.db) {
        Ok(pool) => Json(pool).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

pub async fn sync_anki_conjugation_words(State(state): State<AppState>) -> Response {
    let settings = match state.db.get_settings(None) {
        Ok(s) => s,
        Err(error) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    };
    let raw_words = match mining::deck_words(&state.http, &settings).await {
        Ok(w) => w,
        Err(error) => return json_error(StatusCode::BAD_GATEWAY, format!("{error:#}")),
    };
    let mut verified: Vec<ConjugationWord> = Vec::new();
    let mut seen = HashSet::<String>::new();
    for item in raw_words {
        if let Some(word) = classify_external_word(&item.word, None, "")
            && seen.insert(word.kanji.clone())
        {
            verified.push(word);
        }
    }
    if let Err(error) = state.db.save_conjugation_anki_cache(&verified) {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, error);
    }
    match build_pool(&state.db) {
        Ok(pool) => Json(pool).into_response(),
        Err(error) => json_error(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miiru_shared::conjugation::WordClass;

    #[test]
    fn conjugation_pool_classifies_mined_and_caches_anki_words() {
        let db = Database::open_in_memory().unwrap();
        let cached = vec![ConjugationWord {
            kanji: "準備する".into(),
            reading: "じゅんびする".into(),
            meaning: "prepare".into(),
            class: WordClass::Suru,
        }];
        db.save_conjugation_anki_cache(&cached).unwrap();
        let pool = build_pool(&db).unwrap();
        assert_eq!(pool.core_count, CORE_WORDS.len());
        assert_eq!(pool.anki_count, 1);
        assert_eq!(pool.anki_words[0].kanji, "準備する");
    }
}
