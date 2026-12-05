//! 通用音频标签读写（类 Mp3tag）：列出文件的全部字段、修改、删除、新增。
//! 支持 mp3 / wav（ID3v2 与 ID3v1）、m4a / m4b（MP4 ilst）、flac（Vorbis 评论）。
//! OGG 可以读取，但 OGG 页面重写涉及 CRC/分页，写入会给出明确提示而不是冒险改坏文件。
//! 读取失败返回空列表，写入失败逐条返回错误；与项目里其他元数据功能一样「尽力而为、不中断批次」。

use crate::audio_support::{
    atom_range, audio_supported, decode_latin1_fixed, find_atom, flac_vorbis_block,
    id3_v1_tail, id3v2_frames, syncsafe, syncsafe_bytes,
};
use std::path::Path;

/// 一个可见字段：name 为规范化后的字段名（title / artist / TXXX:xxx / ----:mean:name …）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioTag {
    pub name: String,
    pub value: String,
}

const MAX_AUDIO_BYTES: u64 = 512 * 1024 * 1024;

// ---------- 字段名规范化 ----------

/// 把各格式字段名映射成统一名称；未识别的 ID3 帧保留大写四字符，自定义字段保留原样。
pub fn canon(name: &str) -> String {
    let n = name.trim().trim_start_matches('©').to_ascii_lowercase().replace(' ', "_");
    let n = n.trim_matches('_');
    let mapped = match n {
        "tit2" | "nam" => "title",
        "tpe1" | "art" => "artist",
        "talb" | "alb" => "album",
        "tpe2" | "aart" | "albumartist" => "album_artist",
        "tcon" | "gen" | "genre" => "genre",
        "tyer" | "tdrc" | "tdat" | "day" | "year" | "date" => "year",
        "trck" | "trkn" | "tracknumber" | "track" => "track",
        "tpos" | "disk" | "discnumber" | "disc" => "disc",
        "tcom" | "wrt" | "composer" => "composer",
        "comm" | "cmt" | "comment" => "comment",
        "tcop" | "cpy" | "copyright" => "copyright",
        "tenc" | "too" | "encoder" => "encoder",
        "tbpm" | "tmpo" | "bpm" => "bpm",
        "text" | "lyr" | "lyricist" => "lyricist",
        "tpe3" | "conductor" => "conductor",
        "tpub" | "publisher" => "publisher",
        "tsrc" | "isrc" => "isrc",
        "tlan" | "language" => "language",
        "uslt" | "lyrics" => "lyrics",
        _ => "",
    };
    if !mapped.is_empty() {
        return mapped.to_string();
    }
    if n.len() == 4 && n.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return n.to_ascii_uppercase();
    }
    n.to_string()
}

fn same_field(a: &str, b: &str) -> bool {
    canon(a) == canon(b)
}

/// 同名多值合并成一项，用分号连接（Mp3tag 的多值习惯），避免界面里出现重复行。
fn merge_tags(tags: Vec<AudioTag>) -> Vec<AudioTag> {
    let mut out: Vec<AudioTag> = vec![];
    for tag in tags {
        if let Some(existing) = out.iter_mut().find(|t| canon(&t.name) == canon(&tag.name)) {
            if !tag.value.is_empty() && !existing.value.split(';').any(|v| v.trim() == tag.value) {
                existing.value.push_str("; ");
                existing.value.push_str(&tag.value);
            }
        } else {
            out.push(tag);
        }
    }
    out
}

// ---------- 读取 ----------

/// 读取文件的全部可见标签；不支持的格式 / 解析失败返回空列表或明确错误。
pub fn read_tags(path: &Path, ext: &str) -> Result<Vec<AudioTag>, String> {
    let ext = ext.to_ascii_lowercase();
    if !audio_supported(&ext) {
        return Err(format!("暂不支持的音频格式：{ext}"));
    }
    let len = std::fs::metadata(path).map_err(|e| format!("读取文件失败：{e}"))?.len();
    if len > MAX_AUDIO_BYTES {
        return Err("文件超过 512MB，暂不支持标签编辑".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("读取文件失败：{e}"))?;
    let tags = match ext.as_str() {
        ".mp3" => {
            let mut tags = read_id3v2(&bytes);
            // 同时存在 ID3v2 与 ID3v1 时，以 v2 为准；v2 没写的年份/流派等仍从 v1 补。
            tags.extend(read_id3v1(&bytes));
            tags
        }
        ".wav" => read_wav(&bytes),
        ".m4a" | ".m4b" => read_mp4(&bytes),
        ".flac" => flac_vorbis_block(&bytes).map(|b| read_vorbis(&b.0)).unwrap_or_default(),
        ".ogg" | ".oga" => read_ogg(&bytes),
        _ => vec![],
    };
    Ok(merge_tags(tags))
}

fn read_id3v2(bytes: &[u8]) -> Vec<AudioTag> {
    if bytes.len() < 10 || &bytes[0..3] != b"ID3" {
        return vec![];
    }
    let ver = bytes[3];
    let flags = bytes[5];
    let total = syncsafe(&bytes[6..10]).unwrap_or(0) as usize;
    let end = 10usize.saturating_add(total).min(bytes.len());
    let mut pos = 10usize;
    if flags & 0x40 != 0 {
        let ext = if ver >= 4 {
            syncsafe(bytes.get(pos..pos + 4).unwrap_or(&[])).unwrap_or(0) as usize
        } else {
            u32::from_be_bytes(bytes.get(pos..pos + 4).unwrap_or(&[0; 4]).try_into().unwrap_or([0; 4])) as usize + 4
        };
        pos += ext.max(4);
    }
    let mut tags = vec![];
    for (fs, fe, id) in id3v2_frames(bytes, pos, end, ver) {
        let key = String::from_utf8_lossy(&id).into_owned();
        let payload = &bytes[fs + 10..fe];
        if let Some(tag) = decode_id3_frame(&key, payload) {
            tags.push(tag);
        }
    }
    tags
}

fn decode_id3_frame(key: &str, payload: &[u8]) -> Option<AudioTag> {
    if payload.is_empty() {
        return None;
    }
    if key == "APIC" || key == "PIC" {
        return Some(AudioTag {
            name: "cover".into(),
            value: format!("(内嵌图片，{} 字节)", payload.len()),
        });
    }
    let name = match key {
        "TXXX" | "WXXX" => {
            let (_, desc, _) = split_id3_desc_value(payload, false);
            if desc.is_empty() { key.to_string() } else { format!("{key}:{desc}") }
        }
        _ => canon(key),
    };
    let value = match key {
        "TXXX" | "WXXX" => split_id3_desc_value(payload, false).2,
        "COMM" | "USLT" => split_id3_desc_value(payload, true).2,
        _ if key.starts_with('T') => crate::audio_support::decode_id3_text(payload).unwrap_or_default(),
        _ if key.starts_with('W') => decode_latin1_fixed(payload),
        _ => format!("(二进制数据，{} 字节)", payload.len()),
    };
    if name.is_empty() || value.is_empty() {
        return None;
    }
    Some(AudioTag { name, value })
}

/// 取编码字节、描述符与值（TXXX / WXXX / COMM / USLT 结构）。
/// COMM / USLT 在编码字节后还有 3 字节语言码，读取时跳过。
fn split_id3_desc_value(payload: &[u8], skip_lang: bool) -> (u8, String, String) {
    let enc = payload[0];
    let mut rest = &payload[1..];
    if skip_lang && rest.len() >= 3 { rest = &rest[3..]; }
    let (desc, rest) = take_id3_string(rest, enc);
    let value = if enc == 1 || enc == 2 {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| {
            if enc == 1 { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }
        }).collect();
        String::from_utf16_lossy(&units).trim_end_matches('\0').trim().to_string()
    } else {
        String::from_utf8_lossy(rest).trim_end_matches('\0').trim().to_string()
    };
    (enc, desc, value)
}

