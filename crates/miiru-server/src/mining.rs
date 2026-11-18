mod anki;
mod media;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use miiru_shared::{
    clean_anime_title, normalize_anime_group_key, parse_episode_number,
    mining::{
        AnkiWord, CardKind, FieldMapping, LatestAnkiNoteResponse, MiningCaptureRequest,
        MiningCaptureResponse, MiningCatalog, MiningCatalogRequest, MiningField, MiningSettings,
        MiningStealResponse, SharedMinedCard,
    },
    AppSettings,
};
use serde_json::json;

use crate::{db::Database, stream::StreamManager};
use anki::{AnkiConnect, Field, Note};

pub async fn catalog(http: &reqwest::Client, req: MiningCatalogRequest) -> Result<MiningCatalog> {
    let anki = AnkiConnect::new(http, &req.url)?;
    let (mut decks, mut models): (Vec<String>, Vec<String>) = tokio::try_join!(
        anki.call("deckNames", json!({})),
        anki.call("modelNames", json!({})),
    )?;
    let fields = if models.contains(&req.model) {
        anki.call("modelFieldNames", json!({ "modelName": req.model }))
            .await?
    } else {
        Vec::new()
    };
    decks.sort_unstable();
    models.sort_unstable();
    Ok(MiningCatalog {
        decks,
        models,
        fields,
    })
}

pub async fn latest_note(
    http: &reqwest::Client,
    settings: &AppSettings,
) -> Result<LatestAnkiNoteResponse> {
    let config = &settings.mining;
    if config.deck.is_empty() || config.model.is_empty() {
        return Ok(LatestAnkiNoteResponse::default());
    }
    let anki = AnkiConnect::new(http, &settings.general.ankiconnect_url)?;
    let Some(note_id) = anki.latest_note_id_opt(&config.deck).await? else {
        return Ok(LatestAnkiNoteResponse::default());
    };
    let note = anki.note(note_id).await?;
    let marker = format!("miiru-{note_id}-");
    let already_enriched = note.fields.values().any(|f| f.value.contains(&marker));
    let field_texts = note
        .fields
        .values()
        .map(|f| strip_html_plain(&f.value))
        .filter(|s| !s.is_empty() && !s.starts_with("[sound:"))
        .collect();

    Ok(LatestAnkiNoteResponse {
        note_id: Some(note_id),
        model_name: Some(note.model),
        already_enriched,
        field_texts,
    })
}

