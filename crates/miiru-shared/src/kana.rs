use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Script {
    Hiragana,
    Katakana,
    #[default]
    Both,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Characters,
    Similar,
    Words,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Font {
    #[default]
    Sans,
    Mincho,
    Brush,
    Random,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Set {
    Gojuon,
    Voiced,
    Yoon,
}

pub struct Sound {
    pub romaji: &'static str,
    pub hiragana: &'static str,
    pub katakana: &'static str,
    pub alternatives: &'static [&'static str],
    pub group: &'static str,
    pub set: Set,
}

macro_rules! sounds {
    ($($set:ident, $group:literal: $(($r:literal,$h:literal,$k:literal $(,$alt:literal)*)),+;)*) => {
        pub static SOUNDS: &[Sound] = &[$($(Sound {
            romaji: $r, hiragana: $h, katakana: $k, alternatives: &[$($alt),*],
            group: $group, set: Set::$set,
        }),+),*];
    };
}

sounds! {
    Gojuon, "A": ("a","あ","ア"),("i","い","イ"),("u","う","ウ"),("e","え","エ"),("o","お","オ");
    Gojuon, "K": ("ka","か","カ"),("ki","き","キ"),("ku","く","ク"),("ke","け","ケ"),("ko","こ","コ");
    Gojuon, "S": ("sa","さ","サ"),("shi","し","シ","si"),("su","す","ス"),("se","せ","セ"),("so","そ","ソ");
    Gojuon, "T": ("ta","た","タ"),("chi","ち","チ","ti"),("tsu","つ","ツ","tu"),("te","て","テ"),("to","と","ト");
    Gojuon, "N": ("na","な","ナ"),("ni","に","ニ"),("nu","ぬ","ヌ"),("ne","ね","ネ"),("no","の","ノ");
    Gojuon, "H": ("ha","は","ハ"),("hi","ひ","ヒ"),("fu","ふ","フ","hu"),("he","へ","ヘ"),("ho","ほ","ホ");
    Gojuon, "M": ("ma","ま","マ"),("mi","み","ミ"),("mu","む","ム"),("me","め","メ"),("mo","も","モ");
    Gojuon, "Y": ("ya","や","ヤ"),("yu","ゆ","ユ"),("yo","よ","ヨ");
    Gojuon, "R": ("ra","ら","ラ"),("ri","り","リ"),("ru","る","ル"),("re","れ","レ"),("ro","ろ","ロ");
    Gojuon, "W": ("wa","わ","ワ"),("wo","を","ヲ","o"),("n","ん","ン","nn","n'");
    Voiced, "G": ("ga","が","ガ"),("gi","ぎ","ギ"),("gu","ぐ","グ"),("ge","げ","ゲ"),("go","ご","ゴ");
    Voiced, "Z": ("za","ざ","ザ"),("ji","じ","ジ","zi"),("zu","ず","ズ"),("ze","ぜ","ゼ"),("zo","ぞ","ゾ");
    Voiced, "D": ("da","だ","ダ"),("di","ぢ","ヂ","ji","zi"),("du","づ","ヅ","zu"),("de","で","デ"),("do","ど","ド");
    Voiced, "B": ("ba","ば","バ"),("bi","び","ビ"),("bu","ぶ","ブ"),("be","べ","ベ"),("bo","ぼ","ボ");
    Voiced, "P": ("pa","ぱ","パ"),("pi","ぴ","ピ"),("pu","ぷ","プ"),("pe","ぺ","ペ"),("po","ぽ","ポ");
    Yoon, "KY": ("kya","きゃ","キャ"),("kyu","きゅ","キュ"),("kyo","きょ","キョ");
    Yoon, "SH": ("sha","しゃ","シャ","sya"),("shu","しゅ","シュ","syu"),("sho","しょ","ショ","syo");
    Yoon, "CH": ("cha","ちゃ","チャ","tya","cya"),("chu","ちゅ","チュ","tyu","cyu"),("cho","ちょ","チョ","tyo","cyo");
    Yoon, "NY": ("nya","にゃ","ニャ"),("nyu","にゅ","ニュ"),("nyo","にょ","ニョ");
    Yoon, "HY": ("hya","ひゃ","ヒャ"),("hyu","ひゅ","ヒュ"),("hyo","ひょ","ヒョ");
    Yoon, "MY": ("mya","みゃ","ミャ"),("myu","みゅ","ミュ"),("myo","みょ","ミョ");
    Yoon, "RY": ("rya","りゃ","リャ"),("ryu","りゅ","リュ"),("ryo","りょ","リョ");
    Yoon, "GY": ("gya","ぎゃ","ギャ"),("gyu","ぎゅ","ギュ"),("gyo","ぎょ","ギョ");
    Yoon, "J": ("ja","じゃ","ジャ","zya","jya"),("ju","じゅ","ジュ","zyu","jyu"),("jo","じょ","ジョ","zyo","jyo");
    Yoon, "BY": ("bya","びゃ","ビャ"),("byu","びゅ","ビュ"),("byo","びょ","ビョ");
    Yoon, "PY": ("pya","ぴゃ","ピャ"),("pyu","ぴゅ","ピュ"),("pyo","ぴょ","ピョ");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Card {
    pub text: &'static str,
    pub romaji: &'static str,
    pub alternatives: &'static [&'static str],
}

impl Card {
    pub fn matches(self, input: &str) -> bool {
        self.romaji.eq_ignore_ascii_case(input)
            || self
                .alternatives
                .iter()
                .any(|answer| answer.eq_ignore_ascii_case(input))
    }
}

const WORDS: &[(Script, Card)] = &[
    (
        Script::Hiragana,
        Card {
            text: "さくら",
            romaji: "sakura",
            alternatives: &[],
        },
    ),
    (
        Script::Hiragana,
        Card {
            text: "にほん",
            romaji: "nihon",
            alternatives: &[],
        },
    ),
    (
        Script::Hiragana,
        Card {
            text: "すし",
            romaji: "sushi",
            alternatives: &["susi"],
        },
    ),
    (
        Script::Hiragana,
        Card {
            text: "ねこ",
            romaji: "neko",
            alternatives: &[],
        },
    ),
    (
        Script::Hiragana,
        Card {
            text: "いぬ",
            romaji: "inu",
            alternatives: &[],
        },
    ),
    (
        Script::Hiragana,
        Card {
            text: "ちず",
            romaji: "chizu",
            alternatives: &["tizu"],
        },
    ),
    (
        Script::Hiragana,
        Card {
            text: "でんわ",
            romaji: "denwa",
            alternatives: &["dennwa"],
        },
    ),
    (
        Script::Hiragana,
        Card {
            text: "しゃしん",
            romaji: "shashin",
            alternatives: &["syasin", "shasin", "syashin"],
        },
    ),
    (
        Script::Katakana,
        Card {
            text: "コンビニ",
            romaji: "konbini",
            alternatives: &["konnbini", "kombini"],
        },
    ),
    (
        Script::Katakana,
        Card {
            text: "テレビ",
            romaji: "terebi",
            alternatives: &[],
        },
    ),
    (
        Script::Katakana,
        Card {
            text: "カメラ",
            romaji: "kamera",
            alternatives: &[],
        },
    ),
    (
        Script::Katakana,
        Card {
            text: "ラジオ",
            romaji: "rajio",
            alternatives: &["razio"],
        },
    ),
    (
        Script::Katakana,
        Card {
            text: "ホテル",
            romaji: "hoteru",
            alternatives: &[],
        },
    ),
    (
        Script::Katakana,
        Card {
            text: "バナナ",
            romaji: "banana",
            alternatives: &[],
        },
    ),
    (
        Script::Katakana,
        Card {
            text: "ピアノ",
            romaji: "piano",
            alternatives: &[],
        },
    ),
    (
        Script::Katakana,
        Card {
            text: "アニメ",
            romaji: "anime",
            alternatives: &[],
        },
    ),
];

const SIMILAR_HIRAGANA: &str = "あおぬめわれねさきるろ";
const SIMILAR_KATAKANA: &str = "シツソンクケタウワフ";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub script: Script,
    pub mode: Mode,
    pub font: Font,
    pub selected: BTreeSet<String>,
    pub adaptive: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            script: Script::Both,
            mode: Mode::Characters,
            font: Font::Sans,
            selected: SOUNDS
                .iter()
                .filter(|s| s.set == Set::Gojuon)
                .map(|s| s.romaji.into())
                .collect(),
            adaptive: false,
        }
    }
}