fn take_id3_string(data: &[u8], enc: u8) -> (String, &[u8]) {
    if enc == 1 || enc == 2 {
        let mut i = 0usize;
        while i + 1 < data.len() {
            if data[i] == 0 && data[i + 1] == 0 {
                let units: Vec<u16> = data[..i].chunks_exact(2).map(|c| {
                    if enc == 1 { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }
                }).collect();
                return (String::from_utf16_lossy(&units), &data[i + 2..]);
            }
            i += 2;
        }
        let units: Vec<u16> = data.chunks_exact(2).map(|c| {
            if enc == 1 { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }
        }).collect();
        (String::from_utf16_lossy(&units), &[])
    } else {
        match data.iter().position(|b| *b == 0) {
            Some(i) => (String::from_utf8_lossy(&data[..i]).into_owned(), &data[i + 1..]),
            None => (String::from_utf8_lossy(data).into_owned(), &[]),
        }
    }
}

const ID3V1_GENRES: [&str; 84] = [
    "Blues", "Classic Rock", "Country", "Dance", "Disco", "Funk", "Grunge", "Hip-Hop",
    "Jazz", "Metal", "New Age", "Oldies", "Other", "Pop", "R&B", "Rap", "Reggae", "Rock",
    "Techno", "Industrial", "Alternative", "Ska", "Death Metal", "Pranks", "Soundtrack",
    "Euro-Techno", "Ambient", "Trip-Hop", "Vocal", "Jazz+Funk", "Fusion", "Trance", "Classical",
    "Instrumental", "Acid", "House", "Game", "Sound Clip", "Gospel", "Noise", "Alternative Rock",
    "Bass", "Soul", "Punk", "Space", "Meditative", "Instrumental Pop", "Instrumental Rock", "Ethnic",
    "Gothic", "Darkwave", "Techno-Industrial", "Electronic", "Pop-Folk", "Eurodance", "Dream",
    "Southern Rock", "Comedy", "Cult", "Gangsta", "Top 40", "Christian Rap", "Pop/Funk", "Jungle",
    "Native American", "Cabaret", "New Wave", "Psychedelic", "Rave", "Showtunes", "Trailer", "Lo-Fi",
    "Tribal", "Acid Punk", "Acid Jazz", "Polka", "Retro", "Musical", "Rock & Roll", "Hard Rock",
    "Folk", "Folk-Rock", "National Folk", "Swing",
];

fn read_id3v1(bytes: &[u8]) -> Vec<AudioTag> {
    let Some(at) = id3_v1_tail(bytes) else { return vec![] };
    let mut tags = vec![];
    let mut push = |name: &str, raw: &[u8]| {
        let value = decode_latin1_fixed(raw);
        if !value.is_empty() {
            tags.push(AudioTag { name: name.to_string(), value });
        }
    };
    push("title", &bytes[at + 3..at + 33]);
    push("artist", &bytes[at + 33..at + 63]);
    push("album", &bytes[at + 63..at + 93]);
    push("year", &bytes[at + 93..at + 97]);
    // ID3v1.1：注释最后两字节为 0 时，字节 125 是音轨号。
    let comment_end = if bytes[at + 124] == 0 && bytes[at + 125] != 0 { at + 125 } else { at + 127 };
    push("comment", &bytes[at + 97..comment_end]);
    if bytes[at + 124] == 0 && bytes[at + 125] != 0 {
        // ID3v1.1 音轨号是「数值字节」，不是 ASCII 数字，也不是文本；
        // 直接转成十进制数字串，避免出现 Í / Ã / 控制符等垃圾。
        let track = bytes[at + 125];
        tags.push(AudioTag { name: "track".into(), value: track.to_string() });
    }
    let genre = bytes[at + 127] as usize;
    if genre < ID3V1_GENRES.len() {
        tags.push(AudioTag { name: "genre".into(), value: ID3V1_GENRES[genre].to_string() });
    }
    tags
}

fn read_wav(bytes: &[u8]) -> Vec<AudioTag> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return vec![];
    }
    let mut cursor = 12usize;
    while cursor + 8 <= bytes.len() {
        let id = &bytes[cursor..cursor + 4];
        let size = u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().unwrap_or([0; 4])) as usize;
        let start = cursor + 8;
        if start + size > bytes.len() { break; }
        if (id == b"id3 " || id == b"ID3 ") && size >= 10 && &bytes[start..start + 3] == b"ID3" {
            return read_id3v2(&bytes[start..start + size]);
        }
        cursor += 8 + size + (size & 1);
    }
    vec![]
}

fn read_mp4(bytes: &[u8]) -> Vec<AudioTag> {
    let Some(moov) = find_atom(bytes, 0, bytes.len(), b"moov") else { return vec![] };
    let Some(udta) = find_atom(bytes, moov.0, moov.1, b"udta") else { return vec![] };
    let Some(meta) = find_atom(bytes, udta.0, udta.1, b"meta") else { return vec![] };
    let Some(ilst) = find_atom(bytes, meta.0 + 4, meta.1, b"ilst") else { return vec![] };
    let mut tags = vec![];
    let mut cursor = ilst.0;
    while cursor + 8 <= ilst.1 {
        let Some((item_start, item_end)) = atom_range(bytes, cursor, ilst.1) else { break };
        let kind = &bytes[cursor + 4..cursor + 8];
        if kind == b"----" {
            let mean = find_atom(bytes, item_start, item_end, b"mean")
                .map(|r| String::from_utf8_lossy(&bytes[r.0 + 4..r.1]).into_owned()).unwrap_or_default();
            let name = find_atom(bytes, item_start, item_end, b"name")
                .map(|r| String::from_utf8_lossy(&bytes[r.0 + 4..r.1]).into_owned()).unwrap_or_default();
            let value = find_atom(bytes, item_start, item_end, b"data")
                .map(|r| decode_mp4_data(bytes, r, kind)).unwrap_or_default();
            if !value.is_empty() {
                tags.push(AudioTag { name: format!("----:{mean}:{name}"), value });
            }
        } else if kind == b"covr" {
            tags.push(AudioTag {
                name: "cover".into(),
                value: format!("(内嵌图片，{} 字节)", item_end - item_start),
            });
        } else if let Some(data) = find_atom(bytes, item_start, item_end, b"data") {
            let value = decode_mp4_data(bytes, data, kind);
            if !value.is_empty() {
                tags.push(AudioTag { name: mp4_canon(kind), value });
            }
        }
        cursor = item_end;
    }
    tags
}

/// MP4 原子名前缀 0xA9 不是 UTF-8 的 ©，需要先按字节映射，否则会和界面字段名对不上。
fn mp4_canon(kind: &[u8]) -> String {
    let name = match kind {
        b"\xa9nam" => "title", b"\xa9ART" => "artist", b"\xa9alb" => "album",
        b"aART" => "album_artist", b"\xa9gen" => "genre", b"\xa9day" => "year",
        b"trkn" => "track", b"disk" => "disc", b"\xa9wrt" => "composer",
        b"\xa9cmt" => "comment", b"\xa9cpy" => "copyright", b"\xa9too" => "encoder",
        b"tmpo" => "bpm", b"\xa9lyr" => "lyricist",
        _ => return canon(&String::from_utf8_lossy(kind)),
    };
    name.to_string()
}

fn decode_mp4_data(bytes: &[u8], data: (usize, usize), kind: &[u8]) -> String {
    if data.0 + 8 > data.1 { return String::new(); }
    let payload = &bytes[data.0 + 8..data.1];
    match kind {
        b"trkn" | b"disk" if payload.len() >= 6 => {
            let n = u16::from_be_bytes([payload[2], payload[3]]);
            let total = u16::from_be_bytes([payload[4], payload[5]]);
            if total > 0 { format!("{n}/{total}") } else { n.to_string() }
        }
        b"tmpo" if payload.len() >= 2 => u16::from_be_bytes([payload[0], payload[1]]).to_string(),
        _ => String::from_utf8_lossy(payload).trim_end_matches('\0').trim().to_string(),
    }
}