pub async fn update_latest(
    db: &Database,
    http: &reqwest::Client,
    streams: &StreamManager,
    settings: &AppSettings,
    req: MiningCaptureRequest,
) -> Result<MiningCaptureResponse> {
    let config = &settings.mining;
    ensure!(
        !config.deck.is_empty() && !config.model.is_empty(),
        "Choose a deck and note type in Settings → Mining."
    );
    ensure!(
        req.start_ms < req.end_ms
            && req.end_ms - req.start_ms <= 60_000
            && (req.start_ms..req.end_ms).contains(&req.screenshot_ms),
        "Choose a subtitle cue up to 60 seconds long."
    );

    let mappings: Vec<_> = config
        .fields
        .iter()
        .filter(|(kind, m)| {
            !m.field.is_empty()
                && (!req.refresh_leech_media
                    || matches!(kind, MiningField::Audio | MiningField::Screenshot))
        })
        .collect();
    ensure!(
        !mappings.is_empty(),
        "Map at least one field in Settings → Mining."
    );
    let distinct: BTreeSet<_> = mappings.iter().map(|(_, m)| &m.field).collect();
    ensure!(
        distinct.len() == mappings.len(),
        "Choose a different Anki field for each mining value."
    );

    let stream = streams
        .get_status(req.torrent_id)
        .context("The torrent stream has stopped")?;
    let file = stream
        .files
        .iter()
        .find(|file| file.file_id == req.file_id && file.is_video)
        .context("The selected episode is unavailable")?;
    let url = streams.file_url(req.torrent_id, req.file_id);
    let anki = AnkiConnect::new(http, &settings.general.ankiconnect_url)?;

    // Resolve the note before FFmpeg starts so another card added during capture cannot redirect the update.
    let note_id = match req.note_id {
        Some(id) => id,
        None => anki.latest_note_id(&config.deck).await?,
    };
    let note = anki.note(note_id).await?;
    validate_note(&note, &config.model, &mappings)?;
    if req.refresh_leech_media {
        ensure!(
            req.note_id.is_some()
                && note.is_leech()
                && anki.deck_note_ids(&config.deck).await?.contains(&note_id),
            "The selected note is no longer a leech in this deck."
        );
    }

    let mut captured_source: Option<String> = None;
    let mut values = Vec::new();
    for &(&kind, mapping) in &mappings {
        if !req.refresh_leech_media && !can_write(&note, mapping) {
            continue;
        }
        let value = match kind {
            MiningField::Screenshot => {
                let format = settings.general.mining_screenshot_format.as_str();
                FieldValue::Image(
                    media::screenshot(&url, req.screenshot_ms, format).await?,
                    format,
                )
            }
            MiningField::Audio => {
                let padding = settings
                    .general
                    .mining_audio_padding_ms
                    .min(media::MAX_PADDING_MS);
                FieldValue::Audio(media::audio(&url, req.start_ms, req.end_ms, padding).await?)
            }
            MiningField::Sentence if !req.sentence.trim().is_empty() => {
                FieldValue::Text(escape_html(&req.sentence).replace('\n', "<br>"))
            }
            MiningField::SentenceTranslation => {
                // Placeholder field: leave blank for now until translation backend is added.
                if note.fields[&mapping.field].value.trim().is_empty() {
                    continue;
                }
                FieldValue::Text(String::new())
            }
            MiningField::Word => {
                let Some(word) = req.word.as_deref().map(str::trim).filter(|w| !w.is_empty())
                else {
                    continue;
                };
                FieldValue::Text(escape_html(word))
            }
            MiningField::Source => {
                let link = streams.source_link(&stream.info_hash, req.file_id, req.screenshot_ms);
                captured_source = Some(link.clone());
                FieldValue::Text(format!(
                    "<a href=\"{}\">{}</a>",
                    escape_html(&link),
                    escape_html(&link)
                ))
            }
            MiningField::Sentence => continue,
        };
        values.push((mapping, value));
    }

    let mut captured_audio: Option<(String, String)> = None;
    let mut captured_screenshot: Option<(String, String, String)> = None;
    let mut fields = BTreeMap::new();
    let latest_note_snapshot = if !values.is_empty() {
        // Anki or Yomitan may have edited the same note while capture was running.
        let fresh_note = anki.note(note_id).await?;
        validate_note(&fresh_note, &config.model, &mappings)?;
        let mut prefix = format!("miiru-{note_id}-{}-{}", stream.info_hash, req.file_id);
        if req.refresh_leech_media {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis();
            prefix.push_str(&format!("-refresh-{now}"));
        }
        for (mapping, value) in values {
            if !req.refresh_leech_media && !can_write(&fresh_note, mapping) {
                continue;
            }
            let html = match value {
                FieldValue::Image(bytes, format) => {
                    let filename = format!("{prefix}-{}.{}", req.screenshot_ms, format);
                    let stored = anki.store_media(filename, &bytes).await?;
                    captured_screenshot =
                        Some((stored.clone(), STANDARD.encode(&bytes), format.to_string()));
                    format!("<img src=\"{}\">", escape_html(&stored))
                }
                FieldValue::Audio(bytes) => {
                    let padding = settings
                        .general
                        .mining_audio_padding_ms
                        .min(media::MAX_PADDING_MS);
                    let filename =
                        format!("{prefix}-{}-{}-{padding}.mp3", req.start_ms, req.end_ms);
                    let stored = anki.store_media(filename, &bytes).await?;
                    captured_audio = Some((stored.clone(), STANDARD.encode(&bytes)));
                    format!("[sound:{stored}]")
                }
                FieldValue::Text(text) => text,
            };
            fields.insert(mapping.field.clone(), html);
        }
        fresh_note
    } else {
        note
    };

    let updated_fields = fields.len();
    if updated_fields > 0 {
        anki.update_fields(note_id, fields).await?;
    }

    let (word, reading) = extract_word_and_reading_from_note(
        req.word.as_deref(),
        &latest_note_snapshot.fields,
        config,
        &req.sentence,
        note_id,
    );
    let anime_key = normalize_anime_group_key(&stream.name);
    let anime_title = clean_anime_title(&stream.name);
    let speaker = req
        .speaker
        .or_else(|| miiru_shared::subtitles::subtitle_speaker(&req.sentence))
        .or_else(|| {
            let saved = db
                .get_watch_session(None, &stream.info_hash, req.file_id)
                .ok()??;
            let caption_time = req
                .screenshot_ms
                .saturating_add_signed(saved.subtitle_offset_ms);
            saved
                .subtitle_track_data?
                .cues
                .into_iter()
                .find(|cue| {
                    cue.text == req.sentence && (cue.start_ms..cue.end_ms).contains(&caption_time)
                })?
                .speaker
        });
    let tags: Vec<String> = [
        ("Title", Some(anime_title.as_str())),
        ("Character", speaker.as_deref()),
    ]
    .into_iter()
    .filter_map(|(namespace, name)| {
        let name: String = name?
            .chars()
            .take(120)
            .filter(|c| !c.is_control())
            .map(|c| if c == ':' { '_' } else { c })
            .collect();
        let name = name.split_whitespace().collect::<Vec<_>>().join("_");
        (!name.is_empty()).then(|| format!("{namespace}::{name}"))
    })
    .collect();
    if !tags.is_empty() {
        anki.call::<()>(
            "addTags",
            json!({ "notes": [note_id], "tags": tags.join(" ") }),
        )
        .await?;
    }
    let episode_number = parse_episode_number(&file.name);
    let mined_word = match db.record_mined_word(
        None,
        &anime_key,
        &anime_title,
        &stream.info_hash,
        req.file_id,
        &file.name,
        episode_number,
        note_id,
        &word,
        reading.as_deref(),
        req.sentence.trim(),
        req.screenshot_ms,
    ) {
        Ok(rec) => Some(rec),
        Err(err) => {
            tracing::warn!(note_id, error = %err, "Failed persisting mined word history");
            None
        }
    };

    let mut excluded_non_def: BTreeSet<&str> = config
        .fields
        .values()
        .filter(|m| !m.field.is_empty())
        .map(|m| m.field.as_str())
        .collect();
    excluded_non_def.remove("");
    let sentence_audio_field = config
        .fields
        .get(&MiningField::Audio)
        .map(|m| m.field.as_str())
        .filter(|s| !s.is_empty());

    let definition = extract_definition_from_note(&latest_note_snapshot.fields, &excluded_non_def);
    let (word_audio_filename, word_audio_base64) = match extract_word_audio_filename_from_note(
        &latest_note_snapshot.fields,
        sentence_audio_field,
    ) {
        Some(fname) => match anki.retrieve_media(&fname).await {
            Ok(Some(b64)) => (Some(fname), Some(b64)),
            _ => (None, None),
        },
        None => (None, None),
    };

    let extra_fields: BTreeMap<String, String> = latest_note_snapshot
        .fields
        .iter()
        .filter(|(_, f)| {
            let trimmed = f.value.trim();
            !trimmed.is_empty() && !trimmed.starts_with("[sound:") && !trimmed.starts_with("<img")
        })
        .map(|(k, f)| (k.clone(), f.value.clone()))
        .collect();

    let (audio_filename, audio_base64) = match captured_audio {
        Some((name, b64)) => (Some(name), Some(b64)),
        None => (None, None),
    };
    let (screenshot_filename, screenshot_base64, screenshot_format) = match captured_screenshot {
        Some((name, b64, fmt)) => (Some(name), Some(b64), Some(fmt)),
        None => (None, None, None),
    };

    let shared_card = Some(SharedMinedCard {
        word,
        reading,
        definition,
        sentence: req.sentence.trim().to_string(),
        sentence_translation: None,
        word_audio_filename,
        word_audio_base64,
        audio_filename,
        audio_base64,
        screenshot_filename,
        screenshot_base64,
        screenshot_format,
        source: captured_source,
        speaker,
        anime_title,
        torrent_title: stream.name,
        info_hash: stream.info_hash,
        file_id: req.file_id,
        file_name: file.name.clone(),
        episode_number,
        timestamp_ms: req.screenshot_ms,
        tags,
        extra_fields,
    });

    Ok(MiningCaptureResponse {
        note_id,
        updated_fields,
        mined_word,
        shared_card,
    })
}