impl Preferences {
    pub fn pool(&self) -> Vec<Card> {
        if self.mode == Mode::Words {
            return WORDS
                .iter()
                .filter(|(script, _)| self.script == Script::Both || *script == self.script)
                .map(|(_, card)| *card)
                .collect();
        }
        let mut cards = Vec::new();
        for sound in SOUNDS.iter().filter(|s| self.selected.contains(s.romaji)) {
            for (script, text, similar) in [
                (Script::Hiragana, sound.hiragana, SIMILAR_HIRAGANA),
                (Script::Katakana, sound.katakana, SIMILAR_KATAKANA),
            ] {
                if (self.script == Script::Both || self.script == script)
                    && (self.mode != Mode::Similar || similar.contains(text))
                {
                    cards.push(Card {
                        text,
                        romaji: sound.romaji,
                        alternatives: sound.alternatives,
                    });
                }
            }
        }
        cards
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Performance {
    pub attempts: u64,
    pub correct: u64,
    pub total_ms: u64,
    pub best_streak: u64,
}

impl Performance {
    pub fn average_ms(&self) -> u64 {
        self.total_ms.checked_div(self.attempts).unwrap_or(0)
    }

    pub fn accuracy(&self) -> u64 {
        if self.attempts == 0 {
            return 0;
        }
        ((u128::from(self.correct) * 100 + u128::from(self.attempts / 2))
            / u128::from(self.attempts)) as u64
    }

    pub fn weight(&self) -> usize {
        let misses = self.attempts.saturating_sub(self.correct);
        let rate = u128::from(misses) * 3 / u128::from(self.attempts.max(1));
        1 + rate as usize + usize::from(self.average_ms() > 2000)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trainer {
    pub preferences: Preferences,
    pub stats: BTreeMap<String, Performance>,
}

impl Trainer {
    pub fn normalize(&mut self) {
        self.preferences
            .selected
            .retain(|key| SOUNDS.iter().any(|s| s.romaji == key));
        if self.preferences.selected.is_empty() {
            self.preferences.selected = Preferences::default().selected;
        }
        self.stats.retain(|key, stat| {
            stat.correct = stat.correct.min(stat.attempts);
            stat.best_streak = stat.best_streak.min(stat.correct);
            stat.attempts > 0
                && (SOUNDS
                    .iter()
                    .any(|s| s.hiragana == key || s.katakana == key)
                    || WORDS.iter().any(|(_, card)| card.text == key))
        });
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTrainer {
    pub revision: u64,
    pub trainer: Trainer,
}

#[derive(Default)]
pub struct Deck {
    cards: Vec<Card>,
    upcoming: VecDeque<Card>,
    retries: VecDeque<(u64, Card)>,
    draws: u64,
    last: Option<Card>,
}

impl Deck {
    pub fn new(prefs: &Preferences) -> Self {
        Self {
            cards: prefs.pool(),
            ..Self::default()
        }
    }

    pub fn retry(&mut self, card: Card) {
        self.retries.retain(|(_, pending)| *pending != card);
        self.retries.push_back((self.draws + 4, card));
    }

    pub fn draw(
        &mut self,
        trainer: &Trainer,
        mut random_index: impl FnMut(usize) -> usize,
    ) -> Option<Card> {
        self.draws += 1;
        let next = if self
            .retries
            .front()
            .is_some_and(|(due, _)| *due <= self.draws)
        {
            let (_, card) = self.retries.pop_front()?;
            self.upcoming.retain(|candidate| *candidate != card);
            card
        } else {
            if self.upcoming.is_empty() {
                let mut upcoming = Vec::new();
                for card in &self.cards {
                    let repetitions = if trainer.preferences.adaptive {
                        trainer.stats.get(card.text).map_or(1, Performance::weight)
                    } else {
                        1
                    };
                    upcoming.extend(std::iter::repeat_n(*card, repetitions));
                }
                for i in (1..upcoming.len()).rev() {
                    upcoming.swap(i, random_index(i + 1));
                }
                self.upcoming = upcoming.into();
            }
            let position = self
                .upcoming
                .iter()
                .position(|card| {
                    Some(*card) != self.last
                        && !self.retries.iter().any(|(_, pending)| card == pending)
                })
                .or_else(|| {
                    self.upcoming
                        .iter()
                        .position(|card| !self.retries.iter().any(|(_, pending)| card == pending))
                });
            if let Some(position) = position {
                self.upcoming.remove(position)?
            } else if let Some(card) = self
                .cards
                .iter()
                .copied()
                .find(|card| !self.retries.iter().any(|(_, pending)| card == pending))
            {
                card
            } else {
                self.upcoming.pop_front()?
            }
        };
        self.last = Some(next);
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_and_modes_build_expected_decks() {
        assert_eq!(
            [Set::Gojuon, Set::Voiced, Set::Yoon]
                .map(|set| SOUNDS.iter().filter(|s| s.set == set).count()),
            [46, 25, 33]
        );
        let mut prefs = Preferences::default();
        assert_eq!(prefs.pool().len(), 92);
        prefs
            .selected
            .extend(SOUNDS.iter().map(|s| s.romaji.into()));
        assert_eq!(prefs.pool().len(), 208);
        prefs.mode = Mode::Similar;
        assert!(prefs.pool().iter().any(|c| c.text == "ツ"));
        assert!(!prefs.pool().iter().any(|c| c.text == "きゃ"));
        prefs.mode = Mode::Words;
        prefs.script = Script::Katakana;
        assert!(prefs.pool().iter().any(|c| c.text == "コンビニ"));
        assert!(!prefs.pool().iter().any(|c| c.text == "さくら"));
    }

    #[test]
    fn accepts_exact_hepburn_and_kunrei_without_completing_n_row_early() {
        let mut prefs = Preferences::default();
        prefs
            .selected
            .extend(SOUNDS.iter().map(|s| s.romaji.into()));
        let cards = prefs.pool();
        for (kana, answer) in [
            ("し", "SI"),
            ("チ", "ti"),
            ("つ", "tu"),
            ("フ", "hu"),
            ("じ", "zi"),
            ("シャ", "sya"),
            ("ちゃ", "tya"),
            ("ん", "n'"),
        ] {
            assert!(
                cards
                    .iter()
                    .find(|c| c.text == kana)
                    .unwrap()
                    .matches(answer)
            );
        }
        for kana in ["な", "に", "ぬ", "ね", "の"] {
            assert!(!cards.iter().find(|c| c.text == kana).unwrap().matches("n"));
        }
        assert!(cards.iter().find(|c| c.text == "ん").unwrap().matches("n"));
    }

    #[test]
    fn retries_follow_three_intervening_draws_across_refills() {
        let trainer = Trainer::default();
        let mut deck = Deck::new(&trainer.preferences);
        while deck.upcoming.len() != 1 {
            deck.draw(&trainer, |_| 0);
        }
        let missed = deck.draw(&trainer, |_| 0).unwrap();
        deck.retry(missed);
        for _ in 0..3 {
            assert_ne!(deck.draw(&trainer, |_| 0), Some(missed));
        }
        assert_eq!(deck.draw(&trainer, |_| 0), Some(missed));
    }

    #[test]
    fn retry_waits_even_when_only_one_other_card_is_available() {
        let mut trainer = Trainer::default();
        trainer.preferences.script = Script::Hiragana;
        trainer.preferences.selected = ["a".into(), "i".into()].into();
        let mut deck = Deck::new(&trainer.preferences);
        let missed = deck.draw(&trainer, |_| 0).unwrap();
        deck.retry(missed);
        for _ in 0..3 {
            assert_ne!(deck.draw(&trainer, |_| 0), Some(missed));
        }
        assert_eq!(deck.draw(&trainer, |_| 0), Some(missed));
    }

    #[test]
    fn adaptive_deck_repeats_slow_and_missed_cards() {
        let mut trainer = Trainer::default();
        trainer.preferences.script = Script::Hiragana;
        trainer.preferences.selected = ["a".into(), "i".into(), "u".into()].into();
        trainer.stats.insert(
            "あ".into(),
            Performance {
                attempts: 4,
                correct: 0,
                total_ms: 12_000,
                best_streak: 0,
            },
        );
        let counts = |trainer: &Trainer| {
            let mut deck = Deck::new(&trainer.preferences);
            deck.draw(trainer, |_| 0).unwrap();
            deck.upcoming
                .iter()
                .chain(deck.last.iter())
                .filter(|card| card.text == "あ")
                .count()
        };
        assert_eq!(counts(&trainer), 1);
        trainer.preferences.adaptive = true;
        assert_eq!(counts(&trainer), 5);
    }
}