/// Vorbis 评论块：vendor_len(4) + vendor + count(4) + [len(4)+KEY=VALUE]…
fn read_vorbis(payload: &[u8]) -> Vec<AudioTag> {
    if payload.len() < 8 { return vec![]; }
    let vendor_len = u32::from_le_bytes(payload[0..4].try_into().unwrap_or([0; 4])) as usize;
    let mut cursor = 4usize.saturating_add(vendor_len);
    if cursor + 4 > payload.len() { return vec![]; }
    let count = u32::from_le_bytes(payload[cursor..cursor + 4].try_into().unwrap_or([0; 4])) as usize;
    cursor += 4;
    let mut tags = vec![];
    for _ in 0..count.min(4096) {
        if cursor + 4 > payload.len() { break; }
        let len = u32::from_le_bytes(payload[cursor..cursor + 4].try_into().unwrap_or([0; 4])) as usize;
        cursor += 4;
        if cursor + len > payload.len() { break; }
        let entry = String::from_utf8_lossy(&payload[cursor..cursor + len]).into_owned();
        cursor += len;
        if let Some((key, value)) = entry.split_once('=') {
            if !key.is_empty() && !value.is_empty() {
                if key.eq_ignore_ascii_case("METADATA_BLOCK_PICTURE") {
                    tags.push(AudioTag { name: "cover".into(), value: "(内嵌图片)".into() });
                } else {
                    tags.push(AudioTag { name: canon(key), value: value.to_string() });
                }
            }
        }
    }
    tags
}

fn read_ogg(bytes: &[u8]) -> Vec<AudioTag> {
    let idx = bytes.windows(7).position(|w| w == b"\x03vorbis");
    match idx {
        Some(i) => {
            let payload = &bytes[i + 7..];
            let parsed = read_vorbis(payload);
            if parsed.is_empty() { read_vorbis(&bytes[i..]) } else { parsed }
        }
        None => vec![],
    }
}

// ---------- 写入 ----------

/// 对单个文件应用字段修改：sets 为要写入的 (字段, 值)，deletes 为要删除的字段。
/// 返回实际触碰的字段数；字段本来不存在时新增，值为空时按删除处理。
pub fn apply_tags(path: &Path, ext: &str, sets: &[(String, String)], deletes: &[String]) -> Result<usize, String> {
    let ext = ext.to_ascii_lowercase();
    if !audio_supported(&ext) {
        return Err(format!("暂不支持的音频格式：{ext}"));
    }
    if ext == ".ogg" || ext == ".oga" {
        return Err("OGG 标签可读取，但直接改写可能破坏音频分页；请用「剥离音频标签」功能处理".into());
    }
    let len = std::fs::metadata(path).map_err(|e| format!("读取文件失败：{e}"))?.len();
    if len > MAX_AUDIO_BYTES {
        return Err("文件超过 512MB，暂不支持标签编辑".into());
    }
    let mut bytes = std::fs::read(path).map_err(|e| format!("读取文件失败：{e}"))?;
    let sets: Vec<(String, String)> = sets.iter()
        .map(|(k, v)| (canon(k), v.trim().to_string()))
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect();
    let deletes: Vec<String> = deletes.iter().map(|k| canon(k)).filter(|k| !k.is_empty()).collect();
    let touched = match ext.as_str() {
        ".mp3" => {
            let mut n = 0usize;
            if let Some((tag, tag_end, count)) = edit_id3v2(&bytes, &sets, &deletes, 0) {
                let mut rebuilt = tag;
                rebuilt.extend_from_slice(&bytes[tag_end..]);
                bytes = rebuilt;
                n += count;
            }
            n += edit_id3v1(&mut bytes, &sets, &deletes);
            n
        }
        ".wav" => edit_wav(&mut bytes, &sets, &deletes)?,
        ".m4a" | ".m4b" => edit_mp4(&mut bytes, &sets, &deletes)?,
        ".flac" => edit_flac(&mut bytes, &sets, &deletes)?,
        _ => 0,
    };
    if touched > 0 {
        std::fs::write(path, &bytes).map_err(|e| format!("写回文件失败：{e}"))?;
    }
    Ok(touched)
}

/// 编辑 ID3v2 标签：返回 (新标签字节, 旧标签结束位置, 触碰数)；没有标签且没有新增字段时返回 None。
fn edit_id3v2(bytes: &[u8], sets: &[(String, String)], deletes: &[String], wav_offset: usize) -> Option<(Vec<u8>, usize, usize)> {
    let at = if bytes.len() >= 10 + wav_offset && &bytes[wav_offset..wav_offset + 3] == b"ID3" { wav_offset } else { usize::MAX };
    let mut touched = 0usize;
    let mut body = vec![];
    let (ver, end, frames) = if at != usize::MAX {
        let ver = bytes[at + 3];
        let total = syncsafe(&bytes[at + 6..at + 10]).unwrap_or(0) as usize;
        let end = (at + 10 + total).min(bytes.len());
        let mut pos = at + 10;
        if bytes[at + 5] & 0x40 != 0 {
            let ext = if ver >= 4 {
                syncsafe(bytes.get(pos..pos + 4).unwrap_or(&[])).unwrap_or(0) as usize
            } else {
                u32::from_be_bytes(bytes.get(pos..pos + 4).unwrap_or(&[0; 4]).try_into().unwrap_or([0; 4])) as usize + 4
            };
            pos += ext.max(4);
        }
        (ver, end, id3v2_frames(bytes, pos, end, ver))
    } else {
        (3, 0, vec![])
    };
    let mut handled: Vec<String> = vec![];
    for (fs, fe, id) in frames {
        let key = String::from_utf8_lossy(&id).into_owned();
        let payload = &bytes[fs + 10..fe];
        let field = match key.as_str() {
            "TXXX" | "WXXX" => {
                let (_, desc, _) = split_id3_desc_value(payload, false);
                if desc.is_empty() { canon(&key) } else { format!("{}:{desc}", canon(&key)) }
            }
            _ => canon(&key),
        };
        if deletes.iter().any(|d| same_field(d, &field)) {
            touched += 1;
            continue;
        }
        if let Some((_, value)) = sets.iter().find(|(k, _)| same_field(k, &field)) {
            if handled.iter().any(|h| h == &field) { continue; }
            if let Some(frame) = make_id3_frame(&id, ver, value, payload) {
                body.extend_from_slice(&frame);
            }
            handled.push(field);
            touched += 1;
            continue;
        }
        body.extend_from_slice(&bytes[fs..fe]);
    }
    for (name, value) in sets {
        if handled.iter().any(|h| same_field(h, name)) { continue; }
        if let Some(frame) = make_new_id3_frame(name, ver, value) {
            body.extend_from_slice(&frame);
            handled.push(name.clone());
            touched += 1;
        }
    }
    if touched == 0 { return None; }
    let mut tag = b"ID3".to_vec();
    tag.push(ver);
    tag.push(0);
    tag.push(0);
    tag.extend_from_slice(&syncsafe_bytes(body.len() as u32));
    tag.extend_from_slice(&body);
    Some((tag, end, touched))
}

/// 常用字段名 -> ID3v2 帧 ID；不存在时返回 None（未知字段可由 TXXX 承载，见下方自定义分支）。
fn id3_id_for(name: &str) -> Option<[u8; 4]> {
    let n = canon(name);
    let id = match n.as_str() {
        "title" => b"TIT2", "artist" => b"TPE1", "album" => b"TALB", "album_artist" => b"TPE2",
        "genre" => b"TCON", "year" => b"TYER", "track" => b"TRCK", "disc" => b"TPOS",
        "composer" => b"TCOM", "comment" => b"COMM", "copyright" => b"TCOP", "encoder" => b"TENC",
        "bpm" => b"TBPM", "lyricist" => b"TEXT", "conductor" => b"TPE3", "publisher" => b"TPUB",
        "isrc" => b"TSRC", "language" => b"TLAN", "lyrics" => b"USLT",
        _ => return None,
    };
    Some(*id)
}