enum FieldValue<'a> {
    Image(Vec<u8>, &'a str),
    Audio(Vec<u8>),
    Text(String),
}

fn validate_note(
    note: &Note,
    model: &str,
    mappings: &[(&MiningField, &FieldMapping)],
) -> Result<()> {
    ensure!(
        note.model == model,
        "The latest note uses the \"{}\" note type. Yomitan and Miiru must use the same note type.",
        note.model
    );
    for (_, mapping) in mappings {
        ensure!(
            note.fields.contains_key(&mapping.field),
            "Anki field \"{}\" is missing. Refresh the field mappings in Settings → Mining.",
            mapping.field
        );
    }
    Ok(())
}

fn can_write(note: &Note, mapping: &FieldMapping) -> bool {
    mapping.overwrite || note.fields[&mapping.field].value.trim().is_empty()
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn strip_html_plain(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_tag = false;
    for ch in value.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .trim()
        .to_string()
}

fn strip_ruby_field(raw: &str) -> (String, Option<String>) {
    let mut base = String::with_capacity(raw.len());
    let mut reading = String::new();
    let lower = raw.to_ascii_lowercase();
    let mut pos = 0usize;
    while pos < raw.len() {
        let rest_lower = &lower[pos..];
        if rest_lower.starts_with("<rt") {
            if let Some(gt) = rest_lower.find('>') {
                let content_start = pos + gt + 1;
                if let Some(end_rel) = lower[content_start..].find("</rt>") {
                    reading.push_str(&raw[content_start..content_start + end_rel]);
                    pos = content_start + end_rel + 5;
                    continue;
                }
            }
        } else if rest_lower.starts_with("<rp") {
            if let Some(gt) = rest_lower.find('>') {
                let content_start = pos + gt + 1;
                if let Some(end_rel) = lower[content_start..].find("</rp>") {
                    pos = content_start + end_rel + 5;
                    continue;
                }
            }
        }
        let ch = raw[pos..].chars().next().unwrap();
        base.push(ch);
        pos += ch.len_utf8();
    }
    let clean_word = strip_html_plain(&base);
    let clean_reading = strip_html_plain(&reading);
    let reading_opt = (!clean_reading.is_empty() && clean_reading != clean_word)
        .then_some(clean_reading);
    (clean_word, reading_opt)
}

fn extract_word_and_reading_from_note(
    req_word: Option<&str>,
    note_fields: &BTreeMap<String, Field>,
    settings: &MiningSettings,
    sentence: &str,
    note_id: u64,
) -> (String, Option<String>) {
    let mut word = req_word
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let mut ruby_reading: Option<String> = None;

    if word.is_none() {
        if let Some(word_map) = settings
            .fields
            .get(&MiningField::Word)
            .map(|m| m.field.as_str())
            .filter(|f| !f.is_empty())
        {
            if let Some(field) = note_fields.get(word_map) {
                let (w, r) = strip_ruby_field(&field.value);
                if !w.is_empty() {
                    word = Some(w);
                    ruby_reading = r;
                }
            }
        }
    }

    if word.is_none() {
        for candidate in [
            "expression",
            "word",
            "vocab",
            "vocabulary",
            "term",
            "target",
            "front",
            "kanji",
            "単語",
            "表現",
            "見出し",
        ] {
            if let Some((_, field)) = note_fields
                .iter()
                .find(|(k, _)| k.trim().eq_ignore_ascii_case(candidate))
            {
                let (w, r) = strip_ruby_field(&field.value);
                if !w.is_empty() && !w.starts_with("[sound:") {
                    word = Some(w);
                    ruby_reading = r;
                    break;
                }
            }
        }
    }

    if word.is_none() {
        let excluded: BTreeSet<&str> = [
            MiningField::Sentence,
            MiningField::SentenceTranslation,
            MiningField::Audio,
            MiningField::Screenshot,
            MiningField::Source,
        ]
        .iter()
        .filter_map(|k| settings.fields.get(k))
        .map(|m| m.field.as_str())
        .filter(|s| !s.is_empty())
        .collect();

        for (name, field) in note_fields {
            if excluded.contains(name.as_str()) {
                continue;
            }
            let raw_trim = field.value.trim();
            if raw_trim.starts_with("<img") || raw_trim.starts_with("[sound:") {
                continue;
            }
            let (w, r) = strip_ruby_field(raw_trim);
            if !w.is_empty() && w.chars().count() <= 60 {
                word = Some(w);
                ruby_reading = r;
                break;
            }
        }
    }

    let mut reading = None;
    for candidate in [
        "reading",
        "furigana",
        "hiragana",
        "kana",
        "wordreading",
        "expressionreading",
        "読み",
        "ふりがな",
    ] {
        if let Some((_, field)) = note_fields
            .iter()
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(candidate))
        {
            let plain = strip_html_plain(&field.value);
            if !plain.is_empty() && !plain.starts_with("[sound:") {
                reading = Some(plain);
                break;
            }
        }
    }
    if reading.is_none() {
        for candidate in ["expressionfurigana", "wordfurigana"] {
            if let Some((_, field)) = note_fields
                .iter()
                .find(|(k, _)| k.trim().eq_ignore_ascii_case(candidate))
            {
                let (stripped_w, parsed_r) = strip_ruby_field(field.value.trim());
                if let Some(r) = parsed_r {
                    reading = Some(r);
                    break;
                } else if !stripped_w.is_empty() {
                    reading = Some(stripped_w);
                    break;
                }
            }
        }
    }
    if reading.is_none() {
        reading = ruby_reading;
    }

    let final_word = word.unwrap_or_else(|| {
        let fallback: String = sentence.trim().chars().take(24).collect();
        if fallback.is_empty() {
            format!("Note #{note_id}")
        } else {
            fallback
        }
    });
    if reading.as_deref() == Some(final_word.as_str()) {
        reading = None;
    }

    (final_word, reading)
}

