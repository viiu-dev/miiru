mod anki;
mod media;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE},
};
use miiru_shared::{
    clean_anime_title, normalize_anime_group_key, parse_episode_number,
    mining::{
        AnkiWord, CardKind, FieldMapping, LatestAnkiNoteResponse, MiningCaptureRequest,
        MiningCaptureResponse, MiningCatalog, MiningCatalogRequest, MiningField, MiningSettings,
        MiningStealResponse, PendingAnkiNote, SharedMinedCard,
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

fn note_to_pending(note: Note) -> PendingAnkiNote {
    let marker = format!("miiru-{}-", note.id);
    let already_enriched = note.fields.values().any(|f| f.value.contains(&marker));
    let field_texts = note
        .fields
        .values()
        .map(|f| strip_html_plain(&f.value))
        .filter(|s| !s.is_empty() && !s.starts_with("[sound:"))
        .collect();
    PendingAnkiNote {
        note_id: note.id,
        model_name: note.model,
        already_enriched,
        field_texts,
    }
}

pub async fn resolve_latest_note_id(
    http: &reqwest::Client,
    settings: &AppSettings,
) -> Result<Option<u64>> {
    let config = &settings.mining;
    if config.deck.is_empty() || config.model.is_empty() {
        return Ok(None);
    }
    let anki = AnkiConnect::new(http, &settings.general.ankiconnect_url)?;
    anki.latest_note_id_opt(&config.deck).await
}

pub async fn latest_note(
    http: &reqwest::Client,
    settings: &AppSettings,
    after_note_id: Option<u64>,
) -> Result<LatestAnkiNoteResponse> {
    let config = &settings.mining;
    if config.deck.is_empty() || config.model.is_empty() {
        return Ok(LatestAnkiNoteResponse::default());
    }
    let anki = AnkiConnect::new(http, &settings.general.ankiconnect_url)?;
    let ids = anki.deck_note_ids(&config.deck).await?;
    let Some(max_id) = ids.iter().copied().max() else {
        return Ok(LatestAnkiNoteResponse::default());
    };

    if let Some(after) = after_note_id {
        let mut newer: Vec<u64> = ids.into_iter().filter(|&id| id > after).collect();
        newer.sort_unstable();
        if newer.len() > 20 {
            let excess = newer.len() - 20;
            newer.drain(0..excess);
        }
        if newer.is_empty() {
            return Ok(LatestAnkiNoteResponse {
                note_id: Some(max_id),
                ..Default::default()
            });
        }
        let mut notes = anki.notes_batch(&newer).await?;
        notes.sort_by_key(|n| n.id);
        let new_notes: Vec<PendingAnkiNote> = notes.into_iter().map(note_to_pending).collect();
        let latest = new_notes.last().cloned();
        return Ok(LatestAnkiNoteResponse {
            note_id: latest.as_ref().map(|n| n.note_id).or(Some(max_id)),
            model_name: latest.as_ref().map(|n| n.model_name.clone()),
            already_enriched: latest.as_ref().is_some_and(|n| n.already_enriched),
            field_texts: latest.map(|n| n.field_texts).unwrap_or_default(),
            new_notes,
            anki_reachable: true,
        });
    }

    let pending = note_to_pending(anki.note(max_id).await?);
    Ok(LatestAnkiNoteResponse {
        note_id: Some(pending.note_id),
        model_name: Some(pending.model_name),
        already_enriched: pending.already_enriched,
        field_texts: pending.field_texts,
        new_notes: Vec::new(),
        anki_reachable: true,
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
    let model = if req.refresh_leech_media {
        note.model.as_str()
    } else {
        config.model.as_str()
    };
    validate_note(&note, model, &mappings)?;
    let mut reference_cards = Vec::new();
    let mut reference_fields = None;
    if req.refresh_leech_media {
        ensure!(
            req.note_id.is_some() && note.is_leech(),
            "The selected note is no longer a leech."
        );
        let decks = anki
            .call::<BTreeMap<String, Vec<u64>>>("getDecks", json!({ "cards": note.cards }))
            .await?;
        ensure!(
            decks
                .keys()
                .any(|deck| deck == &config.deck || config.reference_decks.contains_key(deck)),
            "The selected leech is outside your configured decks."
        );
        reference_fields = decks.keys()
            .find_map(|deck| config.reference_decks.get(deck))
            .map(|field| reference_word_fields(config, field));
        reference_cards.extend(
            decks
                .into_iter()
                .filter(|(deck, _)| {
                    deck != &config.deck && config.reference_decks.contains_key(deck)
                })
                .flat_map(|(_, cards)| cards),
        );
    }

    let mut captured_source: Option<String> = None;
    let mut values = Vec::new();
    for &(&kind, mapping) in &mappings {
        if !req.refresh_leech_media && !can_write_field(kind, &note, mapping) {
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
        values.push((kind, mapping, value));
    }

    let mut captured_audio: Option<(String, String)> = None;
    let mut captured_screenshot: Option<(String, String, String)> = None;
    let mut fields = BTreeMap::new();
    let latest_note_snapshot = if !values.is_empty() {
        // Anki or Yomitan may have edited the same note while capture was running.
        let fresh_note = anki.note(note_id).await?;
        validate_note(&fresh_note, model, &mappings)?;
        let mut prefix = format!("miiru-{note_id}-{}-{}", stream.info_hash, req.file_id);
        if req.refresh_leech_media {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis();
            prefix.push_str(&format!("-refresh-{now}"));
        }
        for (kind, mapping, value) in values {
            if !req.refresh_leech_media && !can_write_field(kind, &fresh_note, mapping) {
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

    let (word, reading, identified_term) = extract_word_and_reading_from_note(
        req.word.as_deref(),
        &latest_note_snapshot.fields,
        reference_fields.as_ref().unwrap_or(config),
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
    if req.refresh_leech_media && !reference_cards.is_empty() {
        anki.call::<()>(
            "changeDeck",
            json!({ "cards": reference_cards, "deck": config.deck }),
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
        identified_term.then_some((
            &settings.shinchoku,
            Some(&streams.source_link(&stream.info_hash, req.file_id, req.screenshot_ms)),
            req.local_hour,
        )),
    ) {
        Ok(rec) => Some(rec),
        Err(err) => {
            tracing::warn!(note_id, error = %err, "Failed persisting mined word history");
            None
        }
    };

    let sentence_audio_field = config
        .fields
        .get(&MiningField::Audio)
        .map(|m| m.field.as_str())
        .filter(|s| !s.is_empty());
    let screenshot_field = config
        .fields
        .get(&MiningField::Screenshot)
        .map(|m| m.field.as_str())
        .filter(|s| !s.is_empty());
    let mut excluded_non_def: BTreeSet<&str> = [
        MiningField::Word,
        MiningField::Sentence,
        MiningField::SentenceTranslation,
        MiningField::Audio,
        MiningField::Screenshot,
        MiningField::Source,
    ]
    .iter()
    .filter_map(|k| config.fields.get(k))
    .map(|m| m.field.as_str())
    .filter(|s| !s.is_empty())
    .collect();
    excluded_non_def.remove("");

    let definition = extract_definition_from_note(&latest_note_snapshot.fields, &excluded_non_def);
    let word_audio_info = extract_word_audio_from_note(
        &latest_note_snapshot.fields,
        sentence_audio_field,
        screenshot_field,
    );
    let word_audio_source_field = word_audio_info.as_ref().map(|(f, _)| f.clone());
    let mut retrieved_word_audio: Vec<(String, String)> = Vec::new();
    if let Some((source_field, filenames)) = word_audio_info {
        for fname in filenames {
            if retrieved_word_audio.len() >= 3 {
                break;
            }
            let mut b64_opt = match anki.retrieve_media(&fname).await {
                Ok(Some(b64)) => Some(b64),
                Ok(None) => None,
                Err(err) => {
                    tracing::warn!(
                        field = %source_field,
                        filename = %fname,
                        error = %err,
                        "Failed retrieving word audio media from Anki"
                    );
                    None
                }
            };
            if b64_opt.is_none() {
                if let Ok(decoded) = urlencoding::decode(&fname) {
                    if decoded.as_ref() != fname {
                        match anki.retrieve_media(decoded.as_ref()).await {
                            Ok(Some(b64)) => b64_opt = Some(b64),
                            Ok(None) => {}
                            Err(err) => {
                                tracing::warn!(
                                    field = %source_field,
                                    filename = %decoded,
                                    error = %err,
                                    "Failed retrieving URL-decoded word audio media from Anki"
                                );
                            }
                        }
                    }
                }
            }
            if let Some(b64) = b64_opt {
                retrieved_word_audio.push((fname, b64));
            } else {
                tracing::warn!(
                    field = %source_field,
                    filename = %fname,
                    "AnkiConnect retrieveMediaFile returned empty or missing word audio"
                );
            }
        }
    }
    let (word_audio_filename, word_audio_base64, extra_word_audio) = {
        let mut iter = retrieved_word_audio.into_iter();
        let primary = iter.next();
        let rest: Vec<(String, String)> = iter.collect();
        match primary {
            Some((fname, b64)) => (Some(fname), Some(b64), rest),
            None => (None, None, rest),
        }
    };

    let sentence_audio_norm = sentence_audio_field.map(normalize_field_key);
    let screenshot_norm = screenshot_field.map(normalize_field_key);
    let word_audio_source_norm = word_audio_source_field.as_deref().map(normalize_field_key);

    let mut extra_fields: BTreeMap<String, String> = latest_note_snapshot
        .fields
        .iter()
        .filter(|(k, f)| {
            let trimmed = f.value.trim();
            let k_norm = normalize_field_key(k);
            if trimmed.is_empty()
                || sentence_audio_norm.as_deref() == Some(k_norm.as_str())
                || screenshot_norm.as_deref() == Some(k_norm.as_str())
                || word_audio_source_norm.as_deref() == Some(k_norm.as_str())
                || is_sound_only_value(trimmed)
            {
                return false;
            }
            if trimmed.starts_with("<img") && strip_html_plain(trimmed).is_empty() {
                return false;
            }
            true
        })
        .map(|(k, f)| (k.clone(), f.value.clone()))
        .collect();

    if let Some(ref def) = definition {
        extra_fields.insert("__miiru_definition".to_string(), def.clone());
    }
    if let Some(ref r) = reading {
        extra_fields.insert("__miiru_reading".to_string(), r.clone());
    }
    if let Some(ref src_field) = word_audio_source_field {
        extra_fields.insert("__miiru_word_audio_field".to_string(), src_field.clone());
    }
    if let (Some(fname), Some(b64)) = (&word_audio_filename, &word_audio_base64) {
        extra_fields.insert("__miiru_word_audio_filename".to_string(), fname.clone());
        extra_fields.insert("__miiru_word_audio_base64".to_string(), b64.clone());
    }
    if !extra_word_audio.is_empty() {
        if let Ok(json_str) = serde_json::to_string(&extra_word_audio) {
            extra_fields.insert("__miiru_word_audio_extra".to_string(), json_str);
        }
    }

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

fn can_write_field(kind: MiningField, note: &Note, mapping: &FieldMapping) -> bool {
    let is_empty = note.fields[&mapping.field].value.trim().is_empty();
    match kind {
        // Never overwrite a note's existing front/word field (e.g. written by Yomitan).
        MiningField::Word => is_empty,
        _ => mapping.overwrite || is_empty,
    }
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
) -> (String, Option<String>, bool) {
    let mut word: Option<String> = None;
    let mut ruby_reading: Option<String> = None;

    // Prefer the note's own headword/front field so an outdated request word never overrides the card.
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
        word = req_word
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
    }

    let identified_term = word.is_some();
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

    (final_word, reading, identified_term)
}

const PRIMARY_DEF_CANDIDATES: &[&str] = &[
    "maindefinition",
    "primarydefinition",
    "definition",
    "definitions",
    "glossary",
    "glossary1",
    "meaning",
    "meanings",
    "wordmeaning",
    "vocabmeaning",
    "vocabularyenglish",
    "vocabdef",
    "back",
    "english",
    "def",
    "explanation",
    "secondarydefinition",
    "extradefinitions",
    "意味",
    "語釈",
    "解説",
    "説明",
    "訳",
];

const SECONDARY_DEF_CANDIDATES: &[&str] = &["selectiontext", "paselectiontext"];

fn normalize_field_key(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

fn is_valid_definition_value(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || is_sound_only_value(trimmed) {
        return false;
    }
    if trimmed.starts_with("<img") && strip_html_plain(trimmed).is_empty() {
        return false;
    }
    true
}

fn is_fuzzy_def_key(norm_key: &str) -> bool {
    norm_key != "definitionpicture"
        && !norm_key.starts_with("__miiru_")
        && (norm_key.contains("def")
            || norm_key.contains("gloss")
            || norm_key.contains("mean")
            || norm_key.contains("back")
            || norm_key.contains("expl")
            || norm_key.contains("意味")
            || norm_key.contains("語釈")
            || norm_key.contains("解説"))
}

fn extract_definition_from_map(
    fields: &BTreeMap<String, String>,
    excluded: &BTreeSet<&str>,
) -> Option<String> {
    let excluded_norm: BTreeSet<String> = excluded.iter().map(|s| normalize_field_key(s)).collect();
    for candidate in PRIMARY_DEF_CANDIDATES {
        if let Some((name, val)) = fields
            .iter()
            .find(|(k, _)| normalize_field_key(k) == *candidate)
        {
            if excluded_norm.contains(&normalize_field_key(name)) {
                continue;
            }
            if is_valid_definition_value(val) {
                return Some(val.trim().to_string());
            }
        }
    }
    for (name, val) in fields {
        let norm = normalize_field_key(name);
        if excluded_norm.contains(&norm) {
            continue;
        }
        if is_fuzzy_def_key(&norm) && is_valid_definition_value(val) {
            return Some(val.trim().to_string());
        }
    }
    for candidate in SECONDARY_DEF_CANDIDATES {
        if let Some((name, val)) = fields
            .iter()
            .find(|(k, _)| normalize_field_key(k) == *candidate)
        {
            if excluded_norm.contains(&normalize_field_key(name)) {
                continue;
            }
            if is_valid_definition_value(val) {
                return Some(val.trim().to_string());
            }
        }
    }
    None
}

fn extract_definition_from_note(
    note_fields: &BTreeMap<String, anki::Field>,
    excluded: &BTreeSet<&str>,
) -> Option<String> {
    let plain_map: BTreeMap<String, String> = note_fields
        .iter()
        .map(|(k, f)| (k.clone(), f.value.clone()))
        .collect();
    extract_definition_from_map(&plain_map, excluded)
}

const WORD_AUDIO_CANDIDATES: &[&str] = &[
    "expressionaudio",
    "wordaudio",
    "vocabaudio",
    "vocabularyaudio",
    "termaudio",
    "readingaudio",
    "kanaaudio",
    "kanjiaudio",
    "pronunciationaudio",
    "pronunciation",
    "wordsound",
    "expressionsound",
    "vocabsound",
    "audioword",
    "wordaudio1",
    "expressionaudio1",
    "audio1",
    "sound",
    "voice",
    "音声",
    "単語音声",
    "発音",
    "発音音声",
    "読み音声",
    "語彙音声",
    "audio",
];

fn is_sentence_audio_key(norm_key: &str) -> bool {
    norm_key.contains("sentence")
        || norm_key.contains("example")
        || norm_key.contains("context")
        || norm_key.contains("clip")
        || norm_key.contains("dialogue")
        || norm_key.contains("line")
        || norm_key.contains("例文")
        || norm_key.contains("文音声")
}

fn is_fuzzy_word_audio_key(norm_key: &str) -> bool {
    !norm_key.starts_with("__miiru_")
        && !is_sentence_audio_key(norm_key)
        && !norm_key.starts_with("is")
        && !norm_key.ends_with("card")
        && !norm_key.contains("flag")
        && !norm_key.contains("toggle")
        && !norm_key.contains("picture")
        && !norm_key.contains("image")
        && (norm_key.contains("audio")
            || norm_key.contains("sound")
            || norm_key.contains("pronunc")
            || norm_key.contains("voice")
            || norm_key.contains("音声")
            || norm_key.contains("発音"))
}

fn unescape_html_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
}

fn extract_sound_filenames(value: &str) -> Vec<String> {
    let lower = value.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("[sound:") {
        let content_start = pos + rel + "[sound:".len();
        let Some(end_rel) = lower[content_start..].find(']') else {
            break;
        };
        let raw_fname = unescape_html_entities(&value[content_start..content_start + end_rel]);
        let fname = raw_fname.trim().to_string();
        if !fname.is_empty() && !out.contains(&fname) {
            out.push(fname);
        }
        pos = content_start + end_rel + 1;
    }
    out
}

fn strip_sound_tags(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    let mut out = String::with_capacity(value.len());
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("[sound:") {
        let tag_start = pos + rel;
        out.push_str(&value[pos..tag_start]);
        let content_start = tag_start + "[sound:".len();
        let Some(end_rel) = lower[content_start..].find(']') else {
            out.push_str(&value[tag_start..]);
            pos = value.len();
            break;
        };
        pos = content_start + end_rel + 1;
    }
    out.push_str(&value[pos..]);
    out
}

fn contains_sound_tag(value: &str) -> bool {
    !extract_sound_filenames(value).is_empty()
}

fn is_sound_only_value(value: &str) -> bool {
    contains_sound_tag(value) && strip_html_plain(&strip_sound_tags(value)).is_empty()
}

fn decode_base64_lenient(raw: &str) -> Option<Vec<u8>> {
    let trimmed = raw.trim();
    let payload = if trimmed
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
    {
        trimmed
            .split_once(";base64,")
            .map(|(_, after)| after)
            .unwrap_or(trimmed)
    } else {
        trimmed
    };
    let cleaned: String = payload
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    STANDARD
        .decode(&cleaned)
        .or_else(|_| STANDARD_NO_PAD.decode(&cleaned))
        .or_else(|_| URL_SAFE.decode(&cleaned))
        .ok()
}

fn is_miiru_sentence_audio_file(fname: &str) -> bool {
    let lower = fname.to_ascii_lowercase();
    lower.starts_with("miiru-") && !lower.starts_with("miiru-steal-")
}

fn non_sentence_sound_files(value: &str) -> Vec<String> {
    extract_sound_filenames(value)
        .into_iter()
        .filter(|f| !is_miiru_sentence_audio_file(f))
        .collect()
}

fn extract_word_audio_from_note(
    note_fields: &BTreeMap<String, anki::Field>,
    sentence_audio_field: Option<&str>,
    screenshot_field: Option<&str>,
) -> Option<(String, Vec<String>)> {
    let sentence_norm = sentence_audio_field.map(normalize_field_key);
    let screenshot_norm = screenshot_field.map(normalize_field_key);
    let is_excluded = |name: &str| {
        let norm = normalize_field_key(name);
        sentence_norm.as_deref() == Some(norm.as_str())
            || screenshot_norm.as_deref() == Some(norm.as_str())
            || is_sentence_audio_key(&norm)
    };

    for candidate in WORD_AUDIO_CANDIDATES {
        if let Some((name, field)) = note_fields
            .iter()
            .find(|(k, _)| normalize_field_key(k) == *candidate && !is_excluded(k))
        {
            let files = non_sentence_sound_files(&field.value);
            if !files.is_empty() {
                return Some((name.clone(), files));
            }
        }
    }

    for (name, field) in note_fields {
        if is_excluded(name) {
            continue;
        }
        let norm = normalize_field_key(name);
        if is_fuzzy_word_audio_key(&norm) {
            let files = non_sentence_sound_files(&field.value);
            if !files.is_empty() {
                return Some((name.clone(), files));
            }
        }
    }

    for (name, field) in note_fields {
        if is_excluded(name) {
            continue;
        }
        let files = non_sentence_sound_files(&field.value);
        if !files.is_empty() {
            return Some((name.clone(), files));
        }
    }

    None
}

fn find_word_audio_target_field(
    fields: &BTreeMap<String, String>,
    mapped_norm: &BTreeSet<String>,
    source_field_hint: Option<&str>,
) -> Option<String> {
    for candidate in WORD_AUDIO_CANDIDATES {
        if let Some(name) = fields.keys().find(|k| {
            let norm = normalize_field_key(k);
            norm == *candidate && !mapped_norm.contains(&norm) && !is_sentence_audio_key(&norm)
        }) {
            return Some(name.clone());
        }
    }

    if let Some(name) = fields.keys().find(|k| {
        let norm = normalize_field_key(k);
        !mapped_norm.contains(&norm) && is_fuzzy_word_audio_key(&norm)
    }) {
        return Some(name.clone());
    }

    if let Some(hint) = source_field_hint.map(str::trim).filter(|s| !s.is_empty()) {
        let hint_norm = normalize_field_key(hint);
        if !hint_norm.is_empty()
            && !mapped_norm.contains(&hint_norm)
            && !is_sentence_audio_key(&hint_norm)
        {
            if let Some(name) = fields
                .keys()
                .find(|k| k.as_str() == hint || normalize_field_key(k) == hint_norm)
            {
                return Some(name.clone());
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

fn reference_word_fields(config: &MiningSettings, field: &str) -> MiningSettings {
    let mut scoped = config.clone();
    scoped.fields.remove(&MiningField::Word);
    if !field.trim().is_empty() {
        scoped.fields.insert(MiningField::Word, FieldMapping {
            field: field.trim().into(),
            overwrite: false,
        });
    }
    scoped
}

/// Retrieve headwords from the configured deck, with card review state.
pub async fn deck_words(http: &reqwest::Client, settings: &AppSettings) -> Result<Vec<AnkiWord>> {
    let config = &settings.mining;
    let mut decks = config.reference_decks.clone();
    if !config.deck.is_empty() {
        decks.insert(config.deck.clone(), String::new());
    }
    let anki = AnkiConnect::new(http, &settings.general.ankiconnect_url)?;
    let mut words = Vec::new();
    for (deck, field) in decks {
        let ids = anki.deck_note_ids(&deck).await?;
        let reference_fields = (deck != config.deck).then(|| reference_word_fields(config, &field));
        let fields = reference_fields.as_ref().unwrap_or(config);
        for chunk in ids.chunks(250) {
            let notes = anki.notes_batch(chunk).await?;
            let card_ids: Vec<_> = notes
                .iter()
                .flat_map(|note| note.cards.iter().copied())
                .collect();
            let mut cards_by_note: BTreeMap<u64, Vec<anki::Card>> = BTreeMap::new();
            for batch in card_ids.chunks(250) {
                let cards: Vec<anki::Card> =
                    anki.call("cardsInfo", json!({ "cards": batch })).await?;
                for card in cards {
                    if card.deck_name == deck {
                        cards_by_note.entry(card.note).or_default().push(card);
                    }
                }
            }
            for note in notes {
                let Some(cards) = cards_by_note.get(&note.id) else {
                    continue;
                };
                let (word, _, _) =
                    extract_word_and_reading_from_note(None, &note.fields, fields, "", note.id);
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
                            can_refresh: !config.deck.is_empty()
                                && config.fields.iter().any(|(kind, mapping)| {
                                    matches!(kind, MiningField::Audio | MiningField::Screenshot)
                                        && !mapping.field.is_empty()
                                })
                                && config
                                    .fields
                                    .iter()
                                    .filter(|(kind, mapping)| {
                                        matches!(kind, MiningField::Audio | MiningField::Screenshot)
                                            && !mapping.field.is_empty()
                                    })
                                    .all(|(_, mapping)| note.fields.contains_key(&mapping.field)),
                        });
                    }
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
    // matching exact then normalized keys, then cross-map definition / reading / word audio.
    for (k, v) in &card.extra_fields {
        if k.starts_with("__miiru_") || is_sound_only_value(v) {
            continue;
        }
        let k_norm = normalize_field_key(k);
        if let Some(slot) = fields.get_mut(k) {
            if slot.trim().is_empty() {
                *slot = v.clone();
            }
        } else if let Some((_, slot)) = fields
            .iter_mut()
            .find(|(target_k, _)| normalize_field_key(target_k) == k_norm)
        {
            if slot.trim().is_empty() {
                *slot = v.clone();
            }
        }
    }

    let resolved_reading = card
        .reading
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            card.extra_fields
                .get("__miiru_reading")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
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
                if let Some((_, val)) = card
                    .extra_fields
                    .iter()
                    .find(|(k, _)| normalize_field_key(k) == candidate)
                {
                    let (stripped_w, parsed_r) = strip_ruby_field(val.trim());
                    if let Some(r) = parsed_r.filter(|r| !r.is_empty()) {
                        return Some(r);
                    }
                    if !stripped_w.is_empty() {
                        return Some(stripped_w);
                    }
                }
            }
            None
        });

    if let Some(reading) = resolved_reading.as_deref() {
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
                .find(|(k, _)| normalize_field_key(k) == candidate)
            {
                if slot.trim().is_empty() {
                    *slot = escape_html(reading);
                }
                break;
            }
        }
    }

    let mapped_names: BTreeSet<&str> = [
        MiningField::Word,
        MiningField::Sentence,
        MiningField::SentenceTranslation,
        MiningField::Audio,
        MiningField::Screenshot,
        MiningField::Source,
    ]
    .iter()
    .filter_map(|k| config.fields.get(k))
    .map(|m| m.field.as_str())
    .filter(|s| !s.is_empty())
    .collect();

    let resolved_definition = card
        .definition
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            card.extra_fields
                .get("__miiru_definition")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| extract_definition_from_map(&card.extra_fields, &mapped_names));

    let mapped_norm: BTreeSet<String> =
        mapped_names.iter().map(|s| normalize_field_key(s)).collect();

    if let Some(definition) = resolved_definition.as_deref() {
        let has_primary_def_populated = fields.iter().any(|(k, v)| {
            let norm = normalize_field_key(k);
            !mapped_norm.contains(&norm)
                && !SECONDARY_DEF_CANDIDATES.contains(&norm.as_str())
                && (PRIMARY_DEF_CANDIDATES.contains(&norm.as_str()) || is_fuzzy_def_key(&norm))
                && !v.trim().is_empty()
        });

        if !has_primary_def_populated {
            let mut filled = false;
            for candidate in PRIMARY_DEF_CANDIDATES {
                if mapped_norm.contains(*candidate) {
                    continue;
                }
                if let Some((_, slot)) = fields
                    .iter_mut()
                    .find(|(k, _)| normalize_field_key(k) == *candidate)
                {
                    if slot.trim().is_empty() {
                        *slot = definition.to_string();
                        filled = true;
                        break;
                    }
                }
            }
            if !filled {
                if let Some((_, slot)) = fields.iter_mut().find(|(k, _)| {
                    let norm = normalize_field_key(k);
                    !mapped_norm.contains(&norm)
                        && !SECONDARY_DEF_CANDIDATES.contains(&norm.as_str())
                        && is_fuzzy_def_key(&norm)
                }) {
                    if slot.trim().is_empty() {
                        *slot = definition.to_string();
                        filled = true;
                    }
                }
            }
            if !filled {
                for candidate in SECONDARY_DEF_CANDIDATES {
                    if mapped_norm.contains(*candidate) {
                        continue;
                    }
                    if let Some((_, slot)) = fields
                        .iter_mut()
                        .find(|(k, _)| normalize_field_key(k) == *candidate)
                    {
                        if slot.trim().is_empty() {
                            *slot = definition.to_string();
                            break;
                        }
                    }
                }
            }
        }

        // If the target note type is Lapis-like (MainDefinition + Glossary), ensure MainDefinition is not blank
        // when Glossary came from extra_fields or vice versa.
        if let Some((_, main_slot)) = fields
            .iter_mut()
            .find(|(k, _)| normalize_field_key(k) == "maindefinition")
        {
            if main_slot.trim().is_empty() && !mapped_norm.contains("maindefinition") {
                *main_slot = definition.to_string();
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
        if let Some(bytes) = decode_base64_lenient(img_b64) {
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
        if let Some(bytes) = decode_base64_lenient(audio_b64) {
            let filename = format!("{prefix}-audio.mp3");
            let stored = anki.store_media(filename, &bytes).await?;
            if let Some(slot) = fields.get_mut(&audio_map.field) {
                *slot = format!("[sound:{stored}]");
            }
        }
    }

    let mut word_audio_clips: Vec<(Option<String>, String)> = Vec::new();
    let word_audio_b64_opt = card
        .word_audio_base64
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            card.extra_fields
                .get("__miiru_word_audio_base64")
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });
    let word_audio_fname_opt = card
        .word_audio_filename
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            card.extra_fields
                .get("__miiru_word_audio_filename")
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });
    if let Some(b64) = word_audio_b64_opt {
        word_audio_clips.push((word_audio_fname_opt.map(ToString::to_string), b64.to_string()));
    }
    if let Some(extra_json) = card.extra_fields.get("__miiru_word_audio_extra") {
        if let Ok(extra_list) = serde_json::from_str::<Vec<(String, String)>>(extra_json) {
            for (fname, b64) in extra_list {
                if word_audio_clips.len() >= 3 {
                    break;
                }
                let fname_trim = fname.trim();
                let b64_trim = b64.trim();
                if !b64_trim.is_empty() {
                    word_audio_clips.push((
                        (!fname_trim.is_empty()).then(|| fname_trim.to_string()),
                        b64_trim.to_string(),
                    ));
                }
            }
        }
    }

    if !word_audio_clips.is_empty() {
        let source_hint = card
            .extra_fields
            .get("__miiru_word_audio_field")
            .map(String::as_str);
        if let Some(target_field) = find_word_audio_target_field(&fields, &mapped_norm, source_hint) {
            let mut stored_tags = Vec::new();
            for (idx, (fname_opt, b64)) in word_audio_clips.into_iter().enumerate() {
                let Some(bytes) = decode_base64_lenient(&b64) else {
                    tracing::warn!(
                        word = %target_word,
                        field = %target_field,
                        clip_index = idx,
                        "Failed decoding Yomitan word audio base64 while stealing card"
                    );
                    continue;
                };
                let ext = fname_opt
                    .as_deref()
                    .and_then(|n| n.rsplit_once('.').map(|(_, e)| e.trim()))
                    .filter(|e| {
                        !e.is_empty() && e.len() <= 6 && e.chars().all(|c| c.is_ascii_alphanumeric())
                    })
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_else(|| "mp3".to_string());
                let filename = if idx == 0 {
                    format!("{prefix}-word.{ext}")
                } else {
                    format!("{prefix}-word-{idx}.{ext}")
                };
                let stored = anki.store_media(filename, &bytes).await?;
                stored_tags.push(format!("[sound:{stored}]"));
            }
            if !stored_tags.is_empty() {
                if let Some(slot) = fields.get_mut(&target_field) {
                    if slot.trim().is_empty() || contains_sound_tag(slot) {
                        *slot = stored_tags.concat();
                    }
                }
            }
        } else {
            tracing::warn!(
                model = %config.model,
                word = %target_word,
                "No compatible word audio field found on target Anki note type while stealing card"
            );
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
        (!already_in_deck).then_some((&settings.shinchoku, card.source.as_deref(), None)),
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

    #[tokio::test]
    async fn steal_card_maps_yomitan_definition_reading_and_word_audio_onto_lapis_via_extra_fields() {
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
                                        "Expression",
                                        "ExpressionFurigana",
                                        "ExpressionReading",
                                        "ExpressionAudio",
                                        "SelectionText",
                                        "MainDefinition",
                                        "Sentence",
                                        "SentenceAudio",
                                        "Picture",
                                        "Glossary",
                                        "MiscInfo"
                                    ]),
                                    "findNotes" => json!([]),
                                    "storeMediaFile" => json!(req["params"]["filename"]),
                                    "addNote" => json!(777u64),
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
        settings.mining.deck = "Japanese::Mining".into();
        settings.mining.model = "Lapis".into();
        settings.mining.fields.insert(
            MiningField::Word,
            FieldMapping { field: "Expression".into(), overwrite: true },
        );
        settings.mining.fields.insert(
            MiningField::Sentence,
            FieldMapping { field: "Sentence".into(), overwrite: true },
        );
        settings.mining.fields.insert(
            MiningField::Audio,
            FieldMapping { field: "SentenceAudio".into(), overwrite: true },
        );
        settings.mining.fields.insert(
            MiningField::Screenshot,
            FieldMapping { field: "Picture".into(), overwrite: true },
        );

        let mut extra = BTreeMap::new();
        extra.insert("__miiru_definition".into(), "<ul><li>duty; mission</li></ul>".into());
        extra.insert("__miiru_reading".into(), "にんむ".into());
        extra.insert("__miiru_word_audio_filename".into(), "ninmu.mp3".into());
        extra.insert("__miiru_word_audio_base64".into(), STANDARD.encode(b"word-audio"));

        let card = SharedMinedCard {
            word: "任務".into(),
            reading: None,
            definition: None,
            sentence: "重要任務があるから".into(),
            sentence_translation: None,
            word_audio_filename: None,
            word_audio_base64: None,
            audio_filename: None,
            audio_base64: None,
            screenshot_filename: None,
            screenshot_base64: None,
            screenshot_format: None,
            source: None,
            speaker: None,
            anime_title: "Sample Series".into(),
            torrent_title: "[Sample] Sample Series - 01".into(),
            info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            file_id: 0,
            file_name: "Episode 01.mkv".into(),
            episode_number: Some(1),
            timestamp_ms: 5000,
            tags: Vec::new(),
            extra_fields: extra,
        };

        let http = reqwest::Client::new();
        let res = steal_card(&db, &http, &settings, card).await.unwrap();
        assert_eq!(res.note_id, 777);

        let actions = captured_actions.lock().clone();
        let add_note = actions
            .iter()
            .find(|a| a["action"] == "addNote")
            .expect("addNote called");
        let fields = &add_note["params"]["note"]["fields"];
        assert_eq!(fields["Expression"], "任務");
        assert_eq!(fields["ExpressionReading"], "にんむ");
        assert_eq!(fields["MainDefinition"], "<ul><li>duty; mission</li></ul>");
        assert!(fields["ExpressionAudio"].as_str().unwrap().starts_with("[sound:"));
    }

    async fn spawn_mock_anki(
        model_fields: Vec<&'static str>,
        note_id: u64,
    ) -> (
        std::net::SocketAddr,
        Arc<parking_lot::Mutex<Vec<serde_json::Value>>>,
    ) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured_actions = Arc::new(parking_lot::Mutex::new(Vec::<serde_json::Value>::new()));
        let actions_srv = captured_actions.clone();
        let model_fields_owned: Vec<String> =
            model_fields.into_iter().map(ToString::to_string).collect();

        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let actions_ref = actions_srv.clone();
                let fields_ref = model_fields_owned.clone();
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
                                    "modelFieldNames" => json!(fields_ref),
                                    "findNotes" => json!([]),
                                    "storeMediaFile" => json!(req["params"]["filename"]),
                                    "addNote" => json!(note_id),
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

        (addr, captured_actions)
    }

    #[test]
    fn extract_word_audio_handles_normalized_fuzzy_fallback_html_and_excludes_sentence_audio() {
        let field = |val: &str| anki::Field {
            value: val.to_string(),
        };

        // 1. Spaced/hyphenated field names + HTML-wrapped & case-insensitive sound tags + multiple clips
        let mut fields = BTreeMap::new();
        fields.insert("Sentence Audio".into(), field("[sound:miiru-123.mp3]"));
        fields.insert("IsAudioCard".into(), field("[sound:should-ignore.mp3]"));
        fields.insert(
            "Word Audio".into(),
            field("<div>[SOUND:Upper.OGG]</div> [sound:a&amp;b.mp3] [sound:Upper.OGG]"),
        );
        assert_eq!(
            extract_word_audio_from_note(&fields, Some("Sentence Audio"), None),
            Some((
                "Word Audio".into(),
                vec!["Upper.OGG".into(), "a&b.mp3".into()]
            ))
        );

        // 2. Hyphenated / camelCase normalized candidates and Pronunciation
        for name in ["Vocabulary-Audio", "VocabAudio", "Pronunciation"] {
            let mut f = BTreeMap::new();
            f.insert("SentenceAudio".into(), field("[sound:miiru-sent.mp3]"));
            f.insert(name.into(), field("[sound:yomitan.mp3]"));
            assert_eq!(
                extract_word_audio_from_note(&f, Some("SentenceAudio"), None),
                Some((name.into(), vec!["yomitan.mp3".into()]))
            );
        }

        // 3. Fuzzy audio/sound/voice matching while still excluding SentenceAudio & IsAudioCard
        let mut fuzzy_fields = BTreeMap::new();
        fuzzy_fields.insert("SentenceAudio".into(), field("[sound:miiru-sent.mp3]"));
        fuzzy_fields.insert("IsAudioCard".into(), field("[sound:bool-field.mp3]"));
        fuzzy_fields.insert("YomitanVoice".into(), field("[sound:voice.mp3]"));
        assert_eq!(
            extract_word_audio_from_note(&fuzzy_fields, Some("SentenceAudio"), None),
            Some(("YomitanVoice".into(), vec!["voice.mp3".into()]))
        );

        // 4. Generic non-miiru `[sound:...]` fallback on an unrecognized custom slot name
        let mut custom_fields = BTreeMap::new();
        custom_fields.insert("AudioSlot".into(), field("[sound:miiru-sentence.mp3]"));
        custom_fields.insert("Slot4".into(), field("[sound:forvo_word.mp3][sound:miiru-extra.mp3]"));
        assert_eq!(
            extract_word_audio_from_note(&custom_fields, None, None),
            Some(("Slot4".into(), vec!["forvo_word.mp3".into()]))
        );

        // 5. Never misidentify Miiru's own sentence audio as word audio
        let mut only_sentence = BTreeMap::new();
        only_sentence.insert("Sentence Audio".into(), field("[sound:yomitan-other.mp3]"));
        only_sentence.insert("CustomSlot".into(), field("[sound:miiru-only.mp3]"));
        assert_eq!(
            extract_word_audio_from_note(&only_sentence, Some("Sentence Audio"), None),
            None
        );
    }

    #[tokio::test]
    async fn steal_card_copies_yomitan_word_audio_across_note_types_and_overwrites_stale_sound() {
        let (addr, captured_actions) = spawn_mock_anki(
            vec![
                "Word",
                "Word Audio",
                "Sentence",
                "Sentence Audio",
                "IsAudioCard",
                "Glossary",
            ],
            888,
        )
        .await;

        let db = Database::open_in_memory().unwrap();
        let mut settings = AppSettings::default();
        settings.general.ankiconnect_url = format!("http://{addr}");
        settings.mining.deck = "Japanese::Mining".into();
        settings.mining.model = "CustomNote".into();
        settings.mining.fields.insert(
            MiningField::Word,
            FieldMapping { field: "Word".into(), overwrite: true },
        );
        settings.mining.fields.insert(
            MiningField::Sentence,
            FieldMapping { field: "Sentence".into(), overwrite: true },
        );
        settings.mining.fields.insert(
            MiningField::Audio,
            FieldMapping { field: "Sentence Audio".into(), overwrite: true },
        );

        let b64_with_ws = format!("  {}\n  ", STANDARD.encode(b"clip1-bytes"));
        let extra_clips = vec![("alt_word.ogg".to_string(), STANDARD.encode(b"clip2-bytes"))];

        let mut extra = BTreeMap::new();
        extra.insert("Word Audio".into(), "<div>[sound:dead.mp3]</div>".into());
        extra.insert("__miiru_word_audio_filename".into(), "forvo_term.mp3".into());
        extra.insert("__miiru_word_audio_base64".into(), b64_with_ws);
        extra.insert(
            "__miiru_word_audio_extra".into(),
            serde_json::to_string(&extra_clips).unwrap(),
        );
        extra.insert("Glossary".into(), "<p>meaning</p>".into());

        let card = SharedMinedCard {
            word: "約束".into(),
            reading: None,
            definition: Some("<p>meaning</p>".into()),
            sentence: "約束だよ".into(),
            sentence_translation: None,
            word_audio_filename: None,
            word_audio_base64: None,
            audio_filename: Some("clip.mp3".into()),
            audio_base64: Some(STANDARD.encode(b"sent-audio")),
            screenshot_filename: None,
            screenshot_base64: None,
            screenshot_format: None,
            source: None,
            speaker: None,
            anime_title: "Sample Series".into(),
            torrent_title: "[Sample] Sample Series - 01".into(),
            info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            file_id: 0,
            file_name: "Episode 01.mkv".into(),
            episode_number: Some(1),
            timestamp_ms: 9000,
            tags: Vec::new(),
            extra_fields: extra,
        };

        let http = reqwest::Client::new();
        let res = steal_card(&db, &http, &settings, card).await.unwrap();
        assert_eq!(res.note_id, 888);

        let actions = captured_actions.lock().clone();
        let stored_files: Vec<String> = actions
            .iter()
            .filter(|a| a["action"] == "storeMediaFile")
            .filter_map(|a| a["params"]["filename"].as_str().map(ToString::to_string))
            .collect();
        assert!(stored_files.iter().any(|f| f.ends_with("-word.mp3")));
        assert!(stored_files.iter().any(|f| f.ends_with("-word-1.ogg")));
        assert!(stored_files.iter().any(|f| f.ends_with("-audio.mp3")));

        let add_note = actions
            .iter()
            .find(|a| a["action"] == "addNote")
            .expect("addNote called");
        let fields = &add_note["params"]["note"]["fields"];
        let word_audio_val = fields["Word Audio"].as_str().unwrap();
        assert!(!word_audio_val.contains("dead.mp3"));
        assert!(word_audio_val.contains("-word.mp3]"));
        assert!(word_audio_val.contains("-word-1.ogg]"));
        assert_eq!(fields["IsAudioCard"], "");
        assert!(fields["Sentence Audio"].as_str().unwrap().contains("-audio.mp3]"));
    }

    #[tokio::test]
    async fn steal_card_copies_word_audio_into_custom_source_field_name_fallback() {
        let (addr, captured_actions) = spawn_mock_anki(
            vec!["Target", "Slot4", "Context", "ContextClip"],
            999,
        )
        .await;

        let db = Database::open_in_memory().unwrap();
        let mut settings = AppSettings::default();
        settings.general.ankiconnect_url = format!("http://{addr}");
        settings.mining.deck = "Japanese::Mining".into();
        settings.mining.model = "CustomSlotModel".into();
        settings.mining.fields.insert(
            MiningField::Word,
            FieldMapping { field: "Target".into(), overwrite: true },
        );
        settings.mining.fields.insert(
            MiningField::Sentence,
            FieldMapping { field: "Context".into(), overwrite: true },
        );
        settings.mining.fields.insert(
            MiningField::Audio,
            FieldMapping { field: "ContextClip".into(), overwrite: true },
        );

        let mut extra = BTreeMap::new();
        extra.insert("__miiru_word_audio_field".into(), "Slot4".into());

        let card = SharedMinedCard {
            word: "合図".into(),
            reading: None,
            definition: None,
            sentence: "合図を待つ".into(),
            sentence_translation: None,
            word_audio_filename: Some("aizu.mp3".into()),
            word_audio_base64: Some(STANDARD.encode(b"custom-slot-audio")),
            audio_filename: None,
            audio_base64: None,
            screenshot_filename: None,
            screenshot_base64: None,
            screenshot_format: None,
            source: None,
            speaker: None,
            anime_title: "Sample Series".into(),
            torrent_title: "[Sample] Sample Series - 01".into(),
            info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            file_id: 0,
            file_name: "Episode 01.mkv".into(),
            episode_number: Some(1),
            timestamp_ms: 12000,
            tags: Vec::new(),
            extra_fields: extra,
        };

        let http = reqwest::Client::new();
        let res = steal_card(&db, &http, &settings, card).await.unwrap();
        assert_eq!(res.note_id, 999);

        let actions = captured_actions.lock().clone();
        let add_note = actions
            .iter()
            .find(|a| a["action"] == "addNote")
            .expect("addNote called");
        let fields = &add_note["params"]["note"]["fields"];
        assert!(fields["Slot4"].as_str().unwrap().contains("-word.mp3]"));
    }

    #[test]
    fn can_write_field_never_overwrites_existing_word_even_when_overwrite_enabled() {
        let mut note = Note {
            id: 202,
            model: "Lapis".into(),
            ..Default::default()
        };
        note.fields.insert("Word".into(), Field { value: "魔法".into() });
        note.fields.insert("Sentence".into(), Field { value: "古い文".into() });
        note.fields.insert("EmptyWord".into(), Field { value: "   ".into() });

        let overwrite_word = FieldMapping { field: "Word".into(), overwrite: true };
        let empty_word = FieldMapping { field: "EmptyWord".into(), overwrite: false };
        let overwrite_sentence = FieldMapping { field: "Sentence".into(), overwrite: true };

        assert!(!can_write_field(MiningField::Word, &note, &overwrite_word));
        assert!(can_write_field(MiningField::Word, &note, &empty_word));
        assert!(can_write_field(MiningField::Sentence, &note, &overwrite_sentence));
    }

    #[test]
    fn extract_word_prefers_note_field_over_stale_request_word() {
        let mut settings = MiningSettings::default();
        settings.fields.insert(
            MiningField::Word,
            FieldMapping { field: "Expression".into(), overwrite: true },
        );

        let mut fields = BTreeMap::new();
        fields.insert("Expression".into(), Field { value: "魔法[まほう]".into() });

        let (word, reading, identified) = extract_word_and_reading_from_note(
            Some("剣"),
            &fields,
            &settings,
            "魔法を使う。",
            202,
        );
        assert!(identified);
        assert_eq!(word, "魔法[まほう]");
        assert_eq!(reading, None);

        // Falls back to request word when the note's own word field is empty.
        let mut empty_fields = BTreeMap::new();
        empty_fields.insert("Expression".into(), Field { value: " ".into() });
        let (fallback_word, _, fallback_id) = extract_word_and_reading_from_note(
            Some("剣"),
            &empty_fields,
            &settings,
            "剣を抜く。",
            203,
        );
        assert!(fallback_id);
        assert_eq!(fallback_word, "剣");
    }

    #[tokio::test]
    async fn latest_note_with_after_returns_all_new_notes_in_ascending_order() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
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
                                let req: serde_json::Value =
                                    serde_json::from_slice(&buf[hdr_end + 4..hdr_end + 4 + content_len])
                                        .unwrap();
                                let result = match req["action"].as_str().unwrap_or("") {
                                    "findNotes" => json!([103u64, 101u64, 102u64]),
                                    "notesInfo" => json!([
                                        {
                                            "noteId": 103u64,
                                            "modelName": "Lapis",
                                            "cards": [3u64],
                                            "tags": [],
                                            "fields": { "Expression": { "value": "三番目" } }
                                        },
                                        {
                                            "noteId": 102u64,
                                            "modelName": "Lapis",
                                            "cards": [2u64],
                                            "tags": [],
                                            "fields": { "Expression": { "value": "二番目" } }
                                        }
                                    ]),
                                    _ => json!(null),
                                };
                                let body = serde_json::to_vec(&json!({ "result": result, "error": null })).unwrap();
                                let resp = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                                    body.len()
                                );
                                let _ = stream.write_all(resp.as_bytes()).await;
                                let _ = stream.write_all(&body).await;
                                break;
                            }
                        }
                    }
                });
            }
        });

        let mut settings = AppSettings::default();
        settings.general.ankiconnect_url = format!("http://{addr}");
        settings.mining.deck = "Japanese".into();
        settings.mining.model = "Lapis".into();

        let http = reqwest::Client::new();
        let res = latest_note(&http, &settings, Some(101)).await.unwrap();
        assert_eq!(res.note_id, Some(103));
        let ids: Vec<u64> = res.new_notes.iter().map(|n| n.note_id).collect();
        assert_eq!(ids, vec![102, 103]);
        assert_eq!(res.new_notes[0].field_texts, vec!["二番目".to_string()]);
        assert_eq!(res.new_notes[1].field_texts, vec!["三番目".to_string()]);

        let no_new = latest_note(&http, &settings, Some(103)).await.unwrap();
        assert_eq!(no_new.note_id, Some(103));
        assert!(no_new.new_notes.is_empty());
    }
}