/// 新增字段：常见字段用标准帧，其他名称写进 TXXX（ID3 自定义文本帧）。
fn make_new_id3_frame(name: &str, ver: u8, value: &str) -> Option<Vec<u8>> {
    if let Some(id) = id3_id_for(name) {
        return make_id3_frame(&id, ver, value, &[]);
    }
    let (desc, raw_id) = match name.split_once(':') {
        Some((head, desc)) if head.len() == 4 && head.bytes().all(|b| b.is_ascii_alphanumeric()) =>
            (desc.to_string(), Some(head.to_ascii_uppercase())),
        _ => (name.to_string(), None),
    };
    let id = raw_id.unwrap_or_else(|| "TXXX".to_string());
    let id_bytes: [u8; 4] = id.as_bytes().try_into().ok()?;
    let mut payload = vec![3u8];
    payload.extend_from_slice(desc.as_bytes());
    payload.push(0);
    payload.extend_from_slice(value.as_bytes());
    let size = if ver >= 4 { syncsafe_bytes(payload.len() as u32).to_vec() } else { (payload.len() as u32).to_be_bytes().to_vec() };
    let mut frame = id_bytes.to_vec();
    frame.extend_from_slice(&size);
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&payload);
    Some(frame)
}

fn make_id3_frame(id: &[u8; 4], ver: u8, value: &str, old_payload: &[u8]) -> Option<Vec<u8>> {
    let mut payload = vec![3u8]; // UTF-8
    match id.as_slice() {
        b"COMM" => {
            let lang = old_payload.get(1..4).unwrap_or(&[b'e', b'n', b'g']);
            payload.extend_from_slice(lang);
            payload.push(0); // 空描述符
        }
        b"USLT" => {
            let lang = old_payload.get(1..4).unwrap_or(&[b'e', b'n', b'g']);
            payload.extend_from_slice(lang);
            payload.push(0);
        }
        _ => {}
    }
    payload.extend_from_slice(value.as_bytes());
    let size = if ver >= 4 { syncsafe_bytes(payload.len() as u32).to_vec() } else { (payload.len() as u32).to_be_bytes().to_vec() };
    let mut frame = id.to_vec();
    frame.extend_from_slice(&size);
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&payload);
    Some(frame)
}

fn edit_id3v1(bytes: &mut Vec<u8>, sets: &[(String, String)], deletes: &[String]) -> usize {
    let Some(at) = id3_v1_tail(bytes) else { return 0 };
    let mut touched = 0usize;
    let fields: [(&str, (usize, usize)); 6] = [
        ("title", (3, 33)), ("artist", (33, 63)), ("album", (63, 93)),
        ("year", (93, 97)), ("comment", (97, 125)), ("track", (125, 126)),
    ];
    for (name, (s, e)) in fields {
        let remove = deletes.iter().any(|d| same_field(d, name));
        let replace = sets.iter().find(|(k, _)| same_field(k, name)).map(|(_, v)| v.as_str());
        if !remove && replace.is_none() { continue; }
        touched += 1;
        let (s, e) = (at + s, at + e);
        for b in &mut bytes[s..e] { *b = 0; }
        if let Some(value) = replace {
            let raw = value.as_bytes();
            let len = raw.len().min(e - s);
            bytes[s..s + len].copy_from_slice(&raw[..len]);
        }
        if name == "track" { bytes[at + 124] = 0; }
    }
    // 流派：数字或 ID3v1 流派名
    let genre = sets.iter().find(|(k, _)| same_field(k, "genre")).map(|(_, v)| v.as_str());
    let clear_genre = deletes.iter().any(|d| same_field(d, "genre"));
    if genre.is_some() || clear_genre {
        let index = genre.and_then(|v| {
            v.parse::<usize>().ok().or_else(|| ID3V1_GENRES.iter().position(|g| g.eq_ignore_ascii_case(v)))
        }).unwrap_or(255);
        bytes[at + 127] = index as u8;
        touched += 1;
    }
    touched
}

fn edit_wav(bytes: &mut Vec<u8>, sets: &[(String, String)], deletes: &[String]) -> Result<usize, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("不是有效的 WAV 文件".into());
    }
    let mut cursor = 12usize;
    while cursor + 8 <= bytes.len() {
        let id = &bytes[cursor..cursor + 4];
        let size = u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().unwrap_or([0; 4])) as usize;
        let start = cursor + 8;
        if start + size > bytes.len() { break; }
        if (id == b"id3 " || id == b"ID3 ") && size >= 10 && &bytes[start..start + 3] == b"ID3" {
            if let Some((tag, tag_end, touched)) = edit_id3v2(bytes, sets, deletes, start) {
                if touched > 0 {
                    let mut out = bytes[..start].to_vec();
                    out.extend_from_slice(&tag);
                    out.extend_from_slice(&bytes[tag_end..]);
                    let riff = out.len().saturating_sub(8) as u32;
                    out[4..8].copy_from_slice(&riff.to_le_bytes());
                    *bytes = out;
                }
                return Ok(touched);
            }
            return Ok(0);
        }
        cursor += 8 + size + (size & 1);
    }
    // WAV 没有 id3 块：只处理明确要写入的字段，新增一个 id3 块。
    let mut out = bytes[..12].to_vec();
    let mut chunk = vec![];
    let mut touched = 0usize;
    for (name, value) in sets {
        if let Some(frame) = make_new_id3_frame(name, 3, value) {
            chunk.extend_from_slice(&frame);
            touched += 1;
        }
    }
    if touched == 0 { return Ok(0); }
    let mut tag = b"ID3".to_vec();
    tag.extend_from_slice(&[3, 0, 0]);
    tag.extend_from_slice(&syncsafe_bytes(chunk.len() as u32));
    tag.extend_from_slice(&chunk);
    out.extend_from_slice(b"id3 ");
    out.extend_from_slice(&(tag.len() as u32).to_le_bytes());
    out.extend_from_slice(&tag);
    out.extend_from_slice(&bytes[12..]);
    let riff = out.len().saturating_sub(8) as u32;
    out[4..8].copy_from_slice(&riff.to_le_bytes());
    *bytes = out;
    Ok(touched)
}

fn mp4_atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

fn mp4_data_atom(kind: &[u8], value: &str) -> Vec<u8> {
    let mut body = vec![1u8, 0, 0, 0, 0, 0, 0, 0]; // version 1 = UTF-8
    match kind {
        b"trkn" | b"disk" => {
            body[0] = 0;
            let mut parts = value.split('/');
            let n = parts.next().and_then(|v| v.trim().parse::<u16>().ok()).unwrap_or(0);
            let total = parts.next().and_then(|v| v.trim().parse::<u16>().ok()).unwrap_or(0);
            body.extend_from_slice(&[0, 0]);
            body.extend_from_slice(&n.to_be_bytes());
            body.extend_from_slice(&total.to_be_bytes());
            body.extend_from_slice(&[0, 0]);
        }
        b"tmpo" => {
            body[0] = 0;
            let n = value.trim().parse::<u16>().unwrap_or(0);
            body.extend_from_slice(&n.to_be_bytes());
        }
        _ => body.extend_from_slice(value.as_bytes()),
    }
    mp4_atom(b"data", &body)
}

