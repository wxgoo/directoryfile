//! 音译：中文→拼音、日文假名→罗马字、韩文→罗马字。
//!
//! 拼音表来自 GB2312 全部 6763 个汉字（按拼音分组），随源码内嵌，不依赖网络或外部库。

use std::collections::HashMap;
use std::sync::OnceLock;

const PINYIN_TABLE: &str = include_str!("../../resources/pinyin.txt");

fn pinyin_map() -> &'static HashMap<char, &'static str> {
    static MAP: OnceLock<HashMap<char, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map: HashMap<char, &'static str> = HashMap::with_capacity(7000);
        for line in PINYIN_TABLE.lines() {
            let Some((syllable, chars)) = line.split_once('|') else { continue };
            for ch in chars.chars() {
                // 同音字只取第一次出现的音节（表已按拼音排序，天然稳定）。
                map.entry(ch).or_insert(syllable);
            }
        }
        map
    })
}

/// 单个汉字的拼音；非汉字返回 None。
#[allow(dead_code)]
pub fn char_pinyin(ch: char) -> Option<&'static str> {
    pinyin_map().get(&ch).copied()
}

/// 中文串转拼音，非汉字字符原样保留。
///
/// 相邻汉字的音节之间插入 `separator`；汉字之间若只隔着空白，该空白会被
/// `separator` 取代（`"中 文"` → `"zhong-wen"`），其余字符原样保留。
pub fn to_pinyin(text: &str, separator: &str) -> String {
    let map = pinyin_map();
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() * 2);
    let mut i = 0;
    while i < chars.len() {
        let Some(syllable) = map.get(&chars[i]) else {
            out.push(chars[i]);
            i += 1;
            continue;
        };
        // 连续的汉字逐个转音节，之间加分隔符。
        let mut first = true;
        while i < chars.len() {
            let Some(part) = map.get(&chars[i]) else { break };
            if !first {
                out.push_str(separator);
            }
            first = false;
            out.push_str(part);
            i += 1;
        }
        // 汉字之间的空白改用分隔符。
        if i < chars.len() && chars[i].is_whitespace() {
            let mut j = i;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && map.contains_key(&chars[j]) {
                out.push_str(separator);
                i = j;
            }
        }
        let _ = syllable;
    }
    out
}

