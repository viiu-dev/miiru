use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MiningSettings {
    pub deck: String,
    pub model: String,
    pub fields: BTreeMap<MiningField, FieldMapping>,
    #[serde(default = "default_true")]
    pub auto_update_new_notes: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub highlight_mined_words: bool,
}

impl Default for MiningSettings {
    fn default() -> Self {
        Self {
            deck: String::new(),
            model: String::new(),
            fields: BTreeMap::new(),
            auto_update_new_notes: true,
            highlight_mined_words: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MiningField {
    Screenshot,
    Audio,
    Sentence,
    Word,
    Source,
}

impl MiningField {
    pub const ALL: [Self; 5] = [
        Self::Screenshot,
        Self::Audio,
        Self::Sentence,
        Self::Word,
        Self::Source,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Screenshot => "Screenshot",
            Self::Audio => "Sentence audio",
            Self::Sentence => "Sentence",
            Self::Word => "Word",
            Self::Source => "Source",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldMapping {
    pub field: String,
    pub overwrite: bool,
}

impl Default for FieldMapping {
    fn default() -> Self {
        Self {
            field: String::new(),
            overwrite: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiningCatalogRequest {
    pub url: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiningCatalog {
    pub decks: Vec<String>,
    pub models: Vec<String>,
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiningCaptureRequest {
    pub torrent_id: usize,
    pub file_id: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub screenshot_ms: u64,
    pub sentence: String,
    pub word: Option<String>,
    #[serde(default)]
    pub note_id: Option<u64>,
    #[serde(default)]
    pub speaker: Option<String>,
    #[serde(default)]
    pub refresh_leech_media: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiningCaptureResponse {
    pub note_id: u64,
    pub updated_fields: usize,
    #[serde(default)]
    pub mined_word: Option<crate::MinedWordRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestAnkiNoteResponse {
    pub note_id: Option<u64>,
    pub model_name: Option<String>,
    pub already_enriched: bool,
    pub field_texts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnkiHighlights {
    pub enabled: bool,
    pub young: bool,
    pub mature: bool,
    pub leech: bool,
    pub other: bool,
}

impl Default for AnkiHighlights {
    fn default() -> Self {
        Self {
            enabled: false,
            young: true,
            mature: true,
            leech: true,
            other: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    Young,
    Mature,
    Leech,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnkiWord {
    pub word: String,
    pub note_id: u64,
    pub kind: CardKind,
    pub lapses: u32,
    pub can_refresh: bool,
}