fn edit_mp4(bytes: &mut Vec<u8>, sets: &[(String, String)], deletes: &[String]) -> Result<usize, String> {
    let moov = find_atom(bytes, 0, bytes.len(), b"moov").ok_or("MP4 缺少 moov 原子")?;
    let udta = find_atom(bytes, moov.0, moov.1, b"udta").ok_or("MP4 缺少 udta 原子")?;
    let meta = find_atom(bytes, udta.0, udta.1, b"meta").ok_or("MP4 缺少 meta 原子")?;
    let ilst = find_atom(bytes, meta.0 + 4, meta.1, b"ilst").ok_or("MP4 缺少 ilst 原子")?;
    let mut body = vec![];
    let mut handled: Vec<String> = vec![];
    let mut touched = 0usize;
    let mut cursor = ilst.0;
    while cursor + 8 <= ilst.1 {
        let Some((item_start, item_end)) = atom_range(bytes, cursor, ilst.1) else { break };
        let kind: [u8; 4] = bytes[cursor + 4..cursor + 8].try_into().unwrap_or([0; 4]);
        let field = if &kind == b"----" {
            let mean = find_atom(bytes, item_start, item_end, b"mean")
                .map(|r| String::from_utf8_lossy(&bytes[r.0 + 4..r.1]).into_owned()).unwrap_or_default();
            let name = find_atom(bytes, item_start, item_end, b"name")
                .map(|r| String::from_utf8_lossy(&bytes[r.0 + 4..r.1]).into_owned()).unwrap_or_default();
            format!("----:{mean}:{name}")
        } else {
            mp4_canon(&kind)
        };
        if deletes.iter().any(|d| same_field(d, &field)) {
            touched += 1;
            cursor = item_end;
            continue;
        }
        if let Some((_, value)) = sets.iter().find(|(k, _)| same_field(k, &field)) {
            if handled.iter().any(|h| h == &field) { cursor = item_end; continue; }
            let mut item_body = vec![];
            if &kind == b"----" {
                for sub in [b"mean".as_slice(), b"name".as_slice()] {
                    if let Some((s, e)) = find_atom(bytes, item_start, item_end, sub) {
                        item_body.extend_from_slice(&bytes[s - 8..e + 0]);
                    }
                }
            }
            item_body.extend_from_slice(&mp4_data_atom(&kind, value));
            body.extend_from_slice(&mp4_atom(&kind, &item_body));
            handled.push(field);
            touched += 1;
            cursor = item_end;
            continue;
        }
        body.extend_from_slice(&bytes[cursor..item_end]);
        cursor = item_end;
    }
    for (name, value) in sets {
        if handled.iter().any(|h| same_field(h, name)) { continue; }
        let kind = mp4_kind_for(name);
        let mut item_body = vec![];
        if &kind == b"----" {
            let parts: Vec<&str> = name.splitn(3, ':').collect();
            let mean = parts.get(1).copied().unwrap_or("com.apple.iTunes");
            let field_name = parts.get(2).copied().unwrap_or(name.as_str());
            for (label, text) in [(b"mean", mean), (b"name", field_name)] {
                let mut sub = vec![0u8; 4];
                sub.extend_from_slice(text.as_bytes());
                item_body.extend_from_slice(&mp4_atom(label, &sub));
            }
        }
        item_body.extend_from_slice(&mp4_data_atom(&kind, value));
        body.extend_from_slice(&mp4_atom(&kind, &item_body));
        handled.push(name.clone());
        touched += 1;
    }
    if touched == 0 { return Ok(0); }
    let new_ilst_size = (body.len() + 8) as u32;
    let ilst_atom_start = ilst.0.saturating_sub(8); // find_atom 给的是内容起点，原子头在前面
    let mut out = bytes[..ilst_atom_start].to_vec();
    out.extend_from_slice(&new_ilst_size.to_be_bytes());
    out.extend_from_slice(b"ilst");
    out.extend_from_slice(&body);
    out.extend_from_slice(&bytes[ilst.1..]);
    let delta = new_ilst_size as i64 - (ilst.1 - ilst_atom_start) as i64;
    if delta != 0 {
        for parent in [meta, udta, moov] {
            // find_atom 返回的是「内容起点」；原子长度字段在它前面 8 字节的原子头里。
            let base = parent.0.saturating_sub(8);
            let old = u32::from_be_bytes(out[base..base + 4].try_into().unwrap_or([0; 4])) as i64;
            out[base..base + 4].copy_from_slice(&((old + delta) as u32).to_be_bytes());
        }
    }
    *bytes = out;
    Ok(touched)
}

fn mp4_kind_for(name: &str) -> [u8; 4] {
    match canon(name).as_str() {
        "title" => *b"\xa9nam", "artist" => *b"\xa9ART", "album" => *b"\xa9alb",
        "album_artist" => *b"aART", "genre" => *b"\xa9gen", "year" => *b"\xa9day",
        "track" => *b"trkn", "disc" => *b"disk", "composer" => *b"\xa9wrt",
        "comment" => *b"\xa9cmt", "copyright" => *b"\xa9cpy", "encoder" => *b"\xa9too",
        "bpm" => *b"tmpo", "lyricist" => *b"\xa9lyr",
        _ => *b"----",
    }
}

fn edit_flac(bytes: &mut Vec<u8>, sets: &[(String, String)], deletes: &[String]) -> Result<usize, String> {
    if bytes.len() < 8 || &bytes[0..4] != b"fLaC" {
        return Err("不是有效的 FLAC 文件".into());
    }
    let mut pos = 4usize;
    let mut last_header = None;
    while pos + 4 <= bytes.len() {
        let header = bytes[pos];
        let len = ((bytes[pos + 1] as usize) << 16) | ((bytes[pos + 2] as usize) << 8) | bytes[pos + 3] as usize;
        if (header & 0x7F) == 4 {
            let payload = bytes[pos + 4..(pos + 4 + len).min(bytes.len())].to_vec();
            let (new_payload, touched) = edit_vorbis(&payload, sets, deletes);
            if touched > 0 {
                let n = new_payload.len();
                let mut out = bytes[..pos].to_vec();
                out.extend_from_slice(&[if header & 0x80 != 0 { 0x84 } else { 0x04 }, (n >> 16) as u8, (n >> 8) as u8, n as u8]);
                out.extend_from_slice(&new_payload);
                out.extend_from_slice(&bytes[pos + 4 + len..]);
                *bytes = out;
            }
            return Ok(touched);
        }
        last_header = Some((pos, header));
        if header & 0x80 != 0 { break; }
        pos += 4 + len;
    }
    // 没有 Vorbis 评论块：在最后一个元数据块之后插入一个。
    let Some((at, header)) = last_header else { return Err("FLAC 元数据块结构异常".into()) };
    let insert_at = at + 4 + (((bytes[at + 1] as usize) << 16) | ((bytes[at + 2] as usize) << 8) | bytes[at + 3] as usize);
    let (payload, touched) = edit_vorbis(&[], sets, deletes);
    if touched == 0 { return Ok(0); }
    let n = payload.len();
    let mut out = bytes[..at].to_vec();
    out.push(header & 0x7F); // 清掉 last 标记
    out.extend_from_slice(&bytes[at + 1..insert_at]);
    out.extend_from_slice(&[0x84, (n >> 16) as u8, (n >> 8) as u8, n as u8]);
    out.extend_from_slice(&payload);
    out.extend_from_slice(&bytes[insert_at..]);
    *bytes = out;
    Ok(touched)
}

fn edit_vorbis(payload: &[u8], sets: &[(String, String)], deletes: &[String]) -> (Vec<u8>, usize) {
    let vendor_len = if payload.len() >= 4 {
        u32::from_le_bytes(payload[0..4].try_into().unwrap_or([0; 4])) as usize
    } else { 0 };
    let mut out = payload[..(4 + vendor_len).min(payload.len())].to_vec();
    if out.len() < 4 { out.extend_from_slice(&[0; 4]); }
    let mut cursor = 4usize.saturating_add(vendor_len);
    let count = if cursor + 4 <= payload.len() {
        u32::from_le_bytes(payload[cursor..cursor + 4].try_into().unwrap_or([0; 4])) as usize
    } else { 0 };
    cursor += 4;
    let mut entries: Vec<String> = vec![];
    let mut handled: Vec<String> = vec![];
    let mut touched = 0usize;
    for _ in 0..count.min(4096) {
        if cursor + 4 > payload.len() { break; }
        let len = u32::from_le_bytes(payload[cursor..cursor + 4].try_into().unwrap_or([0; 4])) as usize;
        cursor += 4;
        if cursor + len > payload.len() { break; }
        let entry = String::from_utf8_lossy(&payload[cursor..cursor + len]).into_owned();
        cursor += len;
        let Some((key, _)) = entry.split_once('=') else { entries.push(entry); continue };
        let field = canon(key);
        if deletes.iter().any(|d| same_field(d, &field)) {
            touched += 1;
            continue;
        }
        if let Some((_, value)) = sets.iter().find(|(k, _)| same_field(k, &field)) {
            if handled.iter().any(|h| h == &field) { continue; }
            entries.push(format!("{}={}", key.to_ascii_uppercase(), value));
            handled.push(field);
            touched += 1;
            continue;
        }
        entries.push(entry);
    }
    for (name, value) in sets {
        if handled.iter().any(|h| same_field(h, name)) { continue; }
        entries.push(format!("{}={}", name.to_ascii_uppercase(), value));
        handled.push(name.clone());
        touched += 1;
    }
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        out.extend_from_slice(&(e.len() as u32).to_le_bytes());
        out.extend_from_slice(e.as_bytes());
    }
    (out, touched)
}