#[derive(serde::Deserialize)]
struct Review {
    id: i64,
    ease: u8,
    #[serde(rename = "type")]
    kind: u8,
}

pub async fn retention(
    http: &reqwest::Client,
    settings: &AppSettings,
    records: &[miiru_shared::MinedWordRecord],
) -> Result<BTreeMap<String, (usize, u64, u64)>> {
    let anki = AnkiConnect::new(http, &settings.general.ankiconnect_url)?;
    let mut groups = BTreeMap::<String, (usize, u64, u64)>::new();
    for (batch, records) in records.chunks(100).enumerate() {
        let ids: Vec<_> = records.iter().map(|record| record.note_id).collect();
        let notes = anki.notes_batch(&ids).await?;
        let cards: Vec<_> = notes
            .iter()
            .flat_map(|note| note.cards.iter().copied())
            .collect();
        let mut reviewed = BTreeMap::new();
        for cards in cards.chunks(100) {
            let rows: BTreeMap<u64, Vec<Review>> = anki
                .call("getReviewsOfCards", json!({ "cards": cards }))
                .await?;
            reviewed.extend(rows);
        }
        let notes: BTreeMap<_, _> = notes.into_iter().map(|note| (note.id, note)).collect();
        for (index, record) in records.iter().enumerate() {
            let Some(captured) = chrono::DateTime::parse_from_rfc3339(&record.created_at).ok()
            else {
                continue;
            };
            let key = crate::shinchoku_episode::episode_key(
                &record.anime_key,
                miiru_shared::parse_season_number(&record.file_name),
                record.episode_number,
                &format!("{}:{}", record.info_hash, record.file_id),
            );
            let rec = groups.entry(key).or_insert((batch * 100 + index, 0, 0));
            if let Some(note) = notes.get(&record.note_id) {
                for review in note
                    .cards
                    .iter()
                    .filter_map(|id| reviewed.get(id))
                    .flatten()
                {
                    if review.kind == 1
                        && (1..=4).contains(&review.ease)
                        && review.id >= captured.timestamp_millis()
                    {
                        rec.1 += u64::from(review.ease > 1);
                        rec.2 += 1;
                    }
                }
            }
        }
    }
    Ok(groups)
}