fn extract_definition_from_note(
    note_fields: &BTreeMap<String, anki::Field>,
    excluded: &BTreeSet<&str>,
) -> Option<String> {
    const DEF_CANDIDATES: &[&str] = &[
        "definition",
        "definitions",
        "glossary",
        "maindefinition",
        "meaning",
        "meanings",
        "selectiontext",
        "english",
        "def",
        "意味",
        "語釈",
    ];
    for candidate in DEF_CANDIDATES {
        if let Some((name, field)) = note_fields
            .iter()
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(candidate))
        {
            if excluded.contains(name.as_str()) {
                continue;
            }
            let raw = field.value.trim();
            if !raw.is_empty() && !raw.starts_with("[sound:") && !raw.starts_with("<img") {
                return Some(raw.to_string());
            }
        }
    }
    None
}

fn extract_sound_filename(value: &str) -> Option<String> {
    let start = value.find("[sound:")?;
    let rest = &value[start + "[sound:".len()..];
    let end = rest.find(']')?;
    let fname = rest[..end].trim();
    (!fname.is_empty()).then(|| fname.to_string())
}

fn extract_word_audio_filename_from_note(
    note_fields: &BTreeMap<String, anki::Field>,
    sentence_audio_field: Option<&str>,
) -> Option<String> {
    const WORD_AUDIO_CANDIDATES: &[&str] = &[
        "expressionaudio",
        "wordaudio",
        "vocab_audio",
        "vocabularyaudio",
        "readingaudio",
        "expression_audio",
        "word_audio",
        "音声",
        "単語音声",
        "audio",
    ];
    for candidate in WORD_AUDIO_CANDIDATES {
        if let Some((name, field)) = note_fields
            .iter()
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(candidate))
        {
            if sentence_audio_field.is_some_and(|sf| sf.eq_ignore_ascii_case(name)) {
                continue;
            }
            if let Some(fname) = extract_sound_filename(&field.value) {
                return Some(fname);
            }
        }
    }
    None
}