// ---------- 内嵌封面 ----------

/// ID3v2 标签的内容起点：跳过扩展头，返回 (版本, 标签结束, 首帧位置)。
fn id3v2_content_start(bytes: &[u8], at: usize) -> Option<(u8, usize, usize)> {
    if bytes.len() < at + 10 || &bytes[at..at + 3] != b"ID3" {
        return None;
    }
    let ver = bytes[at + 3];
    let total = syncsafe(&bytes[at + 6..at + 10])? as usize;
    let end = (at + 10 + total).min(bytes.len());
    let mut pos = at + 10;
    if bytes[at + 5] & 0x40 != 0 {
        let ext = if ver >= 4 {
            syncsafe(bytes.get(pos..pos + 4)?)? as usize
        } else {
            u32::from_be_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?) as usize + 4
        };
        pos += ext.max(4);
    }
    Some((ver, end, pos))
}

fn id3_has_apic(bytes: &[u8], at: usize) -> bool {
    let Some((ver, end, pos)) = id3v2_content_start(bytes, at) else { return false };
    id3v2_frames(bytes, pos, end, ver)
        .iter()
        .any(|(_, _, id)| id == b"APIC" || &id[..3] == b"PIC")
}

fn wav_id3_chunk(bytes: &[u8]) -> Option<(usize, usize)> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut cursor = 12usize;
    while cursor + 8 <= bytes.len() {
        let id = &bytes[cursor..cursor + 4];
        let size = u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().ok()?) as usize;
        let start = cursor + 8;
        if start + size > bytes.len() { return None; }
        if (id == b"id3 " || id == b"ID3 ") && size >= 10 && &bytes[start..start + 3] == b"ID3" {
            return Some((cursor, start));
        }
        cursor += 8 + size + (size & 1);
    }
    None
}

fn mp4_ilst_range(bytes: &[u8]) -> Option<((usize, usize), (usize, usize), (usize, usize), (usize, usize))> {
    let moov = find_atom(bytes, 0, bytes.len(), b"moov")?;
    let udta = find_atom(bytes, moov.0, moov.1, b"udta")?;
    let meta = find_atom(bytes, udta.0, udta.1, b"meta")?;
    let ilst = find_atom(bytes, meta.0 + 4, meta.1, b"ilst")?;
    Some((moov, udta, meta, ilst))
}

fn mp4_has_covr(bytes: &[u8]) -> bool {
    let Some((_, _, _, ilst)) = mp4_ilst_range(bytes) else { return false };
    let mut cursor = ilst.0;
    while cursor + 8 <= ilst.1 {
        let Some((_, item_end)) = atom_range(bytes, cursor, ilst.1) else { break };
        if &bytes[cursor + 4..cursor + 8] == b"covr" {
            return true;
        }
        cursor = item_end;
    }
    false
}

/// 解析 FLAC 元数据块：返回 (块类型, 内容起点, 内容终点)。
fn flac_blocks(bytes: &[u8]) -> Option<Vec<(u8, usize, usize)>> {
    if bytes.len() < 8 || &bytes[0..4] != b"fLaC" {
        return None;
    }
    let mut blocks = Vec::new();
    let mut pos = 4usize;
    loop {
        if pos + 4 > bytes.len() { return None; }
        let header = bytes[pos];
        let len = ((bytes[pos + 1] as usize) << 16)
            | ((bytes[pos + 2] as usize) << 8)
            | bytes[pos + 3] as usize;
        let start = pos + 4;
        let end = start + len;
        if end > bytes.len() { return None; }
        blocks.push((header & 0x7F, start, end));
        if header & 0x80 != 0 {
            return Some(blocks);
        }
        pos = end;
    }
}

fn flac_has_picture(bytes: &[u8]) -> bool {
    flac_blocks(bytes)
        .map(|blocks| blocks.iter().any(|(kind, _, _)| *kind == 6))
        .unwrap_or(false)
}

fn ogg_has_picture(bytes: &[u8]) -> bool {
    bytes
        .windows(22)
        .any(|w| w.eq_ignore_ascii_case(b"METADATA_BLOCK_PICTURE"))
}

/// 文件是否带可删除的内嵌封面（MP3/WAV 的 APIC、M4A 的 covr、FLAC 的 PICTURE）。
pub fn has_cover(path: &Path, ext: &str) -> bool {
    let ext = ext.to_ascii_lowercase();
    let Ok(bytes) = std::fs::read(path) else { return false };
    match ext.as_str() {
        ".mp3" => id3_has_apic(&bytes, 0),
        ".wav" => wav_id3_chunk(&bytes)
            .map(|(_, start)| id3_has_apic(&bytes, start))
            .unwrap_or(false),
        ".m4a" | ".m4b" => mp4_has_covr(&bytes),
        ".flac" => flac_has_picture(&bytes),
        ".ogg" | ".oga" => ogg_has_picture(&bytes),
        _ => false,
    }
}

/// 删除内嵌封面，返回删除的封面数量。OGG 只读，会返回明确错误。
pub fn remove_cover(path: &Path, ext: &str) -> Result<usize, String> {
    let ext = ext.to_ascii_lowercase();
    if !audio_supported(&ext) {
        return Err(format!("暂不支持的音频格式：{ext}"));
    }
    if ext == ".ogg" || ext == ".oga" {
        return Err("OGG / OGA 目前只读，无法删除内嵌封面".into());
    }
    let len = std::fs::metadata(path).map_err(|e| format!("读取文件失败：{e}"))?.len();
    if len > MAX_AUDIO_BYTES {
        return Err("文件超过 512MB，暂不支持封面编辑".into());
    }
    let mut bytes = std::fs::read(path).map_err(|e| format!("读取文件失败：{e}"))?;
    let removed = match ext.as_str() {
        ".mp3" => {
            if let Some((tag, end, n)) = strip_id3_apic(&bytes, 0) {
                let mut out = tag;
                out.extend_from_slice(&bytes[end..]);
                bytes = out;
                n
            } else {
                0
            }
        }
        ".wav" => strip_wav_apic(&mut bytes)?,
        ".m4a" | ".m4b" => strip_mp4_covr(&mut bytes)?,
        ".flac" => strip_flac_picture(&mut bytes)?,
        _ => 0,
    };
    if removed > 0 {
        std::fs::write(path, &bytes).map_err(|e| format!("写回文件失败：{e}"))?;
    }
    Ok(removed)
}

/// 重建 ID3v2 标签并跳过 APIC/PIC 帧；返回 (新标签, 旧标签结束, 删除数)。
fn strip_id3_apic(bytes: &[u8], at: usize) -> Option<(Vec<u8>, usize, usize)> {
    let (ver, end, pos) = id3v2_content_start(bytes, at)?;
    let mut body = Vec::new();
    let mut removed = 0usize;
    for (fs, fe, id) in id3v2_frames(bytes, pos, end, ver) {
        if &id == b"APIC" || &id[..3] == b"PIC" {
            removed += 1;
            continue;
        }
        body.extend_from_slice(&bytes[fs..fe]);
    }
    if removed == 0 {
        return None;
    }
    let tag = if body.is_empty() {
        Vec::new()
    } else {
        let mut tag = b"ID3".to_vec();
        tag.push(ver);
        tag.push(0);
        tag.push(0);
        tag.extend_from_slice(&syncsafe_bytes(body.len() as u32));
        tag.extend_from_slice(&body);
        tag
    };
    Some((tag, end, removed))
}