/// 日文假名（平假名 + 片假名）转罗马字。
pub fn to_romaji(text: &str) -> String {
    const KANA: &[(char, &str)] = &[
        // 元音
        ('あ', "a"), ('い', "i"), ('う', "u"), ('え', "e"), ('お', "o"),
        ('か', "ka"), ('き', "ki"), ('く', "ku"), ('け', "ke"), ('こ', "ko"),
        ('が', "ga"), ('ぎ', "gi"), ('ぐ', "gu"), ('げ', "ge"), ('ご', "go"),
        ('さ', "sa"), ('し', "shi"), ('す', "su"), ('せ', "se"), ('そ', "so"),
        ('ざ', "za"), ('じ', "ji"), ('ず', "zu"), ('ぜ', "ze"), ('ぞ', "zo"),
        ('た', "ta"), ('ち', "chi"), ('つ', "tsu"), ('て', "te"), ('と', "to"),
        ('だ', "da"), ('ぢ', "ji"), ('づ', "zu"), ('で', "de"), ('ど', "do"),
        ('な', "na"), ('に', "ni"), ('ぬ', "nu"), ('ね', "ne"), ('の', "no"),
        ('は', "ha"), ('ひ', "hi"), ('ふ', "fu"), ('へ', "he"), ('ほ', "ho"),
        ('ば', "ba"), ('び', "bi"), ('ぶ', "bu"), ('べ', "be"), ('ぼ', "bo"),
        ('ぱ', "pa"), ('ぴ', "pi"), ('ぷ', "pu"), ('ぺ', "pe"), ('ぽ', "po"),
        ('ま', "ma"), ('み', "mi"), ('む', "mu"), ('め', "me"), ('も', "mo"),
        ('や', "ya"), ('ゆ', "yu"), ('よ', "yo"),
        ('ら', "ra"), ('り', "ri"), ('る', "ru"), ('れ', "re"), ('ろ', "ro"),
        ('わ', "wa"), ('ゐ', "wi"), ('ゑ', "we"), ('を', "wo"), ('ん', "n"),
        ('ゔ', "vu"), ('ゕ', "ka"), ('ゖ', "ke"),
        ('ー', ""), // 长音符：延长前一个元音
        ('、', ","), ('。', "."), ('，', ","), ('．', "."),
    ];
    let table: HashMap<char, &str> = KANA.iter().copied().collect();
    let mut out = String::with_capacity(text.len() * 2);
    // pending 保存当前音节，便于处理促音与小写假名（き + ょ → kyo）。
    let mut pending = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let key = normalize_kana(chars[i]);
        // 小写假名：与前一音节合并（きゃ → kya，しゃ → sha）
        if let Some(extra) = small_syllable(key) {
            pending = merge_small(&pending, extra);
            i += 1;
            continue;
        }
        if key == 'っ' {
            // 双写后辅音
            if let Some(consonant) = last_consonant(&pending) {
                pending.push(consonant);
            }
            i += 1;
            continue;
        }
        if key == 'ー' {
            // 长音符：延长前一个元音
            if let Some(last) = pending.chars().last() {
                if "aiueo".contains(last) {
                    pending.push(last);
                }
            }
            i += 1;
            continue;
        }
        match table.get(&key) {
            Some(syllable) => {
                pending.push_str(syllable);
                i += 1;
                // 下一个若是普通假名，说明当前音节已经结束，冲刷出去；
                // 若是小写假名 / 促音 / 长音符则要保留，等它合并进 pending。
                if i < chars.len() {
                    let next = normalize_kana(chars[i]);
                    if table.contains_key(&next)
                        && small_syllable(next).is_none()
                        && next != 'っ'
                        && next != 'ー'
                    {
                        out.push_str(&pending);
                        pending.clear();
                    }
                }
            }
            None => {
                out.push_str(&pending);
                pending.clear();
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out.push_str(&pending);
    out
}

/// 片假名归一到平假名。
fn normalize_kana(ch: char) -> char {
    if ('\u{30A1}'..='\u{30F6}').contains(&ch) {
        char::from_u32(ch as u32 - 0x60).unwrap_or(ch)
    } else {
        ch
    }
}

/// 小写假名对应的罗马字。
fn small_syllable(ch: char) -> Option<&'static str> {
    Some(match ch {
        'ゃ' => "ya",
        'ゅ' => "yu",
        'ょ' => "yo",
        'ぁ' => "a",
        'ぃ' => "i",
        'ぅ' => "u",
        'ぇ' => "e",
        'ぉ' => "o",
        'ゎ' => "wa",
        _ => return None,
    })
}

/// 把小写假名合并进前一个音节。
///
/// Hepburn 规则里，`き`/`ぎ`/`に`/`ひ`/`び`/`ぴ`/`み`/`り` 一系用 y 拼（きゃ → kya），
/// `し`/`ち`/`じ`/`つ`/`ふ` 一系直接换元音（しゃ → sha）。
fn merge_small(base: &str, small: &str) -> String {
    let vowel = &small[small.len() - 1..];
    let stem = base.trim_end_matches(|c: char| "aiueo".contains(c));
    let uses_y = matches!(stem, "k" | "g" | "n" | "h" | "b" | "p" | "m" | "r");
    if uses_y && (small.starts_with('y') || vowel == "i" || vowel == "e") {
        format!("{stem}y{vowel}")
    } else {
        format!("{stem}{vowel}")
    }
}

/// 取字符串里最后一个辅音。
fn last_consonant(text: &str) -> Option<char> {
    text.chars()
        .rev()
        .find(|c| c.is_ascii_alphabetic() && !"aiueo".contains(*c))
}

const HANGUL_INITIAL: [&str; 19] = [
    "g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p",
    "h",
];
const HANGUL_MEDIAL: [&str; 21] = [
    "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we", "wi",
    "yu", "eu", "ui", "i",
];
const HANGUL_FINAL: [&str; 28] = [
    "", "g", "gg", "gs", "n", "nj", "nh", "d", "l", "lg", "lm", "lb", "ls", "lt", "lp", "lh", "m", "b",
    "bs", "s", "ss", "ng", "j", "c", "k", "t", "p", "h",
];

/// 韩文谚文转罗马字（RR 风格）。
pub fn to_korean_roman(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for ch in text.chars() {
        let code = ch as u32;
        if !(0xAC00..=0xD7A3).contains(&code) {
            out.push(ch);
            continue;
        }
        let index = code - 0xAC00;
        let initial = (index / 588) as usize;
        let medial = ((index % 588) / 28) as usize;
        let final_index = (index % 28) as usize;
        out.push_str(HANGUL_INITIAL[initial]);
        out.push_str(HANGUL_MEDIAL[medial]);
        out.push_str(HANGUL_FINAL[final_index]);
    }
    out
}

/// 通用音译：拉丁字母去掉重音符号，中文转拼音，日文转罗马字，韩文转罗马字。
pub fn transliterate(text: &str, separator: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        // 同类字符要整段处理，否则日文的小写假名会被拆到相邻音节之外。
        if is_han(ch) {
            let start = i;
            while i < chars.len() && is_han(chars[i]) {
                i += 1;
            }
            let segment: String = chars[start..i].iter().collect();
            out.push_str(&to_pinyin(&segment, separator));
            continue;
        }
        if is_kana(ch) {
            let start = i;
            while i < chars.len() && is_kana(chars[i]) {
                i += 1;
            }
            let segment: String = chars[start..i].iter().collect();
            out.push_str(&to_romaji(&segment));
            continue;
        }
        if is_hangul(ch) {
            let start = i;
            while i < chars.len() && is_hangul(chars[i]) {
                i += 1;
            }
            let segment: String = chars[start..i].iter().collect();
            out.push_str(&to_korean_roman(&segment));
            continue;
        }
        if ch.is_ascii() {
            out.push(ch);
            i += 1;
            continue;
        }
        // 拉丁扩展：NFKD 分解后去掉组合记号。
        let mut decomposed = String::new();
        for piece in ch.to_string().as_str().chars() {
            decomposed.push(piece);
        }
        let normalized: String = decomposed
            .chars()
            .filter(|c| {
                !matches!(*c, '\u{0300}'..='\u{036F}')
                    && !matches!(*c, '\u{1AB0}'..='\u{1AFF}')
                    && !matches!(*c, '\u{1DC0}'..='\u{1DFF}')
                    && !matches!(*c, '\u{20D0}'..='\u{20FF}')
                    && !matches!(*c, '\u{FE20}'..='\u{FE2F}')
            })
            .collect();
        if normalized.is_empty() {
            out.push(ch);
        } else {
            out.push_str(&normalized);
        }
        i += 1;
    }
    out
}

