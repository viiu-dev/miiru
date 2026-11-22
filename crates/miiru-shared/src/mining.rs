use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MiningSettings {
    pub deck: String,
    pub reference_decks: BTreeMap<String, String>,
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
            reference_decks: BTreeMap::new(),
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
    SentenceTranslation,
    Word,
    Source,
}

impl MiningField {
    pub const ALL: [Self; 6] = [
        Self::Screenshot,
        Self::Audio,
        Self::Sentence,
        Self::SentenceTranslation,
        Self::Word,
        Self::Source,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Screenshot => "Screenshot",
            Self::Audio => "Sentence audio",
            Self::Sentence => "Sentence",
            Self::SentenceTranslation => "Sentence translation",
            Self::Word => "Word",
            Self::Source => "Source",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Screenshot => "Frame captured from the video.",
            Self::Audio => "Audio clip covering the active subtitle cue.",
            Self::Sentence => "Primary subtitle line.",
            Self::SentenceTranslation => "Translated sentence text (placeholder, left blank).",
            Self::Word => "Target vocabulary headword.",
            Self::Source => "Timestamped Miiru link.",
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
    #[serde(default)]
    pub local_hour: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiningCaptureResponse {
    pub note_id: u64,
    pub updated_fields: usize,
    #[serde(default)]
    pub mined_word: Option<crate::MinedWordRecord>,
    #[serde(default)]
    pub shared_card: Option<SharedMinedCard>,
}

/// Portable representation of a mined Anki card shared across Atsumaru Watch Together peers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedMinedCard {
    pub word: String,
    #[serde(default)]
    pub reading: Option<String>,
    #[serde(default)]
    pub definition: Option<String>,
    pub sentence: String,
    #[serde(default)]
    pub sentence_translation: Option<String>,
    #[serde(default)]
    pub word_audio_filename: Option<String>,
    #[serde(default)]
    pub word_audio_base64: Option<String>,
    #[serde(default)]
    pub audio_filename: Option<String>,
    #[serde(default)]
    pub audio_base64: Option<String>,
    #[serde(default)]
    pub screenshot_filename: Option<String>,
    #[serde(default)]
    pub screenshot_base64: Option<String>,
    #[serde(default)]
    pub screenshot_format: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub speaker: Option<String>,
    #[serde(default)]
    pub anime_title: String,
    #[serde(default)]
    pub torrent_title: String,
    #[serde(default)]
    pub info_hash: String,
    #[serde(default)]
    pub file_id: usize,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub episode_number: Option<u32>,
    #[serde(default)]
    pub timestamp_ms: u64,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub extra_fields: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiningStealRequest {
    pub card: SharedMinedCard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiningStealResponse {
    pub note_id: u64,
    pub word: String,
    pub deck: String,
    pub already_in_deck: bool,
    #[serde(default)]
    pub mined_word: Option<crate::MinedWordRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingAnkiNote {
    pub note_id: u64,
    pub model_name: String,
    pub already_enriched: bool,
    pub field_texts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestAnkiNoteResponse {
    pub note_id: Option<u64>,
    pub model_name: Option<String>,
    pub already_enriched: bool,
    pub field_texts: Vec<String>,
    #[serde(default)]
    pub new_notes: Vec<PendingAnkiNote>,
    #[serde(default = "default_true")]
    pub anki_reachable: bool,
}

impl Default for LatestAnkiNoteResponse {
    fn default() -> Self {
        Self {
            note_id: None,
            model_name: None,
            already_enriched: false,
            field_texts: Vec::new(),
            new_notes: Vec::new(),
            anki_reachable: true,
        }
    }
}

fn default_young_color() -> String {
    "#89b4fa".to_string()
}

fn default_mature_color() -> String {
    "#74c7ec".to_string()
}

fn default_leech_color() -> String {
    "#f38ba8".to_string()
}

fn default_other_color() -> String {
    "#f9e2af".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnkiHighlights {
    pub enabled: bool,
    pub young: bool,
    pub mature: bool,
    pub leech: bool,
    pub other: bool,
    #[serde(default = "default_young_color")]
    pub young_color: String,
    #[serde(default = "default_mature_color")]
    pub mature_color: String,
    #[serde(default = "default_leech_color")]
    pub leech_color: String,
    #[serde(default = "default_other_color")]
    pub other_color: String,
}

impl Default for AnkiHighlights {
    fn default() -> Self {
        Self {
            enabled: false,
            young: true,
            mature: true,
            leech: true,
            other: true,
            young_color: default_young_color(),
            mature_color: default_mature_color(),
            leech_color: default_leech_color(),
            other_color: default_other_color(),
        }
    }
}

impl AnkiHighlights {
    pub fn color_for(&self, kind: CardKind) -> &str {
        match kind {
            CardKind::Young => &self.young_color,
            CardKind::Mature => &self.mature_color,
            CardKind::Leech => &self.leech_color,
            CardKind::Other => &self.other_color,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentence_translation_field_serializes_and_is_listed() {
        assert!(MiningField::ALL.contains(&MiningField::SentenceTranslation));
        assert_eq!(MiningField::SentenceTranslation.label(), "Sentence translation");
        let serialized = serde_json::to_string(&MiningField::SentenceTranslation).unwrap();
        assert_eq!(serialized, "\"sentence_translation\"");
    }
}
