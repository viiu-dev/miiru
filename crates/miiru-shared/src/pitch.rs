use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PitchPattern {
    Heiban,
    Atamadaka,
    Nakadaka,
    Odaka,
}

impl PitchPattern {
    pub const fn jp_label(self) -> &'static str {
        match self {
            Self::Heiban => "平板",
            Self::Atamadaka => "頭高",
            Self::Nakadaka => "中高",
            Self::Odaka => "尾高",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PitchEntry {
    pub word: String,
    pub reading: String,
    pub downstep: u8,
    pub pattern: PitchPattern,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PitchLookupRequest {
    pub words: Vec<String>,
}

fn is_small_combining_kana(c: char) -> bool {
    matches!(
        c,
        'ゃ' | 'ゅ' | 'ょ' | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゎ'
            | 'ャ' | 'ュ' | 'ョ' | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ヮ'
    )
}

pub fn split_morae(reading: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for ch in reading.chars() {
        if is_small_combining_kana(ch) {
            if let Some(last) = out.last_mut() {
                last.push(ch);
            } else {
                out.push(ch.to_string());
            }
        } else {
            out.push(ch.to_string());
        }
    }
    out
}

pub fn mora_count(reading: &str) -> usize {
    split_morae(reading).len()
}

pub fn classify_pitch(reading: &str, downstep: u8) -> PitchPattern {
    if downstep == 0 {
        return PitchPattern::Heiban;
    }
    if downstep == 1 {
        return PitchPattern::Atamadaka;
    }
    let morae = mora_count(reading);
    if morae > 0 && usize::from(downstep) >= morae {
        PitchPattern::Odaka
    } else {
        PitchPattern::Nakadaka
    }
}

/// Returns `(mora, is_high, drops_after)` for rendering a subtle pitch contour line.
pub fn pitch_mora_levels(reading: &str, downstep: u8) -> Vec<(String, bool, bool)> {
    let morae = split_morae(reading);
    let n = morae.len();
    morae
        .into_iter()
        .enumerate()
        .map(|(i, m)| {
            let pos = i + 1;
            let is_high = match downstep {
                0 => pos >= 2,
                1 => pos == 1,
                d => pos >= 2 && pos <= usize::from(d),
            };
            let drops_after = downstep > 0 && pos == usize::from(downstep) && pos <= n;
            (m, is_high, drops_after)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_all_four_japanese_pitch_patterns() {
        assert_eq!(mora_count("きょう"), 2);
        assert_eq!(mora_count("にほん"), 3);
        assert_eq!(classify_pitch("さくら", 0), PitchPattern::Heiban);
        assert_eq!(classify_pitch("いのち", 1), PitchPattern::Atamadaka);
        assert_eq!(classify_pitch("たべる", 2), PitchPattern::Nakadaka);
        assert_eq!(classify_pitch("おとこ", 3), PitchPattern::Odaka);
    }

    #[test]
    fn mora_levels_match_standard_tokyo_pitch_rules() {
        let heiban = pitch_mora_levels("さくら", 0);
        assert_eq!(
            heiban.iter().map(|(_, h, d)| (*h, *d)).collect::<Vec<_>>(),
            vec![(false, false), (true, false), (true, false)]
        );
        let atamadaka = pitch_mora_levels("いのち", 1);
        assert_eq!(
            atamadaka.iter().map(|(_, h, d)| (*h, *d)).collect::<Vec<_>>(),
            vec![(true, true), (false, false), (false, false)]
        );
        let nakadaka = pitch_mora_levels("たべる", 2);
        assert_eq!(
            nakadaka.iter().map(|(_, h, d)| (*h, *d)).collect::<Vec<_>>(),
            vec![(false, false), (true, true), (false, false)]
        );
    }
}