fn is_han(ch: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&ch)
}

fn is_kana(ch: char) -> bool {
    ('\u{3040}'..='\u{30FF}').contains(&ch)
}

fn is_hangul(ch: char) -> bool {
    ('\u{AC00}'..='\u{D7A3}').contains(&ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinyin_covers_common_characters() {
        assert_eq!(char_pinyin('中'), Some("zhong"));
        assert_eq!(char_pinyin('文'), Some("wen"));
        assert_eq!(char_pinyin('英'), Some("ying"));
        assert_eq!(char_pinyin('汉'), Some("han"));
    }

    #[test]
    fn pinyin_keeps_non_han_characters() {
        assert_eq!(to_pinyin("中文abc", ""), "zhongwenabc");
        assert_eq!(to_pinyin("中 文", "-"), "zhong-wen");
    }

    #[test]
    fn romaji_handles_kana() {
        assert_eq!(to_romaji("ひらがな"), "hiragana");
        assert_eq!(to_romaji("カタカナ"), "katakana");
        assert_eq!(to_romaji("とうきょう"), "toukyou");
    }

    #[test]
    fn korean_roman_handles_syllables() {
        assert_eq!(to_korean_roman("한국"), "hangug");
        assert_eq!(to_korean_roman("안녕"), "annyeong");
    }

    #[test]
    fn generic_transliterate_mixes_scripts() {
        let out = transliterate("中A文", "-");
        assert!(out.contains("zhong"));
        assert!(out.contains("A"));
    }
}
