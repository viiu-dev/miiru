use std::{collections::BTreeMap, time::Duration};

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub(super) struct AnkiConnect<'a> {
    http: &'a reqwest::Client,
    url: reqwest::Url,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Note {
    #[serde(rename = "modelName")]
    pub model: String,
    pub fields: BTreeMap<String, Field>,
    #[serde(rename = "noteId")]
    pub id: u64,
    pub cards: Vec<u64>,
    pub tags: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Card {
    pub note: u64,
    pub deck_name: String,
    #[serde(rename = "type")]
    pub card_type: u8,
    pub interval: u32,
    pub lapses: u32,
}

impl Note {
    pub fn is_leech(&self) -> bool {
        self.tags
            .iter()
            .any(|tag| tag.eq_ignore_ascii_case("leech"))
    }
}

#[derive(Deserialize)]
pub(super) struct Field {
    pub value: String,
}

impl<'a> AnkiConnect<'a> {
    pub fn new(http: &'a reqwest::Client, url: &str) -> Result<Self> {
        let url = reqwest::Url::parse(url.trim()).context("Enter a valid AnkiConnect URL.")?;
        ensure!(
            matches!(url.scheme(), "http" | "https") && url.host().is_some(),
            "The AnkiConnect URL must use HTTP or HTTPS."
        );
        Ok(Self { http, url })
    }

    pub async fn call<T: DeserializeOwned>(&self, action: &str, params: Value) -> Result<T> {
        #[derive(Deserialize)]
        struct Reply {
            result: Value,
            error: Option<String>,
        }

        let reply: Reply = self
            .http
            .post(self.url.clone())
            .timeout(Duration::from_secs(10))
            .json(&json!({ "action": action, "version": 6, "params": params }))
            .send()
            .await
            .with_context(|| format!("Could not reach AnkiConnect for {action}. Keep Anki Desktop open and check the URL."))?
            .error_for_status()
            .with_context(|| format!("AnkiConnect HTTP error for {action}"))?
            .json()
            .await
            .with_context(|| format!("AnkiConnect returned an invalid response for {action}"))?;
        ensure!(
            reply.error.is_none(),
            "AnkiConnect {action}: {}",
            reply.error.unwrap_or_default()
        );
        serde_json::from_value(reply.result)
            .with_context(|| format!("AnkiConnect returned an unexpected result for {action}"))
    }

    pub async fn deck_note_ids(&self, deck: &str) -> Result<Vec<u64>> {
        let deck = deck
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('*', "\\*")
            .replace('_', "\\_");
        let query = format!("\"deck:{deck}\" -\"deck:{deck}::*\"");
        self.call("findNotes", json!({ "query": query })).await
    }

    pub async fn latest_note_id_opt(&self, deck: &str) -> Result<Option<u64>> {
        let ids = self.deck_note_ids(deck).await?;
        Ok(ids.into_iter().max())
    }

    pub async fn latest_note_id(&self, deck: &str) -> Result<u64> {
        self.latest_note_id_opt(deck)
            .await?
            .context("No notes in the configured deck. Add a card with Yomitan first.")
    }

    pub async fn note(&self, id: u64) -> Result<Note> {
        let notes: Vec<Note> = self.call("notesInfo", json!({ "notes": [id] })).await?;
        notes
            .into_iter()
            .find(|note| note.id == id)
            .context("The Anki note no longer exists.")
    }

    pub async fn notes_batch(&self, ids: &[u64]) -> Result<Vec<Note>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        self.call("notesInfo", json!({ "notes": ids })).await
    }

    pub async fn store_media(&self, filename: String, bytes: &[u8]) -> Result<String> {
        self.call(
            "storeMediaFile",
            json!({
                "filename": filename,
                "data": STANDARD.encode(bytes),
                "deleteExisting": false,
            }),
        )
        .await
    }

    pub async fn retrieve_media(&self, filename: &str) -> Result<Option<String>> {
        let val: serde_json::Value = self
            .call("retrieveMediaFile", json!({ "filename": filename }))
            .await?;
        Ok(val
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string))
    }

    pub async fn update_fields(&self, id: u64, fields: BTreeMap<String, String>) -> Result<()> {
        self.call(
            "updateNoteFields",
            json!({ "note": { "id": id, "fields": fields } }),
        )
        .await
    }

    pub async fn model_field_names(&self, model: &str) -> Result<Vec<String>> {
        self.call("modelFieldNames", json!({ "modelName": model }))
            .await
    }

    pub async fn add_note(
        &self,
        deck: &str,
        model: &str,
        fields: BTreeMap<String, String>,
        tags: Vec<String>,
    ) -> Result<u64> {
        self.call(
            "addNote",
            json!({
                "note": {
                    "deckName": deck,
                    "modelName": model,
                    "fields": fields,
                    "options": {
                        "allowDuplicate": true
                    },
                    "tags": tags,
                }
            }),
        )
        .await
    }
}
