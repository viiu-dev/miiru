mod anki;
mod media;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use miiru_shared::{
    AppSettings,
    mining::{
        FieldMapping, MiningCaptureRequest, MiningCaptureResponse, MiningCatalog,
        MiningCatalogRequest, MiningField,
    },
};
use serde_json::json;

use crate::stream::StreamManager;
use anki::{AnkiConnect, Note};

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

pub async fn update_latest(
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
        .filter(|(_, m)| !m.field.is_empty())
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
    let note_id = anki.latest_note_id(&config.deck).await?;
    let note = anki.note(note_id).await?;
    validate_note(&note, &config.model, &mappings)?;

    let mut values = Vec::new();
    for &(&kind, mapping) in &mappings {
        if !can_write(&note, mapping) {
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
                let seconds = req.screenshot_ms / 1000;
                let timestamp = format!(
                    "{:02}:{:02}:{:02}",
                    seconds / 3600,
                    seconds / 60 % 60,
                    seconds % 60
                );
                FieldValue::Text(format!("{} ({timestamp})", escape_html(&file.name)))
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
        let prefix = format!("miiru-{note_id}-{}-{}", stream.info_hash, req.file_id);
        for (mapping, value) in values {
            if !can_write(&note, mapping) {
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
    Ok(MiningCaptureResponse {
        note_id,
        updated_fields,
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
