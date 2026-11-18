mod anki;
mod media;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use miiru_shared::{
    clean_anime_title, normalize_anime_group_key, parse_episode_number,
    mining::{
        AnkiWord, CardKind, FieldMapping, LatestAnkiNoteResponse, MiningCaptureRequest,
        MiningCaptureResponse, MiningCatalog, MiningCatalogRequest, MiningField, MiningSettings,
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
            MiningField::Word => {
                let Some(word) = req.word.as_deref().map(str::trim).filter(|w| !w.is_empty())
                else {
                    continue;
                };
                FieldValue::Text(escape_html(word))
            }
            MiningField::Source => {
                let link = streams.source_link(&stream.info_hash, req.file_id, req.screenshot_ms);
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

    let mut fields = BTreeMap::new();
    if !values.is_empty() {
        // Anki or Yomitan may have edited the same note while capture was running.
        let note = anki.note(note_id).await?;
        validate_note(&note, &config.model, &mappings)?;
        let mut prefix = format!("miiru-{note_id}-{}-{}", stream.info_hash, req.file_id);
        if req.refresh_leech_media {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis();
            prefix.push_str(&format!("-refresh-{now}"));
        }
        for (mapping, value) in values {
            if !req.refresh_leech_media && !can_write(&note, mapping) {
                continue;
            }
            let html = match value {
                FieldValue::Image(bytes, format) => {
                    let filename = format!("{prefix}-{}.{}", req.screenshot_ms, format);
                    let stored = anki.store_media(filename, &bytes).await?;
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
                    format!("[sound:{stored}]")
                }
                FieldValue::Text(text) => text,
            };
            fields.insert(mapping.field.clone(), html);
        }
    }

    let updated_fields = fields.len();
    if updated_fields > 0 {
        anki.update_fields(note_id, fields).await?;
    }

    let (word, reading) = extract_word_and_reading_from_note(
        req.word.as_deref(),
        &note.fields,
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

    Ok(MiningCaptureResponse {
        note_id,
        updated_fields,
        mined_word,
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