fn strip_wav_apic(bytes: &mut Vec<u8>) -> Result<usize, String> {
    let Some((chunk_start, start)) = wav_id3_chunk(bytes) else { return Ok(0) };
    let size = u32::from_le_bytes(bytes[chunk_start + 4..chunk_start + 8].try_into().unwrap_or([0; 4])) as usize;
    let Some((tag, _, removed)) = strip_id3_apic(bytes, start) else { return Ok(0) };
    let old_end = start + size + (size & 1);
    let mut payload = tag;
    if payload.len() % 2 == 1 {
        payload.push(0);
    }
    let mut out = bytes[..chunk_start].to_vec();
    if !payload.is_empty() {
        out.extend_from_slice(b"id3 ");
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
    }
    out.extend_from_slice(&bytes[old_end.min(bytes.len())..]);
    let riff = out.len().saturating_sub(8) as u32;
    out[4..8].copy_from_slice(&riff.to_le_bytes());
    *bytes = out;
    Ok(removed)
}

fn strip_mp4_covr(bytes: &mut Vec<u8>) -> Result<usize, String> {
    let Some((moov, udta, meta, ilst)) = mp4_ilst_range(bytes) else { return Ok(0) };
    let mut body = Vec::new();
    let mut removed = 0usize;
    let mut cursor = ilst.0;
    while cursor + 8 <= ilst.1 {
        let Some((_, item_end)) = atom_range(bytes, cursor, ilst.1) else { break };
        if &bytes[cursor + 4..cursor + 8] == b"covr" {
            removed += 1;
            cursor = item_end;
            continue;
        }
        body.extend_from_slice(&bytes[cursor..item_end]);
        cursor = item_end;
    }
    if removed == 0 {
        return Ok(0);
    }
    let new_ilst_size = (body.len() + 8) as u32;
    let ilst_atom_start = ilst.0.saturating_sub(8);
    let mut out = bytes[..ilst_atom_start].to_vec();
    out.extend_from_slice(&new_ilst_size.to_be_bytes());
    out.extend_from_slice(b"ilst");
    out.extend_from_slice(&body);
    out.extend_from_slice(&bytes[ilst.1..]);
    let delta = new_ilst_size as i64 - (ilst.1 - ilst_atom_start) as i64;
    if delta != 0 {
        for parent in [meta, udta, moov] {
            let base = parent.0.saturating_sub(8);
            let old = u32::from_be_bytes(out[base..base + 4].try_into().unwrap_or([0; 4])) as i64;
            out[base..base + 4].copy_from_slice(&((old + delta) as u32).to_be_bytes());
        }
    }
    *bytes = out;
    Ok(removed)
}

