use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::{grammar::romaji_to_hiragana, kana::Performance};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WordClass {
    Godan,
    Ichidan,
    Suru,
    Kuru,
    IAdjective,
    NaAdjective,
}

impl WordClass {
    pub const ALL: [Self; 6] = [
        Self::Godan,
        Self::Ichidan,
        Self::Suru,
        Self::Kuru,
        Self::IAdjective,
        Self::NaAdjective,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Godan => "Godan",
            Self::Ichidan => "Ichidan",
            Self::Suru => "Suru",
            Self::Kuru => "Kuru",
            Self::IAdjective => "い-adj",
            Self::NaAdjective => "な-adj",
        }
    }

    pub fn is_verb(self) -> bool {
        matches!(self, Self::Godan | Self::Ichidan | Self::Suru | Self::Kuru)
    }

    pub fn is_adjective(self) -> bool {
        matches!(self, Self::IAdjective | Self::NaAdjective)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConjugationForm {
    Polite,
    PoliteNegative,
    PolitePast,
    PolitePastNegative,
    Negative,
    Past,
    PastNegative,
    Te,
    Potential,
    Volitional,
    ConditionalBa,
    ConditionalTara,
    Passive,
    Causative,
    CausativePassive,
    Imperative,
    Adverbial,
}

impl ConjugationForm {
    pub const ALL: [Self; 17] = [
        Self::Polite,
        Self::PoliteNegative,
        Self::PolitePast,
        Self::PolitePastNegative,
        Self::Negative,
        Self::Past,
        Self::PastNegative,
        Self::Te,
        Self::Potential,
        Self::Volitional,
        Self::ConditionalBa,
        Self::ConditionalTara,
        Self::Passive,
        Self::Causative,
        Self::CausativePassive,
        Self::Imperative,
        Self::Adverbial,
    ];

    pub const DEFAULT_FORMS: [Self; 8] = [
        Self::Polite,
        Self::PoliteNegative,
        Self::PolitePast,
        Self::Negative,
        Self::Past,
        Self::PastNegative,
        Self::Te,
        Self::Potential,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Polite => "polite",
            Self::PoliteNegative => "polite_negative",
            Self::PolitePast => "polite_past",
            Self::PolitePastNegative => "polite_past_negative",
            Self::Negative => "negative",
            Self::Past => "past",
            Self::PastNegative => "past_negative",
            Self::Te => "te",
            Self::Potential => "potential",
            Self::Volitional => "volitional",
            Self::ConditionalBa => "conditional_ba",
            Self::ConditionalTara => "conditional_tara",
            Self::Passive => "passive",
            Self::Causative => "causative",
            Self::CausativePassive => "causative_passive",
            Self::Imperative => "imperative",
            Self::Adverbial => "adverbial",
        }
    }

    pub fn prompt_label(self) -> &'static str {
        match self {
            Self::Polite => "Polite",
            Self::PoliteNegative => "Polite negative",
            Self::PolitePast => "Polite past",
            Self::PolitePastNegative => "Polite past negative",
            Self::Negative => "Plain negative",
            Self::Past => "Past",
            Self::PastNegative => "Past negative",
            Self::Te => "Te-form",
            Self::Potential => "Potential",
            Self::Volitional => "Volitional",
            Self::ConditionalBa => "Conditional (ba)",
            Self::ConditionalTara => "Conditional (tara)",
            Self::Passive => "Passive",
            Self::Causative => "Causative",
            Self::CausativePassive => "Causative-passive",
            Self::Imperative => "Imperative",
            Self::Adverbial => "Adverbial",
        }
    }

    pub fn label_with_ending(self) -> &'static str {
        match self {
            Self::Polite => "Polite (ます)",
            Self::PoliteNegative => "Polite negative (ません)",
            Self::PolitePast => "Polite past (ました)",
            Self::PolitePastNegative => "Polite past negative (ませんでした)",
            Self::Negative => "Plain negative (ない)",
            Self::Past => "Past (た)",
            Self::PastNegative => "Past negative (なかった)",
            Self::Te => "Te-form (て)",
            Self::Potential => "Potential",
            Self::Volitional => "Volitional",
            Self::ConditionalBa => "Conditional (ば)",
            Self::ConditionalTara => "Conditional (たら)",
            Self::Passive => "Passive",
            Self::Causative => "Causative",
            Self::CausativePassive => "Causative-passive",
            Self::Imperative => "Imperative",
            Self::Adverbial => "Adverbial (く/に)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Polite => "Polite",
            Self::PoliteNegative => "Polite neg",
            Self::PolitePast => "Polite past",
            Self::PolitePastNegative => "Polite past neg",
            Self::Negative => "Plain neg",
            Self::Past => "Past",
            Self::PastNegative => "Past neg",
            Self::Te => "Te-form",
            Self::Potential => "Potential",
            Self::Volitional => "Volitional",
            Self::ConditionalBa => "Cond. (ba)",
            Self::ConditionalTara => "Cond. (tara)",
            Self::Passive => "Passive",
            Self::Causative => "Causative",
            Self::CausativePassive => "Caus.-passive",
            Self::Imperative => "Imperative",
            Self::Adverbial => "Adverbial",
        }
    }

    pub fn applies_to(self, class: WordClass) -> bool {
        match self {
            Self::Adverbial => class.is_adjective(),
            Self::Potential
            | Self::Volitional
            | Self::Passive
            | Self::Causative
            | Self::CausativePassive
            | Self::Imperative => class.is_verb(),
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrammarRef {
    Chapter(&'static str),
    Point(&'static str),
}

pub fn reference_for(class: WordClass, form: ConjugationForm) -> Option<GrammarRef> {
    if !form.applies_to(class) {
        return None;
    }
    Some(match class {
        WordClass::Godan | WordClass::Ichidan | WordClass::Suru | WordClass::Kuru => match form {
            ConjugationForm::Polite => GrammarRef::Point("masu"),
            ConjugationForm::PoliteNegative => GrammarRef::Point("masen"),
            ConjugationForm::PolitePast => GrammarRef::Point("mashita"),
            ConjugationForm::PolitePastNegative => GrammarRef::Point("masen-deshita"),
            ConjugationForm::Negative => GrammarRef::Point("nai"),
            ConjugationForm::Past => GrammarRef::Chapter("sakubi-theverbstrikesback"),
            ConjugationForm::PastNegative => GrammarRef::Chapter("sakubi-negation"),
            ConjugationForm::Te => GrammarRef::Chapter("sakubi-te"),
            ConjugationForm::Potential => GrammarRef::Point("eru-rareru-potential"),
            ConjugationForm::Volitional => GrammarRef::Point("ou-you"),
            ConjugationForm::ConditionalBa => GrammarRef::Chapter("sakubi-if"),
            ConjugationForm::ConditionalTara => GrammarRef::Point("tara"),
            ConjugationForm::Passive => GrammarRef::Point("reru-rareru-passive"),
            ConjugationForm::Causative => GrammarRef::Point("seru-saseru"),
            ConjugationForm::CausativePassive => GrammarRef::Point("serareru-saserareru"),
            ConjugationForm::Imperative => GrammarRef::Point("e-ro"),
            ConjugationForm::Adverbial => return None,
        },
        WordClass::IAdjective => match form {
            ConjugationForm::Polite => GrammarRef::Point("desu"),
            ConjugationForm::PoliteNegative
            | ConjugationForm::PolitePast
            | ConjugationForm::PolitePastNegative
            | ConjugationForm::Negative
            | ConjugationForm::Past
            | ConjugationForm::PastNegative => GrammarRef::Point("ku-nai-katta-ku-nakatta"),
            ConjugationForm::Te => GrammarRef::Chapter("sakubi-te"),
            ConjugationForm::ConditionalBa => GrammarRef::Chapter("sakubi-if"),
            ConjugationForm::ConditionalTara => GrammarRef::Point("tara"),
            ConjugationForm::Adverbial => GrammarRef::Chapter("sakubi-adverbs"),
            _ => return None,
        },
        WordClass::NaAdjective => match form {
            ConjugationForm::Polite => GrammarRef::Point("desu"),
            ConjugationForm::PoliteNegative
            | ConjugationForm::Negative
            | ConjugationForm::PastNegative
            | ConjugationForm::PolitePastNegative => GrammarRef::Point("de-wa-arimasen-ja-nai"),
            ConjugationForm::PolitePast => GrammarRef::Point("deshita"),
            ConjugationForm::Past => GrammarRef::Chapter("sakubi-being"),
            ConjugationForm::Te => GrammarRef::Chapter("sakubi-dewa"),
            ConjugationForm::ConditionalBa => GrammarRef::Chapter("sakubi-ifandwhen"),
            ConjugationForm::ConditionalTara => GrammarRef::Point("tara"),
            ConjugationForm::Adverbial => GrammarRef::Chapter("sakubi-adverbs"),
            _ => return None,
        },
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConjugationWord {
    pub kanji: String,
    pub reading: String,
    #[serde(default)]
    pub meaning: String,
    pub class: WordClass,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConjugatedAnswer {
    pub primary_kanji: String,
    pub primary_kana: String,
    pub alternatives: Vec<String>,
}

impl ConjugatedAnswer {
    pub fn matches(&self, raw_input: &str) -> bool {
        let trimmed: String = raw_input.chars().filter(|c| !c.is_whitespace()).collect();
        if trimmed.is_empty() {
            return false;
        }
        let converted = if trimmed.chars().any(|c| c.is_ascii_alphabetic()) {
            romaji_to_hiragana(&trimmed)
        } else {
            trimmed.clone()
        };
        let norm = katakana_to_hiragana(&converted);
        let check = |target: &str| {
            trimmed == target || converted == target || norm == katakana_to_hiragana(target)
        };
        check(&self.primary_kanji)
            || check(&self.primary_kana)
            || self.alternatives.iter().any(|alt| check(alt))
    }
}

fn katakana_to_hiragana(s: &str) -> String {
    s.chars()
        .map(|c| {
            let code = c as u32;
            if (0x30A1..=0x30F6).contains(&code) {
                char::from_u32(code - 0x60).unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

fn split_last_char(s: &str) -> Option<(&str, char)> {
    let mut chars = s.chars();
    let last = chars.next_back()?;
    Some((chars.as_str(), last))
}

fn godan_rows(ending: char) -> Option<(char, char, char, char, char)> {
    // (a-row, i-row, u-row, e-row, o-row)
    match ending {
        'う' => Some(('わ', 'い', 'う', 'え', 'お')),
        'く' => Some(('か', 'き', 'く', 'け', 'こ')),
        'ぐ' => Some(('が', 'ぎ', 'ぐ', 'げ', 'ご')),
        'す' => Some(('さ', 'し', 'す', 'せ', 'そ')),
        'つ' => Some(('た', 'ち', 'つ', 'て', 'と')),
        'ぬ' => Some(('な', 'に', 'ぬ', 'ね', 'の')),
        'ぶ' => Some(('ば', 'び', 'ぶ', 'べ', 'ぼ')),
        'む' => Some(('ま', 'み', 'む', 'め', 'も')),
        'る' => Some(('ら', 'り', 'る', 'れ', 'ろ')),
        _ => None,
    }
}

fn is_iku_exception(kanji: &str, reading: &str) -> bool {
    reading == "いく"
        || reading == "ゆく"
        || kanji == "行く"
        || kanji.ends_with("行く")
        || reading.ends_with("ていく")
}

fn is_tou_kou_exception(kanji: &str, reading: &str) -> bool {
    matches!(reading, "とう" | "こう") || matches!(kanji, "問う" | "請う" | "乞う")
}

fn is_aru_exception(kanji: &str, reading: &str) -> bool {
    reading == "ある" && matches!(kanji, "ある" | "有る" | "在る")
}

fn is_ii_exception(kanji: &str, reading: &str) -> bool {
    reading == "いい"
        || reading == "よい"
        || reading.ends_with("いい") && matches!(kanji, "いい" | "良い" | "好い" | "かっこいい" | "格好いい" | "格好良い")
        || matches!(kanji, "いい" | "良い" | "好い")
}

fn godan_te_ta(stem: &str, ending: char, iku: bool, tou_kou: bool) -> (String, String) {
    if iku {
        return (format!("{stem}って"), format!("{stem}った"));
    }
    if tou_kou {
        return (format!("{stem}うて"), format!("{stem}うた"));
    }
    match ending {
        'う' | 'つ' | 'る' => (format!("{stem}って"), format!("{stem}った")),
        'む' | 'ぶ' | 'ぬ' => (format!("{stem}んで"), format!("{stem}んだ")),
        'く' => (format!("{stem}いて"), format!("{stem}いた")),
        'ぐ' => (format!("{stem}いで"), format!("{stem}いだ")),
        'す' => (format!("{stem}して"), format!("{stem}した")),
        _ => (format!("{stem}{ending}て"), format!("{stem}{ending}た")),
    }
}

pub fn conjugate(word: &ConjugationWord, form: ConjugationForm) -> Option<ConjugatedAnswer> {
    if !form.applies_to(word.class) {
        return None;
    }
    let k = word.kanji.trim();
    let r = word.reading.trim();
    if k.is_empty() || r.is_empty() {
        return None;
    }
    let mut alts = Vec::new();

    match word.class {
        WordClass::Godan => {
            let (k_stem, k_end) = split_last_char(k)?;
            let (r_stem, r_end) = split_last_char(r)?;
            let (a, i, _u, e, o) = godan_rows(r_end)?;
            if godan_rows(k_end).is_none() {
                return None;
            }
            let iku = is_iku_exception(k, r);
            let tou_kou = is_tou_kou_exception(k, r);
            let aru = is_aru_exception(k, r);

            let (pk, pr) = match form {
                ConjugationForm::Polite => (format!("{k_stem}{i}ます"), format!("{r_stem}{i}ます")),
                ConjugationForm::PoliteNegative => {
                    (format!("{k_stem}{i}ません"), format!("{r_stem}{i}ません"))
                }
                ConjugationForm::PolitePast => {
                    (format!("{k_stem}{i}ました"), format!("{r_stem}{i}ました"))
                }
                ConjugationForm::PolitePastNegative => (
                    format!("{k_stem}{i}ませんでした"),
                    format!("{r_stem}{i}ませんでした"),
                ),
                ConjugationForm::Negative => {
                    if aru {
                        ("ない".into(), "ない".into())
                    } else {
                        (format!("{k_stem}{a}ない"), format!("{r_stem}{a}ない"))
                    }
                }
                ConjugationForm::Past => {
                    let (_, kt) = godan_te_ta(k_stem, k_end, iku, tou_kou);
                    let (_, rt) = godan_te_ta(r_stem, r_end, iku, tou_kou);
                    (kt, rt)
                }
                ConjugationForm::PastNegative => {
                    if aru {
                        ("なかった".into(), "なかった".into())
                    } else {
                        (
                            format!("{k_stem}{a}なかった"),
                            format!("{r_stem}{a}なかった"),
                        )
                    }
                }
                ConjugationForm::Te => {
                    let (kt, _) = godan_te_ta(k_stem, k_end, iku, tou_kou);
                    let (rt, _) = godan_te_ta(r_stem, r_end, iku, tou_kou);
                    (kt, rt)
                }
                ConjugationForm::Potential => {
                    (format!("{k_stem}{e}る"), format!("{r_stem}{e}る"))
                }
                ConjugationForm::Volitional => {
                    (format!("{k_stem}{o}う"), format!("{r_stem}{o}う"))
                }
                ConjugationForm::ConditionalBa => {
                    (format!("{k_stem}{e}ば"), format!("{r_stem}{e}ば"))
                }
                ConjugationForm::ConditionalTara => {
                    let (_, kt) = godan_te_ta(k_stem, k_end, iku, tou_kou);
                    let (_, rt) = godan_te_ta(r_stem, r_end, iku, tou_kou);
                    (format!("{kt}ら"), format!("{rt}ら"))
                }
                ConjugationForm::Passive => {
                    (format!("{k_stem}{a}れる"), format!("{r_stem}{a}れる"))
                }
                ConjugationForm::Causative => {
                    (format!("{k_stem}{a}せる"), format!("{r_stem}{a}せる"))
                }
                ConjugationForm::CausativePassive => {
                    if r_end != 'す' {
                        alts.push(format!("{k_stem}{a}される"));
                        alts.push(format!("{r_stem}{a}される"));
                    }
                    (
                        format!("{k_stem}{a}せられる"),
                        format!("{r_stem}{a}せられる"),
                    )
                }
                ConjugationForm::Imperative => (format!("{k_stem}{e}"), format!("{r_stem}{e}")),
                ConjugationForm::Adverbial => return None,
            };
            Some(ConjugatedAnswer {
                primary_kanji: pk,
                primary_kana: pr,
                alternatives: alts,
            })
        }
        WordClass::Ichidan => {
            let k_stem = k.strip_suffix('る')?;
            let r_stem = r.strip_suffix('る')?;
            let (pk, pr) = match form {
                ConjugationForm::Polite => (format!("{k_stem}ます"), format!("{r_stem}ます")),
                ConjugationForm::PoliteNegative => {
                    (format!("{k_stem}ません"), format!("{r_stem}ません"))
                }
                ConjugationForm::PolitePast => {
                    (format!("{k_stem}ました"), format!("{r_stem}ました"))
                }
                ConjugationForm::PolitePastNegative => (
                    format!("{k_stem}ませんでした"),
                    format!("{r_stem}ませんでした"),
                ),
                ConjugationForm::Negative => (format!("{k_stem}ない"), format!("{r_stem}ない")),
                ConjugationForm::Past => (format!("{k_stem}た"), format!("{r_stem}た")),
                ConjugationForm::PastNegative => {
                    (format!("{k_stem}なかった"), format!("{r_stem}なかった"))
                }
                ConjugationForm::Te => (format!("{k_stem}て"), format!("{r_stem}て")),
                ConjugationForm::Potential => {
                    alts.push(format!("{k_stem}れる"));
                    alts.push(format!("{r_stem}れる"));
                    (format!("{k_stem}られる"), format!("{r_stem}られる"))
                }
                ConjugationForm::Volitional => {
                    (format!("{k_stem}よう"), format!("{r_stem}よう"))
                }
                ConjugationForm::ConditionalBa => {
                    (format!("{k_stem}れば"), format!("{r_stem}れば"))
                }
                ConjugationForm::ConditionalTara => {
                    (format!("{k_stem}たら"), format!("{r_stem}たら"))
                }
                ConjugationForm::Passive => {
                    (format!("{k_stem}られる"), format!("{r_stem}られる"))
                }
                ConjugationForm::Causative => {
                    (format!("{k_stem}させる"), format!("{r_stem}させる"))
                }
                ConjugationForm::CausativePassive => {
                    (format!("{k_stem}させられる"), format!("{r_stem}させられる"))
                }
                ConjugationForm::Imperative => {
                    alts.push(format!("{k_stem}よ"));
                    alts.push(format!("{r_stem}よ"));
                    (format!("{k_stem}ろ"), format!("{r_stem}ろ"))
                }
                ConjugationForm::Adverbial => return None,
            };
            Some(ConjugatedAnswer {
                primary_kanji: pk,
                primary_kana: pr,
                alternatives: alts,
            })
        }
        WordClass::Suru => {
            let k_stem = k.strip_suffix("する").unwrap_or(k);
            let r_stem = r.strip_suffix("する").unwrap_or(r);
            let (pk, pr) = match form {
                ConjugationForm::Polite => (format!("{k_stem}します"), format!("{r_stem}します")),
                ConjugationForm::PoliteNegative => {
                    (format!("{k_stem}しません"), format!("{r_stem}しません"))
                }
                ConjugationForm::PolitePast => {
                    (format!("{k_stem}しました"), format!("{r_stem}しました"))
                }
                ConjugationForm::PolitePastNegative => (
                    format!("{k_stem}しませんでした"),
                    format!("{r_stem}しませんでした"),
                ),
                ConjugationForm::Negative => (format!("{k_stem}しない"), format!("{r_stem}しない")),
                ConjugationForm::Past => (format!("{k_stem}した"), format!("{r_stem}した")),
                ConjugationForm::PastNegative => {
                    (format!("{k_stem}しなかった"), format!("{r_stem}しなかった"))
                }
                ConjugationForm::Te => (format!("{k_stem}して"), format!("{r_stem}して")),
                ConjugationForm::Potential => {
                    (format!("{k_stem}できる"), format!("{r_stem}できる"))
                }
                ConjugationForm::Volitional => {
                    (format!("{k_stem}しよう"), format!("{r_stem}しよう"))
                }
                ConjugationForm::ConditionalBa => {
                    (format!("{k_stem}すれば"), format!("{r_stem}すれば"))
                }
                ConjugationForm::ConditionalTara => {
                    (format!("{k_stem}したら"), format!("{r_stem}したら"))
                }
                ConjugationForm::Passive => {
                    (format!("{k_stem}される"), format!("{r_stem}される"))
                }
                ConjugationForm::Causative => {
                    (format!("{k_stem}させる"), format!("{r_stem}させる"))
                }
                ConjugationForm::CausativePassive => {
                    (format!("{k_stem}させられる"), format!("{r_stem}させられる"))
                }
                ConjugationForm::Imperative => {
                    alts.push(format!("{k_stem}せよ"));
                    alts.push(format!("{r_stem}せよ"));
                    (format!("{k_stem}しろ"), format!("{r_stem}しろ"))
                }
                ConjugationForm::Adverbial => return None,
            };
            Some(ConjugatedAnswer {
                primary_kanji: pk,
                primary_kana: pr,
                alternatives: alts,
            })
        }
        WordClass::Kuru => {
            let k_prefix = k.strip_suffix("来る").or_else(|| k.strip_suffix("くる"))?;
            let r_prefix = r.strip_suffix("くる")?;
            let uses_kanji = k.ends_with("来る");
            let kf = |kana_stem: &str, suffix: &str| {
                if uses_kanji {
                    format!("{k_prefix}来{suffix}")
                } else {
                    format!("{k_prefix}{kana_stem}{suffix}")
                }
            };
            let rf = |kana_stem: &str, suffix: &str| format!("{r_prefix}{kana_stem}{suffix}");

            let (pk, pr) = match form {
                ConjugationForm::Polite => (kf("き", "ます"), rf("き", "ます")),
                ConjugationForm::PoliteNegative => (kf("き", "ません"), rf("き", "ません")),
                ConjugationForm::PolitePast => (kf("き", "ました"), rf("き", "ました")),
                ConjugationForm::PolitePastNegative => {
                    (kf("き", "ませんでした"), rf("き", "ませんでした"))
                }
                ConjugationForm::Negative => (kf("こ", "ない"), rf("こ", "ない")),
                ConjugationForm::Past => (kf("き", "た"), rf("き", "た")),
                ConjugationForm::PastNegative => (kf("こ", "なかった"), rf("こ", "なかった")),
                ConjugationForm::Te => (kf("き", "て"), rf("き", "て")),
                ConjugationForm::Potential => {
                    alts.push(kf("こ", "れる"));
                    alts.push(rf("こ", "れる"));
                    (kf("こ", "られる"), rf("こ", "られる"))
                }
                ConjugationForm::Volitional => (kf("こ", "よう"), rf("こ", "よう")),
                ConjugationForm::ConditionalBa => (kf("く", "れば"), rf("く", "れば")),
                ConjugationForm::ConditionalTara => (kf("き", "たら"), rf("き", "たら")),
                ConjugationForm::Passive => (kf("こ", "られる"), rf("こ", "られる")),
                ConjugationForm::Causative => (kf("こ", "させる"), rf("こ", "させる")),
                ConjugationForm::CausativePassive => {
                    (kf("こ", "させられる"), rf("こ", "させられる"))
                }
                ConjugationForm::Imperative => (kf("こ", "い"), rf("こ", "い")),
                ConjugationForm::Adverbial => return None,
            };
            Some(ConjugatedAnswer {
                primary_kanji: pk,
                primary_kana: pr,
                alternatives: alts,
            })
        }
        WordClass::IAdjective => {
            let (k_stem, r_stem) = if is_ii_exception(k, r) {
                let ks = if let Some(prefix) = k.strip_suffix("いい") {
                    format!("{prefix}よ")
                } else if let Some(prefix) = k.strip_suffix("良い") {
                    format!("{prefix}良")
                } else if let Some(prefix) = k.strip_suffix("好い") {
                    format!("{prefix}好")
                } else {
                    "よ".to_owned()
                };
                let rs = if let Some(prefix) = r.strip_suffix("いい") {
                    format!("{prefix}よ")
                } else if let Some(prefix) = r.strip_suffix("よい") {
                    format!("{prefix}よ")
                } else {
                    "よ".to_owned()
                };
                (ks, rs)
            } else {
                (
                    k.strip_suffix('い')?.to_owned(),
                    r.strip_suffix('い')?.to_owned(),
                )
            };

            let (pk, pr) = match form {
                ConjugationForm::Polite => (format!("{k}です"), format!("{r}です")),
                ConjugationForm::PoliteNegative => {
                    alts.push(format!("{k_stem}くありません"));
                    alts.push(format!("{r_stem}くありません"));
                    (format!("{k_stem}くないです"), format!("{r_stem}くないです"))
                }
                ConjugationForm::PolitePast => {
                    (format!("{k_stem}かったです"), format!("{r_stem}かったです"))
                }
                ConjugationForm::PolitePastNegative => {
                    alts.push(format!("{k_stem}くありませんでした"));
                    alts.push(format!("{r_stem}くありませんでした"));
                    (
                        format!("{k_stem}くなかったです"),
                        format!("{r_stem}くなかったです"),
                    )
                }
                ConjugationForm::Negative => {
                    (format!("{k_stem}くない"), format!("{r_stem}くない"))
                }
                ConjugationForm::Past => (format!("{k_stem}かった"), format!("{r_stem}かった")),
                ConjugationForm::PastNegative => {
                    (format!("{k_stem}くなかった"), format!("{r_stem}くなかった"))
                }
                ConjugationForm::Te => (format!("{k_stem}くて"), format!("{r_stem}くて")),
                ConjugationForm::ConditionalBa => {
                    (format!("{k_stem}ければ"), format!("{r_stem}ければ"))
                }
                ConjugationForm::ConditionalTara => {
                    (format!("{k_stem}かったら"), format!("{r_stem}かったら"))
                }
                ConjugationForm::Adverbial => (format!("{k_stem}く"), format!("{r_stem}く")),
                _ => return None,
            };
            Some(ConjugatedAnswer {
                primary_kanji: pk,
                primary_kana: pr,
                alternatives: alts,
            })
        }
        WordClass::NaAdjective => {
            let k_stem = k.strip_suffix('な').unwrap_or(k);
            let r_stem = r.strip_suffix('な').unwrap_or(r);
            let (pk, pr) = match form {
                ConjugationForm::Polite => (format!("{k_stem}です"), format!("{r_stem}です")),
                ConjugationForm::PoliteNegative => {
                    alts.push(format!("{k_stem}ではありません"));
                    alts.push(format!("{r_stem}ではありません"));
                    alts.push(format!("{k_stem}じゃありません"));
                    alts.push(format!("{r_stem}じゃありません"));
                    (
                        format!("{k_stem}じゃないです"),
                        format!("{r_stem}じゃないです"),
                    )
                }
                ConjugationForm::PolitePast => {
                    (format!("{k_stem}でした"), format!("{r_stem}でした"))
                }
                ConjugationForm::PolitePastNegative => {
                    alts.push(format!("{k_stem}ではありませんでした"));
                    alts.push(format!("{r_stem}ではありませんでした"));
                    alts.push(format!("{k_stem}じゃありませんでした"));
                    alts.push(format!("{r_stem}じゃありませんでした"));
                    (
                        format!("{k_stem}じゃなかったです"),
                        format!("{r_stem}じゃなかったです"),
                    )
                }
                ConjugationForm::Negative => {
                    alts.push(format!("{k_stem}ではない"));
                    alts.push(format!("{r_stem}ではない"));
                    (format!("{k_stem}じゃない"), format!("{r_stem}じゃない"))
                }
                ConjugationForm::Past => (format!("{k_stem}だった"), format!("{r_stem}だった")),
                ConjugationForm::PastNegative => {
                    alts.push(format!("{k_stem}ではなかった"));
                    alts.push(format!("{r_stem}ではなかった"));
                    (
                        format!("{k_stem}じゃなかった"),
                        format!("{r_stem}じゃなかった"),
                    )
                }
                ConjugationForm::Te => (format!("{k_stem}で"), format!("{r_stem}で")),
                ConjugationForm::ConditionalBa => {
                    alts.push(format!("{k_stem}であれば"));
                    alts.push(format!("{r_stem}であれば"));
                    (format!("{k_stem}なら"), format!("{r_stem}なら"))
                }
                ConjugationForm::ConditionalTara => {
                    (format!("{k_stem}だったら"), format!("{r_stem}だったら"))
                }
                ConjugationForm::Adverbial => (format!("{k_stem}に"), format!("{r_stem}に")),
                _ => return None,
            };
            Some(ConjugatedAnswer {
                primary_kanji: pk,
                primary_kana: pr,
                alternatives: alts,
            })
        }
    }
}

pub struct CoreEntry {
    pub kanji: &'static str,
    pub reading: &'static str,
    pub meaning: &'static str,
    pub class: WordClass,
}

impl CoreEntry {
    pub fn to_word(&self) -> ConjugationWord {
        ConjugationWord {
            kanji: self.kanji.into(),
            reading: self.reading.into(),
            meaning: self.meaning.into(),
            class: self.class,
        }
    }
}

/// Curated high-frequency core lexicon covering every verb class, irregular exception,
/// い-adjective, and な-adjective.
pub static CORE_WORDS: &[CoreEntry] = &[
    // Godan (all 9 endings + irregulars)
    CoreEntry { kanji: "買う", reading: "かう", meaning: "buy", class: WordClass::Godan },
    CoreEntry { kanji: "会う", reading: "あう", meaning: "meet", class: WordClass::Godan },
    CoreEntry { kanji: "言う", reading: "いう", meaning: "say", class: WordClass::Godan },
    CoreEntry { kanji: "使う", reading: "つかう", meaning: "use", class: WordClass::Godan },
    CoreEntry { kanji: "思う", reading: "おもう", meaning: "think", class: WordClass::Godan },
    CoreEntry { kanji: "問う", reading: "とう", meaning: "ask / question", class: WordClass::Godan },
    CoreEntry { kanji: "書く", reading: "かく", meaning: "write", class: WordClass::Godan },
    CoreEntry { kanji: "聞く", reading: "きく", meaning: "listen / ask", class: WordClass::Godan },
    CoreEntry { kanji: "歩く", reading: "あるく", meaning: "walk", class: WordClass::Godan },
    CoreEntry { kanji: "行く", reading: "いく", meaning: "go", class: WordClass::Godan },
    CoreEntry { kanji: "泳ぐ", reading: "およぐ", meaning: "swim", class: WordClass::Godan },
    CoreEntry { kanji: "急ぐ", reading: "いそぐ", meaning: "hurry", class: WordClass::Godan },
    CoreEntry { kanji: "話す", reading: "はなす", meaning: "speak", class: WordClass::Godan },
    CoreEntry { kanji: "出す", reading: "だす", meaning: "take out", class: WordClass::Godan },
    CoreEntry { kanji: "待つ", reading: "まつ", meaning: "wait", class: WordClass::Godan },
    CoreEntry { kanji: "持つ", reading: "もつ", meaning: "hold", class: WordClass::Godan },
    CoreEntry { kanji: "立つ", reading: "たつ", meaning: "stand", class: WordClass::Godan },
    CoreEntry { kanji: "死ぬ", reading: "しぬ", meaning: "die", class: WordClass::Godan },
    CoreEntry { kanji: "遊ぶ", reading: "あそぶ", meaning: "play", class: WordClass::Godan },
    CoreEntry { kanji: "呼ぶ", reading: "よぶ", meaning: "call", class: WordClass::Godan },
    CoreEntry { kanji: "選ぶ", reading: "えらぶ", meaning: "choose", class: WordClass::Godan },
    CoreEntry { kanji: "読む", reading: "よむ", meaning: "read", class: WordClass::Godan },
    CoreEntry { kanji: "飲む", reading: "のむ", meaning: "drink", class: WordClass::Godan },
    CoreEntry { kanji: "休む", reading: "やすむ", meaning: "rest", class: WordClass::Godan },
    CoreEntry { kanji: "取る", reading: "とる", meaning: "take", class: WordClass::Godan },
    CoreEntry { kanji: "作る", reading: "つくる", meaning: "make", class: WordClass::Godan },
    CoreEntry { kanji: "帰る", reading: "かえる", meaning: "return home", class: WordClass::Godan },
    CoreEntry { kanji: "走る", reading: "はしる", meaning: "run", class: WordClass::Godan },
    CoreEntry { kanji: "切る", reading: "きる", meaning: "cut", class: WordClass::Godan },
    CoreEntry { kanji: "知る", reading: "しる", meaning: "know", class: WordClass::Godan },
    CoreEntry { kanji: "入る", reading: "はいる", meaning: "enter", class: WordClass::Godan },
    CoreEntry { kanji: "ある", reading: "ある", meaning: "exist (inanimate)", class: WordClass::Godan },
    // Ichidan
    CoreEntry { kanji: "食べる", reading: "たべる", meaning: "eat", class: WordClass::Ichidan },
    CoreEntry { kanji: "見る", reading: "みる", meaning: "see / watch", class: WordClass::Ichidan },
    CoreEntry { kanji: "寝る", reading: "ねる", meaning: "sleep", class: WordClass::Ichidan },
    CoreEntry { kanji: "起きる", reading: "おきる", meaning: "wake up", class: WordClass::Ichidan },
    CoreEntry { kanji: "教える", reading: "おしえる", meaning: "teach / tell", class: WordClass::Ichidan },
    CoreEntry { kanji: "覚える", reading: "おぼえる", meaning: "remember", class: WordClass::Ichidan },
    CoreEntry { kanji: "忘れる", reading: "わすれる", meaning: "forget", class: WordClass::Ichidan },
    CoreEntry { kanji: "開ける", reading: "あける", meaning: "open", class: WordClass::Ichidan },
    CoreEntry { kanji: "閉める", reading: "しめる", meaning: "close", class: WordClass::Ichidan },
    CoreEntry { kanji: "着る", reading: "きる", meaning: "wear", class: WordClass::Ichidan },
    CoreEntry { kanji: "信じる", reading: "しんじる", meaning: "believe", class: WordClass::Ichidan },
    CoreEntry { kanji: "いる", reading: "いる", meaning: "exist (animate)", class: WordClass::Ichidan },
    // Irregulars (する / 来る)
    CoreEntry { kanji: "する", reading: "する", meaning: "do", class: WordClass::Suru },
    CoreEntry { kanji: "勉強する", reading: "べんきょうする", meaning: "study", class: WordClass::Suru },
    CoreEntry { kanji: "練習する", reading: "れんしゅうする", meaning: "practice", class: WordClass::Suru },
    CoreEntry { kanji: "来る", reading: "くる", meaning: "come", class: WordClass::Kuru },
    // い-adjectives
    CoreEntry { kanji: "いい", reading: "いい", meaning: "good", class: WordClass::IAdjective },
    CoreEntry { kanji: "高い", reading: "たかい", meaning: "high / expensive", class: WordClass::IAdjective },
    CoreEntry { kanji: "安い", reading: "やすい", meaning: "cheap", class: WordClass::IAdjective },
    CoreEntry { kanji: "大きい", reading: "おおきい", meaning: "big", class: WordClass::IAdjective },
    CoreEntry { kanji: "小さい", reading: "ちいさい", meaning: "small", class: WordClass::IAdjective },
    CoreEntry { kanji: "新しい", reading: "あたらしい", meaning: "new", class: WordClass::IAdjective },
    CoreEntry { kanji: "古い", reading: "ふるい", meaning: "old", class: WordClass::IAdjective },
    CoreEntry { kanji: "楽しい", reading: "たのしい", meaning: "fun", class: WordClass::IAdjective },
    CoreEntry { kanji: "難しい", reading: "むずかしい", meaning: "difficult", class: WordClass::IAdjective },
    CoreEntry { kanji: "忙しい", reading: "いそがしい", meaning: "busy", class: WordClass::IAdjective },
    CoreEntry { kanji: "寒い", reading: "さむい", meaning: "cold", class: WordClass::IAdjective },
    CoreEntry { kanji: "暑い", reading: "あつい", meaning: "hot", class: WordClass::IAdjective },
    // な-adjectives
    CoreEntry { kanji: "静か", reading: "しずか", meaning: "quiet", class: WordClass::NaAdjective },
    CoreEntry { kanji: "元気", reading: "げんき", meaning: "energetic / well", class: WordClass::NaAdjective },
    CoreEntry { kanji: "好き", reading: "すき", meaning: "liked / favorite", class: WordClass::NaAdjective },
    CoreEntry { kanji: "嫌い", reading: "きらい", meaning: "disliked", class: WordClass::NaAdjective },
    CoreEntry { kanji: "簡単", reading: "かんたん", meaning: "simple / easy", class: WordClass::NaAdjective },
    CoreEntry { kanji: "大切", reading: "たいせつ", meaning: "important", class: WordClass::NaAdjective },
    CoreEntry { kanji: "便利", reading: "べんり", meaning: "convenient", class: WordClass::NaAdjective },
    CoreEntry { kanji: "有名", reading: "ゆうめい", meaning: "famous", class: WordClass::NaAdjective },
    CoreEntry { kanji: "綺麗", reading: "きれい", meaning: "pretty / clean", class: WordClass::NaAdjective },
];

/// High-frequency godan `-る` verbs that look like ichidan (`-いる`/`-える`) so external
/// Mined/Anki words are never misconjugated.
const GODAN_IRU_ERU_EXCEPTIONS: &[&str] = &[
    "帰る", "かえる", "走る", "はしる", "切る", "きる", "知る", "しる", "入る", "はいる",
    "要る", "いる", "喋る", "しゃべる", "滑る", "すべる", "減る", "へる", "蹴る", "ける",
    "焦る", "あせる", "限る", "かぎる", "握る", "にぎる", "練る", "ねる", "参る", "まいる",
    "混じる", "まじる", "散る", "ちる", "照る", "てる", "罵る", "ののしる", "嘲る", "あざける",
    "覆る", "くつがえる", "蘇る", "よみがえる", "翻る", "ひるがえる", "茂る", "しげる",
    "湿る", "しめる", "遮る", "さえぎる", "陥る", "おちいる", "裏切る", "うらぎる",
];

/// Resolves a mined or Anki word into a verified `ConjugationWord` using the core lexicon
/// and unambiguous conjugation-class rules. Returns `None` when the class cannot be verified
/// so words are never misconjugated.
pub fn classify_external_word(
    kanji: &str,
    reading: Option<&str>,
    meaning: &str,
) -> Option<ConjugationWord> {
    let k = kanji.trim();
    if k.is_empty() {
        return None;
    }
    if let Some(core) = CORE_WORDS
        .iter()
        .find(|w| w.kanji == k || reading.is_some_and(|r| r.trim() == w.reading && w.kanji == k))
    {
        return Some(ConjugationWord {
            kanji: core.kanji.into(),
            reading: core.reading.into(),
            meaning: if meaning.trim().is_empty() {
                core.meaning.into()
            } else {
                meaning.trim().into()
            },
            class: core.class,
        });
    }

    let r = reading.map(str::trim).filter(|s| !s.is_empty())?;
    // Require hiragana reading so conjugation output is clean.
    if !r.chars().all(|c| matches!(c, '\u{3041}'..='\u{3096}' | 'ー')) {
        return None;
    }

    if k.ends_with("する") && r.ends_with("する") && r.chars().count() >= 3 {
        return Some(ConjugationWord {
            kanji: k.into(),
            reading: r.into(),
            meaning: meaning.trim().into(),
            class: WordClass::Suru,
        });
    }
    if (k.ends_with("来る") || k == "くる") && r.ends_with("くる") {
        return Some(ConjugationWord {
            kanji: k.into(),
            reading: r.into(),
            meaning: meaning.trim().into(),
            class: WordClass::Kuru,
        });
    }

    if GODAN_IRU_ERU_EXCEPTIONS.contains(&k) {
        return Some(ConjugationWord {
            kanji: k.into(),
            reading: r.into(),
            meaning: meaning.trim().into(),
            class: WordClass::Godan,
        });
    }

    // Unambiguous godan endings (not る, since -る can be godan or ichidan).
    if let Some((_, last)) = split_last_char(r)
        && matches!(last, 'う' | 'く' | 'ぐ' | 'す' | 'つ' | 'ぬ' | 'ぶ' | 'む')
        && split_last_char(k).is_some_and(|(_, ke)| ke == last)
        && r.chars().count() >= 2
    {
        return Some(ConjugationWord {
            kanji: k.into(),
            reading: r.into(),
            meaning: meaning.trim().into(),
            class: WordClass::Godan,
        });
    }

    // い-adjective ending in しい (unambiguously い-adjective)
    if k.ends_with("しい") && r.ends_with("しい") && r.chars().count() >= 3 {
        return Some(ConjugationWord {
            kanji: k.into(),
            reading: r.into(),
            meaning: meaning.trim().into(),
            class: WordClass::IAdjective,
        });
    }

    None
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConjugationSource {
    #[default]
    Core,
    Mined,
    Anki,
    Combined,
}

impl ConjugationSource {
    pub fn key(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Mined => "mined",
            Self::Anki => "anki",
            Self::Combined => "combined",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "mined" => Self::Mined,
            "anki" => Self::Anki,
            "combined" => Self::Combined,
            _ => Self::Core,
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConjugationPreferences {
    pub source: ConjugationSource,
    pub forms: BTreeSet<ConjugationForm>,
    pub show_furigana: bool,
    #[serde(default)]
    pub show_form_endings: bool,
    #[serde(default = "default_true")]
    pub show_translation: bool,
    pub adaptive: bool,
}

impl Default for ConjugationPreferences {
    fn default() -> Self {
        Self {
            source: ConjugationSource::Core,
            forms: ConjugationForm::DEFAULT_FORMS.into_iter().collect(),
            show_furigana: false,
            show_form_endings: false,
            show_translation: true,
            adaptive: true,
        }
    }
}

impl ConjugationPreferences {
    pub fn normalize(&mut self) {
        if self.forms.is_empty() {
            self.forms = ConjugationForm::DEFAULT_FORMS.into_iter().collect();
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConjugationTrainer {
    pub preferences: ConjugationPreferences,
    pub form_stats: BTreeMap<String, Performance>,
    pub word_stats: BTreeMap<String, Performance>,
}

impl ConjugationTrainer {
    pub fn normalize(&mut self) {
        self.preferences.normalize();
        self.form_stats.retain(|k, _| !k.trim().is_empty());
        self.word_stats.retain(|k, _| !k.trim().is_empty());
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedConjugationTrainer {
    pub revision: u64,
    pub trainer: ConjugationTrainer,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConjugationPoolResponse {
    pub core_count: usize,
    pub mined_count: usize,
    pub anki_count: usize,
    pub mined_words: Vec<ConjugationWord>,
    pub anki_words: Vec<ConjugationWord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConjugationCard {
    pub word: ConjugationWord,
    pub form: ConjugationForm,
    pub answer: ConjugatedAnswer,
}

#[derive(Default)]
pub struct ConjugationDeck {
    candidates: Vec<ConjugationCard>,
    retries: VecDeque<(usize, ConjugationCard)>,
    adaptive: bool,
    last_key: Option<(String, ConjugationForm)>,
}

impl ConjugationDeck {
    pub fn new(words: &[ConjugationWord], prefs: &ConjugationPreferences) -> Self {
        let mut candidates = Vec::new();
        for w in words {
            for &form in &prefs.forms {
                if let Some(answer) = conjugate(w, form) {
                    candidates.push(ConjugationCard {
                        word: w.clone(),
                        form,
                        answer,
                    });
                }
            }
        }
        Self {
            candidates,
            retries: VecDeque::new(),
            adaptive: prefs.adaptive,
            last_key: None,
        }
    }

    pub fn retry(&mut self, card: ConjugationCard) {
        self.retries.push_back((3, card));
    }

    pub fn draw(
        &mut self,
        trainer: &ConjugationTrainer,
        mut pick: impl FnMut(usize) -> usize,
    ) -> Option<ConjugationCard> {
        for (wait, _) in &mut self.retries {
            *wait = wait.saturating_sub(1);
        }
        if self.retries.front().is_some_and(|(wait, _)| *wait == 0) {
            let (_, card) = self.retries.pop_front().unwrap();
            self.last_key = Some((card.word.kanji.clone(), card.form));
            return Some(card);
        }
        if self.candidates.is_empty() {
            return None;
        }
        let chosen = if self.adaptive {
            let weights: Vec<usize> = self
                .candidates
                .iter()
                .map(|c| {
                    let same_as_last = self
                        .last_key
                        .as_ref()
                        .is_some_and(|(k, f)| k == &c.word.kanji && *f == c.form);
                    if same_as_last && self.candidates.len() > 1 {
                        return 0;
                    }
                    let fw = trainer
                        .form_stats
                        .get(c.form.key())
                        .map_or(2, Performance::weight);
                    let ww = trainer
                        .word_stats
                        .get(&c.word.kanji)
                        .map_or(2, Performance::weight);
                    (fw + ww).max(1)
                })
                .collect();
            let total: usize = weights.iter().sum();
            if total == 0 {
                self.candidates[pick(self.candidates.len()) % self.candidates.len()].clone()
            } else {
                let mut target = pick(total) % total;
                let mut idx = 0;
                for (i, &w) in weights.iter().enumerate() {
                    if target < w {
                        idx = i;
                        break;
                    }
                    target -= w;
                }
                self.candidates[idx].clone()
            }
        } else {
            let mut idx = pick(self.candidates.len()) % self.candidates.len();
            if self.candidates.len() > 1
                && self
                    .last_key
                    .as_ref()
                    .is_some_and(|(k, f)| k == &self.candidates[idx].word.kanji && *f == self.candidates[idx].form)
            {
                idx = (idx + 1) % self.candidates.len();
            }
            self.candidates[idx].clone()
        };
        self.last_key = Some((chosen.word.kanji.clone(), chosen.form));
        Some(chosen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(kanji: &str, reading: &str, class: WordClass) -> ConjugationWord {
        ConjugationWord {
            kanji: kanji.into(),
            reading: reading.into(),
            meaning: String::new(),
            class,
        }
    }

    #[test]
    fn conjugates_godan_ichidan_suru_kuru_and_all_irregulars() {
        // Godan: 買う (u -> wa negative), 書く, 泳ぐ, 話す, 待つ, 死ぬ, 遊ぶ, 読む, 帰る
        let kau = word("買う", "かう", WordClass::Godan);
        assert_eq!(conjugate(&kau, ConjugationForm::Polite).unwrap().primary_kanji, "買います");
        assert_eq!(conjugate(&kau, ConjugationForm::Negative).unwrap().primary_kanji, "買わない");
        assert_eq!(conjugate(&kau, ConjugationForm::Past).unwrap().primary_kanji, "買った");
        assert_eq!(conjugate(&kau, ConjugationForm::Te).unwrap().primary_kanji, "買って");
        assert_eq!(conjugate(&kau, ConjugationForm::Potential).unwrap().primary_kanji, "買える");
        assert_eq!(conjugate(&kau, ConjugationForm::Volitional).unwrap().primary_kanji, "買おう");
        assert_eq!(conjugate(&kau, ConjugationForm::ConditionalBa).unwrap().primary_kanji, "買えば");
        assert_eq!(conjugate(&kau, ConjugationForm::ConditionalTara).unwrap().primary_kanji, "買ったら");
        assert_eq!(conjugate(&kau, ConjugationForm::Passive).unwrap().primary_kanji, "買われる");
        assert_eq!(conjugate(&kau, ConjugationForm::Causative).unwrap().primary_kanji, "買わせる");
        let kau_cp = conjugate(&kau, ConjugationForm::CausativePassive).unwrap();
        assert_eq!(kau_cp.primary_kanji, "買わせられる");
        assert!(kau_cp.matches("買わされる"));
        assert!(kau_cp.matches("かわされる"));
        assert_eq!(conjugate(&kau, ConjugationForm::Imperative).unwrap().primary_kanji, "買え");

        // Irregular 行く -> 行って / 行った / 行ったら
        let iku = word("行く", "いく", WordClass::Godan);
        assert_eq!(conjugate(&iku, ConjugationForm::Te).unwrap().primary_kanji, "行って");
        assert_eq!(conjugate(&iku, ConjugationForm::Te).unwrap().primary_kana, "いって");
        assert_eq!(conjugate(&iku, ConjugationForm::Past).unwrap().primary_kanji, "行った");
        assert_eq!(conjugate(&iku, ConjugationForm::ConditionalTara).unwrap().primary_kanji, "行ったら");

        // Irregular ある -> ない / なかった
        let aru = word("ある", "ある", WordClass::Godan);
        assert_eq!(conjugate(&aru, ConjugationForm::Negative).unwrap().primary_kana, "ない");
        assert_eq!(conjugate(&aru, ConjugationForm::PastNegative).unwrap().primary_kana, "なかった");

        // Irregular 問う / 請う -> 問うて / 問うた
        let tou = word("問う", "とう", WordClass::Godan);
        assert_eq!(conjugate(&tou, ConjugationForm::Te).unwrap().primary_kanji, "問うて");
        assert_eq!(conjugate(&tou, ConjugationForm::Past).unwrap().primary_kanji, "問うた");

        // Godan 泳ぐ -> 泳いで, 話す -> 話して, 読む -> 読んで
        assert_eq!(conjugate(&word("泳ぐ", "およぐ", WordClass::Godan), ConjugationForm::Te).unwrap().primary_kanji, "泳いで");
        assert_eq!(conjugate(&word("話す", "はなす", WordClass::Godan), ConjugationForm::Te).unwrap().primary_kanji, "話して");
        assert_eq!(conjugate(&word("読む", "よむ", WordClass::Godan), ConjugationForm::Past).unwrap().primary_kanji, "読んだ");

        // Ichidan: 食べる
        let taberu = word("食べる", "たべる", WordClass::Ichidan);
        assert_eq!(conjugate(&taberu, ConjugationForm::Polite).unwrap().primary_kanji, "食べます");
        assert_eq!(conjugate(&taberu, ConjugationForm::Negative).unwrap().primary_kanji, "食べない");
        assert_eq!(conjugate(&taberu, ConjugationForm::Te).unwrap().primary_kanji, "食べて");
        let taberu_pot = conjugate(&taberu, ConjugationForm::Potential).unwrap();
        assert_eq!(taberu_pot.primary_kanji, "食べられる");
        assert!(taberu_pot.matches("食べれる"));
        assert!(taberu_pot.matches("taberareru"));
        assert_eq!(conjugate(&taberu, ConjugationForm::Volitional).unwrap().primary_kanji, "食べよう");
        assert_eq!(conjugate(&taberu, ConjugationForm::Imperative).unwrap().primary_kanji, "食べろ");

        // Suru: 勉強する
        let benkyou = word("勉強する", "べんきょうする", WordClass::Suru);
        assert_eq!(conjugate(&benkyou, ConjugationForm::Polite).unwrap().primary_kanji, "勉強します");
        assert_eq!(conjugate(&benkyou, ConjugationForm::Potential).unwrap().primary_kanji, "勉強できる");
        assert_eq!(conjugate(&benkyou, ConjugationForm::Passive).unwrap().primary_kanji, "勉強される");
        assert_eq!(conjugate(&benkyou, ConjugationForm::Causative).unwrap().primary_kanji, "勉強させる");
        assert_eq!(conjugate(&benkyou, ConjugationForm::Imperative).unwrap().primary_kanji, "勉強しろ");

        // Kuru: 来る (reading shifts く -> き / こ)
        let kuru = word("来る", "くる", WordClass::Kuru);
        assert_eq!(conjugate(&kuru, ConjugationForm::Polite).unwrap().primary_kana, "きます");
        assert_eq!(conjugate(&kuru, ConjugationForm::Negative).unwrap().primary_kana, "こない");
        assert_eq!(conjugate(&kuru, ConjugationForm::Past).unwrap().primary_kana, "きた");
        assert_eq!(conjugate(&kuru, ConjugationForm::Te).unwrap().primary_kana, "きて");
        assert_eq!(conjugate(&kuru, ConjugationForm::Potential).unwrap().primary_kana, "こられる");
        assert_eq!(conjugate(&kuru, ConjugationForm::Volitional).unwrap().primary_kana, "こよう");
        assert_eq!(conjugate(&kuru, ConjugationForm::ConditionalBa).unwrap().primary_kana, "くれば");
        assert_eq!(conjugate(&kuru, ConjugationForm::Imperative).unwrap().primary_kana, "こい");
    }

    #[test]
    fn conjugates_i_adjectives_including_ii_and_na_adjectives() {
        let ii = word("いい", "いい", WordClass::IAdjective);
        assert_eq!(conjugate(&ii, ConjugationForm::Negative).unwrap().primary_kana, "よくない");
        assert_eq!(conjugate(&ii, ConjugationForm::Past).unwrap().primary_kana, "よかった");
        assert_eq!(conjugate(&ii, ConjugationForm::PastNegative).unwrap().primary_kana, "よくなかった");
        assert_eq!(conjugate(&ii, ConjugationForm::Te).unwrap().primary_kana, "よくて");
        assert_eq!(conjugate(&ii, ConjugationForm::Adverbial).unwrap().primary_kana, "よく");

        let takai = word("高い", "たかい", WordClass::IAdjective);
        assert_eq!(conjugate(&takai, ConjugationForm::Negative).unwrap().primary_kanji, "高くない");
        assert_eq!(conjugate(&takai, ConjugationForm::Past).unwrap().primary_kanji, "高かった");
        assert_eq!(conjugate(&takai, ConjugationForm::Adverbial).unwrap().primary_kanji, "高く");

        let shizuka = word("静か", "しずか", WordClass::NaAdjective);
        let shizuka_neg = conjugate(&shizuka, ConjugationForm::Negative).unwrap();
        assert_eq!(shizuka_neg.primary_kanji, "静かじゃない");
        assert!(shizuka_neg.matches("静かではない"));
        assert!(shizuka_neg.matches("しずかじゃない"));
        assert_eq!(conjugate(&shizuka, ConjugationForm::Past).unwrap().primary_kanji, "静かだった");
        assert_eq!(conjugate(&shizuka, ConjugationForm::Te).unwrap().primary_kanji, "静かで");
        assert_eq!(conjugate(&shizuka, ConjugationForm::Adverbial).unwrap().primary_kanji, "静かに");
    }

    #[test]
    fn classifies_external_words_safely_without_misconjugating_ambiguous_ru_verbs() {
        assert_eq!(classify_external_word("帰る", Some("かえる"), "return").unwrap().class, WordClass::Godan);
        assert_eq!(classify_external_word("準備する", Some("じゅんびする"), "prepare").unwrap().class, WordClass::Suru);
        assert_eq!(classify_external_word("美しい", Some("うつくしい"), "beautiful").unwrap().class, WordClass::IAdjective);
        assert_eq!(classify_external_word("動く", Some("うごく"), "move").unwrap().class, WordClass::Godan);
        // Unknown -る verb with ambiguous class is excluded rather than guessed wrong.
        assert!(classify_external_word("謎る", Some("なぞる"), "trace").is_none());
    }

    #[test]
    fn adaptive_deck_requeues_missed_card_three_draws_ahead() {
        let words: Vec<ConjugationWord> = CORE_WORDS.iter().take(6).map(CoreEntry::to_word).collect();
        let prefs = ConjugationPreferences::default();
        let trainer = ConjugationTrainer::default();
        let mut deck = ConjugationDeck::new(&words, &prefs);
        let missed = deck.draw(&trainer, |_| 0).unwrap();
        deck.retry(missed.clone());
        let _ = deck.draw(&trainer, |_| 1).unwrap();
        let _ = deck.draw(&trainer, |_| 2).unwrap();
        let third = deck.draw(&trainer, |_| 3).unwrap();
        assert_eq!(third.word.kanji, missed.word.kanji);
        assert_eq!(third.form, missed.form);
    }
}