fn is_valid_known_word(word: &str) -> bool {
    let trimmed = word.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("Note #")
        || trimmed.starts_with("[sound:")
        || trimmed.contains('<')
    {
        return false;
    }
    let char_count = trimmed.chars().count();
    if char_count == 0 || char_count > 28 {
        return false;
    }
    if char_count == 1 {
        let ch = trimmed.chars().next().unwrap();
        // Skip single kana / ASCII / punctuation so common particles don't light up whole lines.
        if ('\u{3040}'..='\u{30FF}').contains(&ch) || ch.is_ascii() {
            return false;
        }
    }
    trimmed
        .chars()
        .any(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
}

/// Retrieve headwords from the configured deck, with card review state.
pub async fn deck_words(http: &reqwest::Client, settings: &AppSettings) -> Result<Vec<AnkiWord>> {
    let config = &settings.mining;
    if config.deck.is_empty() {
        return Ok(Vec::new());
    }
    let anki = AnkiConnect::new(http, &settings.general.ankiconnect_url)?;
    let ids = anki.deck_note_ids(&config.deck).await?;
    let mut words = Vec::new();
    for chunk in ids.chunks(250) {
        let notes = anki.notes_batch(chunk).await?;
        let card_ids: Vec<_> = notes
            .iter()
            .flat_map(|note| note.cards.iter().copied())
            .collect();
        let mut cards_by_note: BTreeMap<u64, Vec<anki::Card>> = BTreeMap::new();
        for batch in card_ids.chunks(250) {
            let cards: Vec<anki::Card> = anki.call("cardsInfo", json!({ "cards": batch })).await?;
            for card in cards {
                if card.deck_name == config.deck {
                    cards_by_note.entry(card.note).or_default().push(card);
                }
            }
        }
        for note in notes {
            let Some(cards) = cards_by_note.get(&note.id) else {
                continue;
            };
            let (word, _) =
                extract_word_and_reading_from_note(None, &note.fields, config, "", note.id);
            let word = word.trim();
            if !is_valid_known_word(word) {
                continue;
            }

            // Sibling cards may have different intervals. Keep the strongest state per kind.
            for kind in [
                CardKind::Leech,
                CardKind::Young,
                CardKind::Mature,
                CardKind::Other,
            ] {
                let lapses = cards
                    .iter()
                    .filter(|card| {
                        let state = if note.is_leech() {
                            CardKind::Leech
                        } else if matches!(card.card_type, 2 | 3) && card.interval >= 21 {
                            CardKind::Mature
                        } else if matches!(card.card_type, 2 | 3) {
                            CardKind::Young
                        } else {
                            CardKind::Other
                        };
                        state == kind
                    })
                    .map(|card| card.lapses)
                    .max();
                if let Some(lapses) = lapses {
                    words.push(AnkiWord {
                        word: word.into(),
                        note_id: note.id,
                        kind,
                        lapses,
                        can_refresh: note.model == config.model,
                    });
                }
            }
        }
    }
    Ok(words)
}

/// Copy a shared Watch Together card directly into the user's configured Anki deck & note type.
pub async fn steal_card(
    db: &Database,
    http: &reqwest::Client,
    settings: &AppSettings,
    card: SharedMinedCard,
) -> Result<MiningStealResponse> {
    let config = &settings.mining;
    ensure!(
        !config.deck.is_empty() && !config.model.is_empty(),
        "Choose a deck and note type in Settings → Mining."
    );
    let target_word = card.word.trim().to_string();
    ensure!(!target_word.is_empty(), "Cannot steal a card with an empty word.");

    let anki = AnkiConnect::new(http, &settings.general.ankiconnect_url)?;
    let model_fields = anki.model_field_names(&config.model).await?;
    ensure!(
        !model_fields.is_empty(),
        "Anki note type \"{}\" has no fields.",
        config.model
    );

    // Check whether the configured deck already contains this word.
    let already_in_deck = match deck_words(http, settings).await {
        Ok(existing) => existing
            .into_iter()
            .any(|w| w.word.eq_ignore_ascii_case(&target_word)),
        Err(_) => false,
    };

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let prefix = format!("miiru-steal-{now_ms}");

    let mut fields: BTreeMap<String, String> = model_fields
        .iter()
        .map(|name| (name.clone(), String::new()))
        .collect();

    // Carry over compatible non-media extra fields (e.g. definitions / pitch / reading) first,
    // matching case-insensitively, then overwrite with Miiru's configured mappings.
    for (k, v) in &card.extra_fields {
        if let Some(slot) = fields.get_mut(k) {
            *slot = v.clone();
        } else if let Some((_, slot)) = fields
            .iter_mut()
            .find(|(target_k, _)| target_k.trim().eq_ignore_ascii_case(k.trim()))
        {
            if slot.trim().is_empty() {
                *slot = v.clone();
            }
        }
    }

    if let Some(reading) = card.reading.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        for candidate in [
            "reading",
            "furigana",
            "hiragana",
            "kana",
            "wordreading",
            "expressionreading",
            "expressionfurigana",
            "wordfurigana",
            "読み",
            "ふりがな",
        ] {
            if let Some((_, slot)) = fields
                .iter_mut()
                .find(|(k, _)| k.trim().eq_ignore_ascii_case(candidate))
            {
                if slot.trim().is_empty() {
                    *slot = escape_html(reading);
                }
                break;
            }
        }
    }

    if let Some(definition) = card
        .definition
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        for candidate in [
            "definition",
            "definitions",
            "glossary",
            "maindefinition",
            "meaning",
            "meanings",
            "selectiontext",
            "english",
            "def",
            "意味",
            "語釈",
        ] {
            if let Some((_, slot)) = fields
                .iter_mut()
                .find(|(k, _)| k.trim().eq_ignore_ascii_case(candidate))
            {
                if slot.trim().is_empty() {
                    *slot = definition.to_string();
                }
                break;
            }
        }
    }

    if let Some(word_map) = config.fields.get(&MiningField::Word).filter(|m| !m.field.is_empty()) {
        if let Some(slot) = fields.get_mut(&word_map.field) {
            *slot = escape_html(&target_word);
        }
    } else if let Some((_, slot)) = fields
        .iter_mut()
        .find(|(k, _)| {
            matches!(
                k.trim().to_ascii_lowercase().as_str(),
                "expression" | "word" | "vocab" | "vocabulary" | "term" | "target" | "front" | "kanji" | "単語" | "表現" | "見出し"
            )
        })
    {
        if slot.trim().is_empty() {
            *slot = escape_html(&target_word);
        }
    }

    if let Some(sent_map) = config
        .fields
        .get(&MiningField::Sentence)
        .filter(|m| !m.field.is_empty())
        && !card.sentence.trim().is_empty()
    {
        if let Some(slot) = fields.get_mut(&sent_map.field) {
            *slot = escape_html(&card.sentence).replace('\n', "<br>");
        }
    }

    if let Some(trans_map) = config
        .fields
        .get(&MiningField::SentenceTranslation)
        .filter(|m| !m.field.is_empty())
    {
        if let Some(slot) = fields.get_mut(&trans_map.field) {
            *slot = card
                .sentence_translation
                .as_deref()
                .map(|t| escape_html(t).replace('\n', "<br>"))
                .unwrap_or_default();
        }
    }

    if let Some(src_map) = config
        .fields
        .get(&MiningField::Source)
        .filter(|m| !m.field.is_empty())
    {
        if let Some(link) = card.source.as_deref().filter(|s| !s.trim().is_empty()) {
            if let Some(slot) = fields.get_mut(&src_map.field) {
                *slot = format!(
                    "<a href=\"{}\">{}</a>",
                    escape_html(link),
                    escape_html(link)
                );
            }
        }
    }

    if let (Some(img_map), Some(img_b64)) = (
        config
            .fields
            .get(&MiningField::Screenshot)
            .filter(|m| !m.field.is_empty()),
        card.screenshot_base64.as_deref(),
    ) {
        if let Ok(bytes) = STANDARD.decode(img_b64) {
            let ext = card
                .screenshot_format
                .as_deref()
                .unwrap_or("webp");
            let filename = format!("{prefix}-shot.{ext}");
            let stored = anki.store_media(filename, &bytes).await?;
            if let Some(slot) = fields.get_mut(&img_map.field) {
                *slot = format!("<img src=\"{}\">", escape_html(&stored));
            }
        }
    }

    if let (Some(audio_map), Some(audio_b64)) = (
        config
            .fields
            .get(&MiningField::Audio)
            .filter(|m| !m.field.is_empty()),
        card.audio_base64.as_deref(),
    ) {
        if let Ok(bytes) = STANDARD.decode(audio_b64) {
            let filename = format!("{prefix}-audio.mp3");
            let stored = anki.store_media(filename, &bytes).await?;
            if let Some(slot) = fields.get_mut(&audio_map.field) {
                *slot = format!("[sound:{stored}]");
            }
        }
    }

    if let Some(word_audio_b64) = card.word_audio_base64.as_deref() {
        if let Ok(bytes) = STANDARD.decode(word_audio_b64) {
            let ext = card
                .word_audio_filename
                .as_deref()
                .and_then(|n| n.rsplit_once('.').map(|(_, e)| e))
                .filter(|e| !e.is_empty() && e.len() <= 6)
                .unwrap_or("mp3");
            let filename = format!("{prefix}-word.{ext}");
            let stored = anki.store_media(filename, &bytes).await?;
            let sentence_audio_field = config
                .fields
                .get(&MiningField::Audio)
                .map(|m| m.field.as_str())
                .filter(|s| !s.is_empty());
            for candidate in [
                "expressionaudio",
                "wordaudio",
                "vocab_audio",
                "vocabularyaudio",
                "readingaudio",
                "expression_audio",
                "word_audio",
                "音声",
                "単語音声",
                "audio",
            ] {
                if let Some((_, slot)) = fields.iter_mut().find(|(k, _)| {
                    k.trim().eq_ignore_ascii_case(candidate)
                        && !sentence_audio_field.is_some_and(|sf| sf.eq_ignore_ascii_case(k))
                }) {
                    if slot.trim().is_empty() {
                        *slot = format!("[sound:{stored}]");
                    }
                    break;
                }
            }
        }
    }

    // Ensure the first field on the note type is populated so AnkiConnect addNote accepts it.
    if let Some(first_field) = model_fields.first() {
        if fields
            .get(first_field)
            .is_some_and(|v| v.trim().is_empty())
        {
            fields.insert(first_field.clone(), escape_html(&target_word));
        }
    }

    let mut tags = card.tags.clone();
    tags.push("miiru::stolen".to_string());
    if already_in_deck {
        tags.push("miiru::already_in_deck".to_string());
    }

    let note_id = anki
        .add_note(&config.deck, &config.model, fields, tags)
        .await?;

    let raw_title = if card.torrent_title.trim().is_empty() {
        card.anime_title.clone()
    } else {
        card.torrent_title.clone()
    };
    let anime_key = normalize_anime_group_key(&raw_title);
    let anime_title = if card.anime_title.trim().is_empty() {
        clean_anime_title(&raw_title)
    } else {
        card.anime_title.clone()
    };
    let mined_word = match db.record_mined_word(
        None,
        &anime_key,
        &anime_title,
        &card.info_hash,
        card.file_id,
        &card.file_name,
        card.episode_number,
        note_id,
        &target_word,
        card.reading.as_deref(),
        card.sentence.trim(),
        card.timestamp_ms,
    ) {
        Ok(rec) => Some(rec),
        Err(err) => {
            tracing::warn!(note_id, error = %err, "Failed persisting stolen word history");
            None
        }
    };

    Ok(MiningStealResponse {
        note_id,
        word: target_word,
        deck: config.deck.clone(),
        already_in_deck,
        mined_word,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn steal_card_checks_deck_duplicates_leaves_translation_blank_and_stores_media() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured_actions = Arc::new(parking_lot::Mutex::new(Vec::<serde_json::Value>::new()));
        let actions_srv = captured_actions.clone();

        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let actions_ref = actions_srv.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    loop {
                        let n = stream.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(hdr_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let hdr = String::from_utf8_lossy(&buf[..hdr_end]);
                            let content_len: usize = hdr
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    k.eq_ignore_ascii_case("content-length")
                                        .then(|| v.trim().parse().ok())
                                        .flatten()
                                })
                                .unwrap_or(0);
                            if buf.len() >= hdr_end + 4 + content_len {
                                let body_bytes = &buf[hdr_end + 4..hdr_end + 4 + content_len];
                                let req: serde_json::Value =
                                    serde_json::from_slice(body_bytes).unwrap();
                                actions_ref.lock().push(req.clone());
                                let result = match req["action"].as_str().unwrap_or("") {
                                    "modelFieldNames" => json!([
                                        "Word",
                                        "Reading",
                                        "Definition",
                                        "Sentence",
                                        "Translation",
                                        "ExpressionAudio",
                                        "Audio",
                                        "Image"
                                    ]),
                                    "findNotes" => json!([101u64]),
                                    "notesInfo" => json!([{
                                        "noteId": 101u64,
                                        "modelName": "Lapis",
                                        "cards": [201u64],
                                        "tags": [],
                                        "fields": {
                                            "Word": { "value": "覚悟" },
                                            "Reading": { "value": "かくご" },
                                            "Sentence": { "value": "" },
                                            "Translation": { "value": "" },
                                            "Audio": { "value": "" },
                                            "Image": { "value": "" }
                                        }
                                    }]),
                                    "cardsInfo" => json!([{
                                        "note": 101u64,
                                        "deckName": "Japanese",
                                        "type": 2,
                                        "interval": 30,
                                        "lapses": 0
                                    }]),
                                    "storeMediaFile" => json!(req["params"]["filename"]),
                                    "addNote" => json!(555u64),
                                    _ => json!(null),
                                };
                                let resp_body =
                                    serde_json::to_vec(&json!({ "result": result, "error": null }))
                                        .unwrap();
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    resp_body.len()
                                );
                                let _ = stream.write_all(resp.as_bytes()).await;
                                let _ = stream.write_all(&resp_body).await;
                                break;
                            }
                        }
                    }
                });
            }
        });

        let db = Database::open_in_memory().unwrap();
        let mut settings = AppSettings::default();
        settings.general.ankiconnect_url = format!("http://{addr}");
        settings.mining.deck = "Japanese".into();
        settings.mining.model = "Lapis".into();
        settings.mining.fields.insert(
            MiningField::Word,
            FieldMapping {
                field: "Word".into(),
                overwrite: true,
            },
        );
        settings.mining.fields.insert(
            MiningField::Sentence,
            FieldMapping {
                field: "Sentence".into(),
                overwrite: true,
            },
        );
        settings.mining.fields.insert(
            MiningField::SentenceTranslation,
            FieldMapping {
                field: "Translation".into(),
                overwrite: true,
            },
        );
        settings.mining.fields.insert(
            MiningField::Audio,
            FieldMapping {
                field: "Audio".into(),
                overwrite: true,
            },
        );
        settings.mining.fields.insert(
            MiningField::Screenshot,
            FieldMapping {
                field: "Image".into(),
                overwrite: true,
            },
        );

        let http = reqwest::Client::new();
        let card = SharedMinedCard {
            word: "覚悟".into(),
            reading: Some("かくご".into()),
            definition: Some("<ol><li>resolve; readiness</li></ol>".into()),
            sentence: "覚悟はできている。".into(),
            sentence_translation: None,
            word_audio_filename: Some("yomitan-word.ogg".into()),
            word_audio_base64: Some(STANDARD.encode(b"fake-word-ogg")),
            audio_filename: Some("clip.mp3".into()),
            audio_base64: Some(STANDARD.encode(b"fake-mp3-bytes")),
            screenshot_filename: Some("shot.webp".into()),
            screenshot_base64: Some(STANDARD.encode(b"fake-webp-bytes")),
            screenshot_format: Some("webp".into()),
            source: Some("http://127.0.0.1:3000/?t=1000".into()),
            speaker: None,
            anime_title: "Sample Series".into(),
            torrent_title: "[Sample] Sample Series - 01".into(),
            info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            file_id: 0,
            file_name: "Episode 01.mkv".into(),
            episode_number: Some(1),
            timestamp_ms: 1000,
            tags: vec!["Title::Sample_Series".into()],
            extra_fields: BTreeMap::new(),
        };

        let res = steal_card(&db, &http, &settings, card).await.unwrap();
        assert_eq!(res.note_id, 555);
        assert!(res.already_in_deck);
        assert_eq!(res.word, "覚悟");

        let actions = captured_actions.lock().clone();
        let add_note = actions
            .iter()
            .find(|a| a["action"] == "addNote")
            .expect("addNote called");
        let fields = &add_note["params"]["note"]["fields"];
        assert_eq!(fields["Word"], "覚悟");
        assert_eq!(fields["Reading"], "かくご");
        assert_eq!(fields["Definition"], "<ol><li>resolve; readiness</li></ol>");
        assert_eq!(fields["Sentence"], "覚悟はできている。");
        assert_eq!(fields["Translation"], "");
        assert!(fields["ExpressionAudio"].as_str().unwrap().starts_with("[sound:"));
        assert!(fields["Audio"].as_str().unwrap().starts_with("[sound:"));
        assert!(fields["Image"].as_str().unwrap().starts_with("<img src="));
        let tags: Vec<String> = serde_json::from_value(add_note["params"]["note"]["tags"].clone()).unwrap();
        assert!(tags.contains(&"miiru::already_in_deck".to_string()));
        assert!(tags.contains(&"miiru::stolen".to_string()));
    }
}