fn strip_flac_picture(bytes: &mut Vec<u8>) -> Result<usize, String> {
    let Some(blocks) = flac_blocks(bytes) else {
        return Err("不是有效的 FLAC 文件".into());
    };
    let kept: Vec<(u8, usize, usize)> = blocks
        .iter()
        .filter(|(kind, _, _)| *kind != 6)
        .cloned()
        .collect();
    let removed = blocks.len() - kept.len();
    if removed == 0 {
        return Ok(0);
    }
    let mut out = b"fLaC".to_vec();
    for (i, &(kind, start, end)) in kept.iter().enumerate() {
        let last = i + 1 == kept.len();
        out.push(if last { kind | 0x80 } else { kind });
        let n = end - start;
        out.push((n >> 16) as u8);
        out.push((n >> 8) as u8);
        out.push(n as u8);
        out.extend_from_slice(&bytes[start..end]);
    }
    *bytes = out;
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "filepilot-audio-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// 构造一个含 ID3v1(.1) 尾标签的最小 MP3 字节（无音频帧，仅用于标签读取测试）。
    fn id3v1_mp3(track: u8, comment: &str) -> Vec<u8> {
        let mut out = vec![0u8; 16];
        out.extend_from_slice(b"TAG");
        let mut field = |s: &str, len: usize| {
            let mut v = s.as_bytes().to_vec();
            v.resize(len, 0);
            out.extend_from_slice(&v);
        };
        field("t", 30);
        field("a", 30);
        field("al", 30);
        field("2024", 4);
        let mut c = comment.as_bytes().to_vec();
        c.resize(28, 0);
        out.extend_from_slice(&c);
        // byte 124（=at+124）保持 0，ID3v1.1 音轨号在 byte 125；c 已 28 字节且末字节 0。
        out.push(track); // byte 125：音轨号
        out.push(0); // byte 126
        out.push(0); // byte 127：genre
        out
    }

    #[test]
    fn id3v1_track_is_numeric_not_garbage() {
        let bytes = id3v1_mp3(3, "hello");
        let tags = read_id3v1(&bytes);
        let track = tags.iter().find(|t| t.name == "track").map(|t| t.value.clone());
        assert_eq!(track.as_deref(), Some("3"), "track should be a number, got {track:?}");
        let comment = tags.iter().find(|t| t.name == "comment").map(|t| t.value.clone());
        assert_eq!(comment.as_deref(), Some("hello"), "comment should be clean, got {comment:?}");
    }

    /// 勾选“删除音轨”保存：track 被删除，comment 不被加上任何多余符号。
    #[test]
    fn deleting_track_does_not_pollute_comment() {
        let path = temp("track_delete.mp3", &id3v1_mp3(5, "hello"));
        let before = read_tags(&path, ".mp3").unwrap();
        let comment_before = before.iter().find(|t| t.name == "comment").map(|t| t.value.clone());
        assert_eq!(comment_before.as_deref(), Some("hello"));

        // 勾选删除 track。
        apply_tags(&path, ".mp3", &[], &["track".to_string()]).unwrap();

        let after = read_tags(&path, ".mp3").unwrap();
        assert!(!after.iter().any(|t| t.name == "track"), "track should be deleted: {after:?}");
        let comment_after = after.iter().find(|t| t.name == "comment").map(|t| t.value.clone());
        assert_eq!(comment_after.as_deref(), Some("hello"), "comment must not gain symbols: {comment_after:?}");
        // 没有垃圾字符。
        assert!(after.iter().all(|t| !t.value.contains('\u{CD}') && !t.value.contains('\u{C3}')), "no garbage: {after:?}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn id3_bytes(frames: &[(&[u8; 4], &str)]) -> Vec<u8> {
        let mut body = vec![];
        for (id, text) in frames {
            let mut payload = vec![3u8];
            payload.extend_from_slice(text.as_bytes());
            body.extend_from_slice(&id[..]);
            body.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            body.extend_from_slice(&[0, 0]);
            body.extend_from_slice(&payload);
        }
        let mut out = b"ID3".to_vec();
        out.extend_from_slice(&[3, 0, 0]);
        out.extend_from_slice(&syncsafe_bytes(body.len() as u32));
        out.extend_from_slice(&body);
        out.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        out
    }

    #[test]
    fn reads_and_edits_mp3_fields() {
        let bytes = id3_bytes(&[(b"TIT2", "旧标题"), (b"TPE1", "旧歌手"), (b"TALB", "旧专辑")]);
        let path = temp("read.mp3", &bytes);
        let tags = read_tags(&path, ".mp3").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "旧标题"));
        let touched = apply_tags(&path, ".mp3",
            &[("title".into(), "新标题".into()), ("genre".into(), "Rock".into())],
            &["artist".into()]).unwrap();
        assert_eq!(touched, 3);
        let tags = read_tags(&path, ".mp3").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "新标题"));
        assert!(tags.iter().any(|t| t.name == "album" && t.value == "旧专辑"));
        assert!(!tags.iter().any(|t| t.name == "artist"));
        assert!(tags.iter().any(|t| t.name == "genre" && t.value == "Rock"));
    }

    fn mp4_atom_test(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn reads_and_edits_mp4_fields() {
        fn data(value: &str) -> Vec<u8> {
            let mut body = vec![1u8, 0, 0, 0, 0, 0, 0, 0];
            body.extend_from_slice(value.as_bytes());
            mp4_atom_test(b"data", &body)
        }
        let ilst = mp4_atom_test(b"ilst", &[
            mp4_atom_test(b"\xa9nam", &data("旧标题")),
            mp4_atom_test(b"\xa9ART", &data("旧歌手")),
        ].concat());
        let mut meta_body = vec![0u8; 4];
        meta_body.extend_from_slice(&ilst);
        let meta = mp4_atom_test(b"meta", &meta_body);
        let udta = mp4_atom_test(b"udta", &meta);
        let moov = mp4_atom_test(b"moov", &udta);
        let mut bytes = mp4_atom_test(b"ftyp", &[0u8; 8]);
        bytes.extend_from_slice(&moov);
        let path = temp("read.m4a", &bytes);

        let tags = read_tags(&path, ".m4a").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "旧标题"));
        let touched = apply_tags(&path, ".m4a",
            &[("title".into(), "新标题".into()), ("track".into(), "3/12".into())],
            &["artist".into()]).unwrap();
        assert_eq!(touched, 3);
        let tags = read_tags(&path, ".m4a").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "新标题"));
        assert!(tags.iter().any(|t| t.name == "track" && t.value == "3/12"));
        assert!(!tags.iter().any(|t| t.name == "artist"));
    }

    fn id3_raw(frames: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut body = vec![];
        for (id, payload) in frames {
            body.extend_from_slice(&id[..]);
            body.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            body.extend_from_slice(&[0, 0]);
            body.extend_from_slice(payload);
        }
        let mut out = b"ID3".to_vec();
        out.extend_from_slice(&[3, 0, 0]);
        out.extend_from_slice(&syncsafe_bytes(body.len() as u32));
        out.extend_from_slice(&body);
        out.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        out
    }

    fn apic_payload() -> Vec<u8> {
        let mut p = vec![0u8];
        p.extend_from_slice(b"image/jpeg\0");
        p.push(3);
        p.push(0);
        p.extend_from_slice(b"\xFF\xD8\xFF\xE0FAKEJPEG");
        p
    }

    #[test]
    fn removes_mp3_cover_and_keeps_text_fields() {
        let title = {
            let mut p = vec![3u8];
            p.extend_from_slice("标题".as_bytes());
            p
        };
        let bytes = id3_raw(&[(b"TIT2", title), (b"APIC", apic_payload())]);
        let path = temp("cover.mp3", &bytes);
        assert!(has_cover(&path, ".mp3"));
        assert!(read_tags(&path, ".mp3").unwrap().iter().any(|t| t.name == "cover"));
        assert_eq!(remove_cover(&path, ".mp3").unwrap(), 1);
        assert!(!has_cover(&path, ".mp3"));
        let tags = read_tags(&path, ".mp3").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "标题"));
        assert!(!tags.iter().any(|t| t.name == "cover"));
    }

    #[test]
    fn removes_mp4_cover_and_keeps_text_fields() {
        fn text_data(value: &str) -> Vec<u8> {
            let mut body = vec![1u8, 0, 0, 0, 0, 0, 0, 0];
            body.extend_from_slice(value.as_bytes());
            mp4_atom_test(b"data", &body)
        }
        let mut cover_body = vec![0u8, 0, 0, 13, 0, 0, 0, 0];
        cover_body.extend_from_slice(b"\xFF\xD8FAKEJPEG");
        let ilst = mp4_atom_test(b"ilst", &[
            mp4_atom_test(b"\xa9nam", &text_data("标题")),
            mp4_atom_test(b"covr", &cover_body),
        ].concat());
        let mut meta_body = vec![0u8; 4];
        meta_body.extend_from_slice(&ilst);
        let meta = mp4_atom_test(b"meta", &meta_body);
        let udta = mp4_atom_test(b"udta", &meta);
        let moov = mp4_atom_test(b"moov", &udta);
        let mut bytes = mp4_atom_test(b"ftyp", &[0u8; 8]);
        bytes.extend_from_slice(&moov);
        let path = temp("cover.m4a", &bytes);
        assert!(has_cover(&path, ".m4a"));
        assert_eq!(remove_cover(&path, ".m4a").unwrap(), 1);
        assert!(!has_cover(&path, ".m4a"));
        let tags = read_tags(&path, ".m4a").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "标题"));
        assert!(!tags.iter().any(|t| t.name == "cover"));
    }

    #[test]
    fn removes_flac_cover_and_keeps_comments() {
        let mut comments = 3u32.to_le_bytes().to_vec();
        comments.extend_from_slice(b"ref");
        let entries = ["TITLE=标题"];
        comments.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for e in entries {
            comments.extend_from_slice(&(e.len() as u32).to_le_bytes());
            comments.extend_from_slice(e.as_bytes());
        }
        let picture = b"\xFF\xD8FAKEJPEG".to_vec();
        let mut bytes = b"fLaC".to_vec();
        // STREAMINFO（0，非最后一块）
        bytes.push(0x00);
        bytes.extend_from_slice(&(34u32).to_be_bytes()[1..]);
        bytes.extend_from_slice(&[0u8; 34]);
        // VORBIS_COMMENT（4，非最后一块）
        bytes.push(0x04);
        bytes.extend_from_slice(&(comments.len() as u32).to_be_bytes()[1..]);
        bytes.extend_from_slice(&comments);
        // PICTURE（6，最后一块）
        bytes.push(0x86);
        bytes.extend_from_slice(&(picture.len() as u32).to_be_bytes()[1..]);
        bytes.extend_from_slice(&picture);
        let path = temp("cover.flac", &bytes);
        assert!(has_cover(&path, ".flac"));
        assert_eq!(remove_cover(&path, ".flac").unwrap(), 1);
        assert!(!has_cover(&path, ".flac"));
        let tags = read_tags(&path, ".flac").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "标题"));
    }

    #[test]
    fn removes_wav_cover_and_keeps_id3_title() {
        let title = {
            let mut p = vec![3u8];
            p.extend_from_slice("标题".as_bytes());
            p
        };
        let tag = id3_raw(&[(b"TIT2", title), (b"APIC", apic_payload())]);
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&(16u32).to_le_bytes());
        bytes.extend_from_slice(&[0u8; 16]);
        bytes.extend_from_slice(b"id3 ");
        bytes.extend_from_slice(&(tag.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&tag);
        let riff = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&riff.to_le_bytes());
        let path = temp("cover.wav", &bytes);
        assert!(has_cover(&path, ".wav"));
        assert_eq!(remove_cover(&path, ".wav").unwrap(), 1);
        assert!(!has_cover(&path, ".wav"));
        let tags = read_tags(&path, ".wav").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "标题"));
    }

    #[test]
    fn reads_vorbis_comments_and_deletes_custom_field() {
        let mut comments = 3u32.to_le_bytes().to_vec();
        comments.extend_from_slice(b"ref");
        let entries = ["TITLE=旧标题", "CUSTOM_AD=www.shop.com"];
        comments.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for e in entries {
            comments.extend_from_slice(&(e.len() as u32).to_le_bytes());
            comments.extend_from_slice(e.as_bytes());
        }
        let mut bytes = b"fLaC".to_vec();
        bytes.push(0x84);
        bytes.extend_from_slice(&(comments.len() as u32).to_be_bytes()[1..]);
        bytes.extend_from_slice(&comments);
        let path = temp("read.flac", &bytes);
        let tags = read_tags(&path, ".flac").unwrap();
        assert!(tags.iter().any(|t| t.name == "title"));
        assert!(tags.iter().any(|t| t.name == "custom_ad"));
        let n = apply_tags(&path, ".flac", &[], &["CUSTOM_AD".into()]).unwrap();
        assert_eq!(n, 1);
        let tags = read_tags(&path, ".flac").unwrap();
        assert!(!tags.iter().any(|t| t.name == "custom_ad"));
        assert!(tags.iter().any(|t| t.name == "title"));
    }
}
