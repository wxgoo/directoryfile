//! 通用音频标签读写（类 Mp3tag）：列出文件的全部字段、修改、删除、新增。
//! 支持 mp3 / wav（ID3v2 与 ID3v1）、m4a / m4b（MP4 ilst）、flac（Vorbis 评论）。
//! OGG 可以读取，但 OGG 页面重写涉及 CRC/分页，写入会给出明确提示而不是冒险改坏文件。
//! 读取失败返回空列表，写入失败逐条返回错误；与项目里其他元数据功能一样「尽力而为、不中断批次」。

use crate::audio_support::{
    atom_range, audio_supported, decode_latin1_fixed, flac_vorbis_block, find_atom,
    id3_v1_tail, id3v2_frames, syncsafe, syncsafe_bytes,
};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// 一个可见字段：name 为规范化后的字段名（title / artist / TXXX:xxx / ----:mean:name …）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioTag {
    pub name: String,
    pub value: String,
}

const MAX_AUDIO_BYTES: u64 = 512 * 1024 * 1024;

/// 接受 "mp4" 或 ".mp4" 两种写法，统一成小写带点形式（预览区传的是不带点的扩展名）。
fn normalize_ext(ext: &str) -> String {
    let e = ext.trim().to_ascii_lowercase();
    if e.starts_with('.') {
        e
    } else {
        format!(".{e}")
    }
}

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
        // Matroska / 常见视频标签名
        "date_released" | "date_recorded" | "dateencoded" | "date_tagged" => "year",
        "part_number" => "track",
        "description" | "desc" | "isbj" => "description",
        "director" => "director",
        // RIFF INFO（AVI / WAV）
        "inam" => "title",
        "iart" => "artist",
        "iprd" => "album",
        "icrd" => "year",
        "ignr" => "genre",
        "icmt" => "comment",
        "isft" => "encoder",
        "icop" => "copyright",
        "itrk" => "track",
        "iwri" => "composer",
        "iaar" => "album_artist",
        "idis" => "disc",
        "ilng" => "language",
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
    let ext = normalize_ext(ext);
    if !audio_supported(&ext) {
        return Err(format!("暂不支持的媒体格式：{ext}"));
    }
    let tags = match ext.as_str() {
        ".mp4" | ".m4v" | ".mov" => read_mp4_file(path)?,
        ".mkv" | ".webm" | ".mka" => read_mkv_file(path)?,
        ".avi" => read_avi_file(path)?,
        _ => {
            let len = std::fs::metadata(path).map_err(|e| format!("读取文件失败：{e}"))?.len();
            if len > MAX_AUDIO_BYTES {
                return Err("文件超过 512MB，暂不支持标签编辑".into());
            }
            let bytes = std::fs::read(path).map_err(|e| format!("读取文件失败：{e}"))?;
            match ext.as_str() {
                ".mp3" => {
                    let mut tags = read_id3v2(&bytes);
                    // 同时存在 ID3v2 与 ID3v1 时，以 v2 为准；v2 没写的年份/流派等仍从 v1 补。
                    tags.extend(read_id3v1(&bytes));
                    tags
                }
                ".wav" => read_wav(&bytes),
                ".m4a" | ".m4b" => read_mp4(&bytes),
                ".flac" => flac_vorbis_block(&bytes).map(|b| read_vorbis(&b.0)).unwrap_or_default(),
                ".ogg" | ".oga" | ".opus" => read_ogg(&bytes),
                _ => vec![],
            }
        }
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
    let mut tags = Vec::new();
    let mut cursor = 12usize;
    while cursor + 8 <= bytes.len() {
        let id = &bytes[cursor..cursor + 4];
        let size = u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().unwrap_or([0; 4])) as usize;
        let start = cursor + 8;
        if start + size > bytes.len() { break; }
        if (id == b"id3 " || id == b"ID3 ") && size >= 10 && &bytes[start..start + 3] == b"ID3" {
            tags.extend(read_id3v2(&bytes[start..start + size]));
        } else if id == b"LIST" && size >= 4 && &bytes[start..start + 4] == b"INFO" {
            tags.extend(parse_riff_info(&bytes[start + 4..start + size]));
        }
        cursor += 8 + size + (size & 1);
    }
    tags
}

/// 同步修改 WAV 里的 RIFF LIST/INFO 块（MP3/ffmpeg 写 WAV 元数据常用 INFO 块）。
fn edit_wav_info(bytes: &mut Vec<u8>, sets: &[(String, String)], deletes: &[String]) -> usize {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return 0;
    }
    let mut cursor = 12usize;
    while cursor + 8 <= bytes.len() {
        let id = bytes[cursor..cursor + 4].to_vec();
        let size = u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().unwrap_or([0; 4])) as usize;
        let start = cursor + 8;
        if start + size > bytes.len() { break; }
        if id == b"LIST" && size >= 4 && &bytes[start..start + 4] == b"INFO" {
            let entries = parse_riff_info_raw(&bytes[start + 4..start + size]);
            let (kept, touched) = edit_riff_info_entries(entries, sets, deletes);
            if touched == 0 {
                return 0;
            }
            let new_chunk = build_riff_info_chunk(&kept);
            let old_end = (cursor + 8 + size + (size & 1)).min(bytes.len());
            let mut out = bytes[..cursor].to_vec();
            out.extend_from_slice(&new_chunk);
            if new_chunk.len() % 2 == 1 {
                out.push(0);
            }
            out.extend_from_slice(&bytes[old_end..]);
            let riff = out.len().saturating_sub(8) as u32;
            out[4..8].copy_from_slice(&riff.to_le_bytes());
            *bytes = out;
            return touched;
        }
        cursor += 8 + size + (size & 1);
    }
    0
}

/// 对一组 RIFF INFO 的 (4CC, 值) 套用 sets/deletes，返回 (保留项, 触碰数)。
fn edit_riff_info_entries(
    existing: Vec<([u8; 4], Vec<u8>)>,
    sets: &[(String, String)],
    deletes: &[String],
) -> (Vec<([u8; 4], Vec<u8>)>, usize) {
    let mut touched = 0usize;
    let mut handled: Vec<String> = Vec::new();
    let mut kept: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    for (id, data) in existing {
        let raw_name = String::from_utf8_lossy(&id).into_owned();
        let canon_name = canon(&raw_name);
        let field = if canon_name.is_empty() {
            raw_name.to_ascii_lowercase()
        } else {
            canon_name
        };
        if deletes.iter().any(|d| same_field(d, &field)) {
            touched += 1;
            continue;
        }
        if let Some((_, value)) = sets.iter().find(|(k, _)| same_field(k, &field)) {
            if handled.iter().any(|h| same_field(h, &field)) {
                continue;
            }
            kept.push((id, value.as_bytes().to_vec()));
            handled.push(field);
            touched += 1;
            continue;
        }
        kept.push((id, data));
    }
    for (name, value) in sets {
        if handled.iter().any(|h| same_field(h, name)) {
            continue;
        }
        let Some(cc) = riff_info_4cc(name) else { continue };
        kept.push((cc, value.as_bytes().to_vec()));
        handled.push(name.clone());
        touched += 1;
    }
    (kept, touched)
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
        b"desc" => "description", b"\xa9dir" => "director",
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
    // 优先按 Ogg 页重组注释头（Vorbis 的 \x03vorbis 或 Opus 的 OpusTags），支持跨页大注释。
    if let Some(packet) = ogg_comment_packet(bytes) {
        if let Some(comment) = parse_ogg_comment_packet(&packet) {
            let mut tags = Vec::new();
            for entry in comment.entries {
                let Some((key, value)) = entry.split_once('=') else { continue };
                if key.eq_ignore_ascii_case("METADATA_BLOCK_PICTURE")
                    || key.eq_ignore_ascii_case("COVERART")
                {
                    let size = if key.eq_ignore_ascii_case("METADATA_BLOCK_PICTURE") {
                        base64_decode(value.trim())
                            .and_then(|b| parse_picture_payload(&b))
                            .map(|(img, _)| img.len())
                            .unwrap_or(0)
                    } else {
                        base64_decode(value.trim()).map(|b| b.len()).unwrap_or(0)
                    };
                    tags.push(AudioTag {
                        name: "cover".into(),
                        value: format!("(内嵌图片，{size} 字节)"),
                    });
                } else if !key.is_empty() && !value.is_empty() {
                    tags.push(AudioTag { name: canon(key), value: value.to_string() });
                }
            }
            return tags;
        }
    }
    // 回退：在原始字节里直接搜索 Vorbis / Opus 注释头（异常或非标准 Ogg 流）。
    let found = bytes
        .windows(7)
        .position(|w| w == b"\x03vorbis")
        .map(|i| (i + 7, true))
        .or_else(|| bytes.windows(8).position(|w| w == b"OpusTags").map(|i| (i + 8, false)));
    match found {
        Some((i, _)) => {
            let payload = &bytes[i..];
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
    let ext = normalize_ext(ext);
    if !audio_supported(&ext) {
        return Err(format!("暂不支持的媒体格式：{ext}"));
    }
    let sets: Vec<(String, String)> = sets.iter()
        .map(|(k, v)| (canon(k), v.trim().to_string()))
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect();
    let deletes: Vec<String> = deletes.iter().map(|k| canon(k)).filter(|k| !k.is_empty()).collect();
    if sets.is_empty() && deletes.is_empty() {
        return Ok(0);
    }
    // 视频容器可能很大（几百 MB ~ 几 GB），使用按需读取/写回的流式路径。
    match ext.as_str() {
        ".mp4" | ".m4v" | ".mov" => return edit_mp4_file(path, &sets, &deletes),
        ".mkv" | ".webm" | ".mka" => return edit_mkv_file(path, &sets, &deletes),
        ".avi" => return edit_avi_file(path, &sets, &deletes),
        ".ogg" | ".oga" | ".opus" => return edit_ogg_file(path, &sets, &deletes),
        _ => {}
    }
    let len = std::fs::metadata(path).map_err(|e| format!("读取文件失败：{e}"))?.len();
    if len > MAX_AUDIO_BYTES {
        return Err("文件超过 512MB，暂不支持标签编辑".into());
    }
    let mut bytes = std::fs::read(path).map_err(|e| format!("读取文件失败：{e}"))?;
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
        ".wav" => {
            let n = edit_wav(&mut bytes, &sets, &deletes)?;
            let info = edit_wav_info(&mut bytes, &sets, &deletes);
            n.max(info)
        }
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
            if let Some((tag, _, touched)) = edit_id3v2(bytes, sets, deletes, start) {
                if touched > 0 {
                    let old_end = (cursor + 8 + size + (size & 1)).min(bytes.len());
                    let mut out = bytes[..cursor].to_vec();
                    if !tag.is_empty() {
                        out.extend_from_slice(b"id3 ");
                        out.extend_from_slice(&(tag.len() as u32).to_le_bytes());
                        out.extend_from_slice(&tag);
                        if tag.len() % 2 == 1 {
                            out.push(0);
                        }
                    }
                    out.extend_from_slice(&bytes[old_end..]);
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
    // WAV 没有 id3 块：追加一个带偶数填充的 id3 块（放在文件尾，保持 fmt/data 在最前）。
    let mut chunk = vec![];
    let mut touched = 0usize;
    for (name, value) in sets {
        if let Some(frame) = make_new_id3_frame(name, 3, value) {
            chunk.extend_from_slice(&frame);
            touched += 1;
        }
    }
    if touched == 0 {
        return Ok(0);
    }
    let mut tag = b"ID3".to_vec();
    tag.extend_from_slice(&[3, 0, 0]);
    tag.extend_from_slice(&syncsafe_bytes(chunk.len() as u32));
    tag.extend_from_slice(&chunk);
    let mut out = bytes.clone();
    out.extend_from_slice(b"id3 ");
    out.extend_from_slice(&(tag.len() as u32).to_le_bytes());
    out.extend_from_slice(&tag);
    if tag.len() % 2 == 1 {
        out.push(0);
    }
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
    // data 原子头 8 字节 = 4 字节类型指示（大端：1 = UTF-8，21 = 整数，0 = 二进制）+ 4 字节 locale。
    // 之前写成 [1,0,0,0,…] 实际是 0x01000000，ffmpeg 等外部程序会把它当成未知类型而忽略。
    let mut body = match kind {
        b"trkn" | b"disk" => vec![0u8, 0, 0, 0, 0, 0, 0, 0],
        b"tmpo" => vec![0u8, 0, 0, 21, 0, 0, 0, 0],
        _ => vec![0u8, 0, 0, 1, 0, 0, 0, 0],
    };
    match kind {
        b"trkn" | b"disk" => {
            let mut parts = value.split('/');
            let n = parts.next().and_then(|v| v.trim().parse::<u16>().ok()).unwrap_or(0);
            let total = parts.next().and_then(|v| v.trim().parse::<u16>().ok()).unwrap_or(0);
            body.extend_from_slice(&[0, 0]);
            body.extend_from_slice(&n.to_be_bytes());
            body.extend_from_slice(&total.to_be_bytes());
            body.extend_from_slice(&[0, 0]);
        }
        b"tmpo" => {
            let n = value.trim().parse::<u16>().unwrap_or(0);
            body.extend_from_slice(&n.to_be_bytes());
        }
        _ => body.extend_from_slice(value.as_bytes()),
    }
    mp4_atom(b"data", &body)
}

/// 确保 moov 内有 udta → meta（含 4 字节 fullbox 头）→ ilst 结构，缺少时补建。
fn ensure_mp4_ilst(bytes: &mut Vec<u8>) -> Result<(), String> {
    let moov = find_atom(bytes, 0, bytes.len(), b"moov").ok_or("MP4 缺少 moov 原子")?;
    let make_meta = || {
        let mut body = vec![0u8; 4];
        body.extend_from_slice(&mp4_atom(b"ilst", &[]));
        mp4_atom(b"meta", &body)
    };
    if find_atom(bytes, moov.0, moov.1, b"udta").is_none() {
        let udta = mp4_atom(b"udta", &make_meta());
        insert_at(bytes, moov, &udta, &[moov]);
        return Ok(());
    }
    let moov = find_atom(bytes, 0, bytes.len(), b"moov").ok_or("MP4 缺少 moov 原子")?;
    let udta = find_atom(bytes, moov.0, moov.1, b"udta").ok_or("MP4 缺少 udta 原子")?;
    if find_atom(bytes, udta.0, udta.1, b"meta").is_none() {
        let meta = make_meta();
        insert_at(bytes, udta, &meta, &[moov, udta]);
        return Ok(());
    }
    let moov = find_atom(bytes, 0, bytes.len(), b"moov").ok_or("MP4 缺少 moov 原子")?;
    let udta = find_atom(bytes, moov.0, moov.1, b"udta").ok_or("MP4 缺少 udta 原子")?;
    let meta = find_atom(bytes, udta.0, udta.1, b"meta").ok_or("MP4 缺少 meta 原子")?;
    if find_atom(bytes, meta.0 + 4, meta.1, b"ilst").is_none() {
        let ilst = mp4_atom(b"ilst", &[]);
        insert_at(bytes, meta, &ilst, &[moov, udta, meta]);
    }
    Ok(())
}

/// 在 parent（`find_atom` 返回的内容区间）末尾插入 new_atom，并同步祖先原子的大小字段。
fn insert_at(bytes: &mut Vec<u8>, parent: (usize, usize), new_atom: &[u8], ancestors: &[(usize, usize)]) {
    let at = parent.1.min(bytes.len());
    let delta = new_atom.len() as i64;
    bytes.splice(at..at, new_atom.iter().copied());
    for &anc in ancestors {
        let base = anc.0.saturating_sub(8);
        if base + 4 <= bytes.len() {
            let old = u32::from_be_bytes(bytes[base..base + 4].try_into().unwrap_or([0; 4])) as i64;
            bytes[base..base + 4].copy_from_slice(&((old + delta) as u32).to_be_bytes());
        }
    }
}

fn edit_mp4(bytes: &mut Vec<u8>, sets: &[(String, String)], deletes: &[String]) -> Result<usize, String> {
    ensure_mp4_ilst(bytes)?;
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
        "description" => *b"desc", "director" => *b"\xa9dir",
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

/// 文件是否带可删除的内嵌封面（MP3/WAV 的 APIC、M4A/MP4 的 covr、FLAC 的 PICTURE、MKV 的图片附件）。
pub fn has_cover(path: &Path, ext: &str) -> bool {
    let ext = normalize_ext(ext);
    match ext.as_str() {
        ".mp4" | ".m4v" | ".mov" => return mp4_file_has_covr(path),
        ".mkv" | ".webm" | ".mka" => return mkv_cover_count(path) > 0,
        ".avi" => return avi_has_cover(path),
        _ => {}
    }
    let Ok(bytes) = std::fs::read(path) else { return false };
    match ext.as_str() {
        ".mp3" => id3_has_apic(&bytes, 0),
        ".wav" => wav_id3_chunk(&bytes)
            .map(|(_, start)| id3_has_apic(&bytes, start))
            .unwrap_or(false),
        ".m4a" | ".m4b" => mp4_has_covr(&bytes),
        ".flac" => flac_has_picture(&bytes),
        ".ogg" | ".oga" | ".opus" => read_ogg_cover_bytes(&bytes).is_some(),
        _ => false,
    }
}

/// 删除内嵌封面，返回删除的封面数量。
pub fn remove_cover(path: &Path, ext: &str) -> Result<usize, String> {
    let ext = normalize_ext(ext);
    if !audio_supported(&ext) {
        return Err(format!("暂不支持的媒体格式：{ext}"));
    }
    match ext.as_str() {
        ".mp4" | ".m4v" | ".mov" => return remove_mp4_file_covr(path),
        ".mkv" | ".webm" | ".mka" => return remove_mkv_cover(path),
        ".avi" => return remove_avi_cover(path),
        ".ogg" | ".oga" | ".opus" => return remove_ogg_cover(path),
        _ => {}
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

// ---------- 通用文件辅助 ----------

fn io_err(e: std::io::Error) -> String {
    format!("文件读写失败：{e}")
}

fn read_file_range(file: &mut std::fs::File, start: u64, len: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; len];
    file.seek(SeekFrom::Start(start)).map_err(io_err)?;
    file.read_exact(&mut buf).map_err(io_err)?;
    Ok(buf)
}

// ---------- MP4 / MOV 视频（流式读取 moov 原子） ----------

#[derive(Clone, Copy, Debug)]
struct Mp4Atom {
    kind: [u8; 4],
    start: u64,
    end: u64,
}

fn scan_mp4_atoms(file: &mut std::fs::File, start: u64, end: u64) -> Result<Vec<Mp4Atom>, String> {
    let mut out = Vec::new();
    let mut pos = start;
    while pos + 8 <= end {
        file.seek(SeekFrom::Start(pos)).map_err(io_err)?;
        let mut head = [0u8; 16];
        file.read_exact(&mut head[..8]).map_err(io_err)?;
        let size32 = u32::from_be_bytes(head[0..4].try_into().unwrap()) as u64;
        let kind: [u8; 4] = head[4..8].try_into().unwrap();
        let atom_end = if size32 == 1 {
            if pos + 16 > end {
                break;
            }
            file.read_exact(&mut head[8..16]).map_err(io_err)?;
            let big = u64::from_be_bytes(head[8..16].try_into().unwrap());
            pos.saturating_add(big)
        } else if size32 == 0 {
            end
        } else if size32 >= 8 {
            pos.saturating_add(size32)
        } else {
            break;
        };
        let atom_end = atom_end.min(end);
        if atom_end <= pos {
            break;
        }
        out.push(Mp4Atom { kind, start: pos, end: atom_end });
        pos = atom_end;
    }
    Ok(out)
}

/// 只读取 moov 原子内容（MP4/MOV 的视频数据在 mdat 里，不需要整文件读入内存）。
fn read_moov_bytes(path: &Path) -> Result<(Vec<u8>, u64, u64), String> {
    let mut file = std::fs::File::open(path).map_err(io_err)?;
    let file_len = file.metadata().map_err(io_err)?.len();
    let atoms = scan_mp4_atoms(&mut file, 0, file_len)?;
    let moov = atoms
        .iter()
        .find(|a| &a.kind == b"moov")
        .ok_or("MP4/MOV 缺少 moov 原子")?;
    let len = moov.end.saturating_sub(moov.start) as usize;
    if len > 96 * 1024 * 1024 {
        return Err("moov 原子超过 96MB，暂不支持编辑".into());
    }
    let bytes = read_file_range(&mut file, moov.start, len)?;
    Ok((bytes, moov.start, file_len))
}

/// 把新的 moov 写回原位置；如果 moov 长度变化，按块前后移动 mdat 等尾部数据。
fn write_moov_back(
    path: &Path,
    moov_start: u64,
    old_moov_len: u64,
    file_len: u64,
    new_moov: &[u8],
) -> Result<(), String> {
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(io_err)?;
    let delta = new_moov.len() as i64 - old_moov_len as i64;
    let tail_start = moov_start + old_moov_len;
    if delta != 0 && tail_start < file_len {
        let chunk = 4 * 1024 * 1024u64;
        if delta > 0 {
            let d = delta as u64;
            let mut remaining = file_len - tail_start;
            let mut buf = vec![0u8; remaining.min(chunk) as usize];
            while remaining > 0 {
                let n = remaining.min(chunk);
                let src = tail_start + (remaining - n);
                let buf = &mut buf[..n as usize];
                f.seek(SeekFrom::Start(src)).map_err(io_err)?;
                f.read_exact(buf).map_err(io_err)?;
                f.seek(SeekFrom::Start(src + d)).map_err(io_err)?;
                f.write_all(buf).map_err(io_err)?;
                remaining -= n;
            }
        } else {
            let d = (-delta) as u64;
            let mut pos = tail_start;
            let mut buf = vec![0u8; (file_len - tail_start).min(chunk) as usize];
            while pos < file_len {
                let n = (file_len - pos).min(chunk);
                let buf = &mut buf[..n as usize];
                f.seek(SeekFrom::Start(pos)).map_err(io_err)?;
                f.read_exact(buf).map_err(io_err)?;
                f.seek(SeekFrom::Start(pos - d)).map_err(io_err)?;
                f.write_all(buf).map_err(io_err)?;
                pos += n;
            }
        }
    }
    f.seek(SeekFrom::Start(moov_start)).map_err(io_err)?;
    f.write_all(new_moov).map_err(io_err)?;
    let final_len = (file_len as i64 + delta).max(0) as u64;
    f.set_len(final_len).map_err(io_err)?;
    f.flush().map_err(io_err)?;
    Ok(())
}

/// moov 在 mdat 之前（faststart）时，moov 变长/变短会让 mdat 整体移动，
/// 必须同步修正 stco / co64 里记录的绝对块偏移，否则播放器会读到错位的数据。
fn patch_mp4_chunk_offsets(bytes: &mut [u8], start: usize, end: usize, threshold_old_abs: u64, delta: i64) {
    let mut pos = start;
    while pos + 8 <= end {
        let Some((cs, ce)) = atom_range(bytes, pos, end) else { break };
        if cs < pos || ce <= pos || ce > bytes.len() {
            break;
        }
        let kind: [u8; 4] = match bytes[pos + 4..pos + 8].try_into() {
            Ok(k) => k,
            Err(_) => break,
        };
        match &kind {
            b"stco" => {
                let cnt_pos = cs + 4;
                if cnt_pos + 4 <= ce {
                    let count = u32::from_be_bytes(bytes[cnt_pos..cnt_pos + 4].try_into().unwrap()) as usize;
                    let mut p = cnt_pos + 4;
                    for _ in 0..count {
                        if p + 4 > ce {
                            break;
                        }
                        let old = u32::from_be_bytes(bytes[p..p + 4].try_into().unwrap()) as u64;
                        if old >= threshold_old_abs {
                            let nv = (old as i64 + delta).max(0) as u64;
                            if nv <= u32::MAX as u64 {
                                bytes[p..p + 4].copy_from_slice(&(nv as u32).to_be_bytes());
                            }
                        }
                        p += 4;
                    }
                }
            }
            b"co64" => {
                let cnt_pos = cs + 4;
                if cnt_pos + 4 <= ce {
                    let count = u32::from_be_bytes(bytes[cnt_pos..cnt_pos + 4].try_into().unwrap()) as usize;
                    let mut p = cnt_pos + 4;
                    for _ in 0..count {
                        if p + 8 > ce {
                            break;
                        }
                        let old = u64::from_be_bytes(bytes[p..p + 8].try_into().unwrap());
                        if old >= threshold_old_abs {
                            let nv = (old as i64 + delta).max(0) as u64;
                            bytes[p..p + 8].copy_from_slice(&nv.to_be_bytes());
                        }
                        p += 8;
                    }
                }
            }
            b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"edts" | b"dinf" | b"udta" | b"tref" | b"mvex" => {
                patch_mp4_chunk_offsets(bytes, cs, ce, threshold_old_abs, delta);
            }
            _ => {}
        }
        if ce <= pos {
            break;
        }
        pos = ce;
    }
}

/// 把编辑后的 moov 写回文件，并在长度变化时修正块偏移与尾部数据位置。
fn write_edited_moov(
    path: &Path,
    mut moov: Vec<u8>,
    moov_start: u64,
    old_len: u64,
    file_len: u64,
) -> Result<(), String> {
    let delta = moov.len() as i64 - old_len as i64;
    if delta != 0 {
        let threshold = moov_start + old_len;
        if let Some((cs, ce)) = find_atom(&moov, 0, moov.len(), b"moov") {
            let cs = cs.min(moov.len());
            let ce = ce.min(moov.len());
            patch_mp4_chunk_offsets(&mut moov, cs, ce, threshold, delta);
        }
    }
    write_moov_back(path, moov_start, old_len, file_len, &moov)
}

fn read_mp4_file(path: &Path) -> Result<Vec<AudioTag>, String> {
    let (moov, _, _) = read_moov_bytes(path)?;
    Ok(read_mp4(&moov))
}

fn edit_mp4_file(path: &Path, sets: &[(String, String)], deletes: &[String]) -> Result<usize, String> {
    let (mut moov, moov_start, file_len) = read_moov_bytes(path)?;
    let old_len = moov.len() as u64;
    let touched = edit_mp4(&mut moov, sets, deletes)?;
    if touched > 0 {
        write_edited_moov(path, moov, moov_start, old_len, file_len)?;
    }
    Ok(touched)
}

fn mp4_file_has_covr(path: &Path) -> bool {
    match read_moov_bytes(path) {
        Ok((moov, _, _)) => mp4_has_covr(&moov),
        Err(_) => false,
    }
}

fn remove_mp4_file_covr(path: &Path) -> Result<usize, String> {
    let (mut moov, moov_start, file_len) = read_moov_bytes(path)?;
    let old_len = moov.len() as u64;
    let removed = strip_mp4_covr(&mut moov)?;
    if removed > 0 {
        write_edited_moov(path, moov, moov_start, old_len, file_len)?;
    }
    Ok(removed)
}

// ---------- Matroska / WebM（MKV）流式标签读写 ----------

const MKV_SEGMENT: u32 = 0x1853_8067;
const MKV_SEEKHEAD: u32 = 0x114D_9B74;
const MKV_INFO: u32 = 0x1549_A966;
const MKV_TRACKS: u32 = 0x1654_AE6B;
const MKV_CLUSTER: u32 = 0x1F43_B675;
const MKV_CUES: u32 = 0x1C53_BB6B;
const MKV_ATTACHMENTS: u32 = 0x1941_A469;
const MKV_CHAPTERS: u32 = 0x1043_A770;
const MKV_TAGS: u32 = 0x1254_C367;

fn parse_ebml_id(buf: &[u8], pos: usize) -> Option<(u32, usize)> {
    let first = *buf.get(pos)?;
    if first == 0 {
        return None;
    }
    let len = (first.leading_zeros() as usize) + 1;
    if len > 4 || pos + len > buf.len() {
        return None;
    }
    let mut id = 0u32;
    for i in 0..len {
        id = (id << 8) | buf[pos + i] as u32;
    }
    Some((id, len))
}

/// 解析 EBML 可变长度大小；返回 `(Some(size) | None=未知大小, 字段字节数)`。
fn parse_ebml_size(buf: &[u8], pos: usize) -> Option<(Option<u64>, usize)> {
    let first = *buf.get(pos)?;
    if first == 0 {
        return None;
    }
    let len = (first.leading_zeros() as usize) + 1;
    if len > 8 || pos + len > buf.len() {
        return None;
    }
    let mask = if len >= 8 { 0u8 } else { ((1u16 << (8 - len)) - 1) as u8 };
    let mut value = (first & mask) as u64;
    for i in 1..len {
        value = (value << 8) | buf[pos + i] as u64;
    }
    let unknown_marker = (1u64 << (7 * len)) - 1;
    if value == unknown_marker {
        Some((None, len))
    } else {
        Some((Some(value), len))
    }
}

#[derive(Clone, Copy, Debug)]
struct EbmlHeader {
    id: u32,
    start: u64,
    data_start: u64,
    size: Option<u64>,
    end: u64,
    size_offset: u64,
    size_len: usize,
}

fn read_ebml_header(file: &mut std::fs::File, pos: u64, file_len: u64) -> Option<EbmlHeader> {
    if pos >= file_len {
        return None;
    }
    file.seek(SeekFrom::Start(pos)).ok()?;
    let max = ((file_len - pos) as usize).min(12);
    let mut hdr = [0u8; 12];
    file.read_exact(&mut hdr[..max]).ok()?;
    let (id, id_len) = parse_ebml_id(&hdr[..max], 0)?;
    let (size, size_len) = parse_ebml_size(&hdr[..max], id_len)?;
    let data_start = pos + (id_len + size_len) as u64;
    let end = match size {
        Some(s) => data_start.saturating_add(s).min(file_len),
        None => file_len,
    };
    Some(EbmlHeader {
        id,
        start: pos,
        data_start,
        size,
        end,
        size_offset: pos + id_len as u64,
        size_len,
    })
}

fn is_mkv_level1_id(id: u32) -> bool {
    matches!(
        id,
        MKV_SEEKHEAD | MKV_INFO | MKV_TRACKS | MKV_CLUSTER | MKV_CUES | MKV_ATTACHMENTS | MKV_CHAPTERS | MKV_TAGS
    )
}

/// 未知大小的 Cluster 只能靠遇到下一个一级元素来判断结束，这里逐个跳子元素。
fn skip_mkv_unknown(file: &mut std::fs::File, el: &EbmlHeader, file_len: u64) -> u64 {
    if el.size.is_some() {
        return el.end;
    }
    if el.id == MKV_SEGMENT {
        return file_len;
    }
    let mut cur = el.data_start;
    let mut guard = 0usize;
    while cur < file_len && guard < 500_000 {
        guard += 1;
        let Some(child) = read_ebml_header(file, cur, file_len) else {
            return file_len;
        };
        if is_mkv_level1_id(child.id) {
            return cur;
        }
        let next = if child.size.is_some() {
            child.end
        } else {
            skip_mkv_unknown(file, &child, file_len)
        };
        if next <= cur {
            return file_len;
        }
        cur = next;
    }
    file_len
}

fn mkv_segment_header(file: &mut std::fs::File, file_len: u64) -> Option<EbmlHeader> {
    let mut cur = 0u64;
    let mut guard = 0usize;
    while cur < file_len && guard < 64 {
        guard += 1;
        let hdr = read_ebml_header(file, cur, file_len)?;
        if hdr.id == MKV_SEGMENT {
            return Some(hdr);
        }
        if hdr.size.is_none() || hdr.end <= cur {
            return None;
        }
        cur = hdr.end;
    }
    None
}

fn scan_mkv_segment_children(file: &mut std::fs::File, seg: &EbmlHeader, file_len: u64) -> Vec<EbmlHeader> {
    let limit = if seg.size.is_some() { seg.end } else { file_len };
    let mut out = Vec::new();
    let mut cur = seg.data_start;
    let mut guard = 0usize;
    while cur < limit && guard < 500_000 {
        guard += 1;
        let Some(child) = read_ebml_header(file, cur, limit) else {
            break;
        };
        let next = if child.size.is_some() {
            child.end
        } else {
            skip_mkv_unknown(file, &child, limit)
        };
        out.push(child);
        if next <= cur {
            break;
        }
        cur = next;
    }
    out
}

fn read_ebml_payload(file: &mut std::fs::File, el: &EbmlHeader, cap: usize) -> Result<Vec<u8>, String> {
    if el.size.is_none() {
        return Err("元素大小未知".into());
    }
    let len = el.end.saturating_sub(el.data_start) as usize;
    if len > cap {
        return Err("标签数据过大".into());
    }
    read_file_range(file, el.data_start, len)
}

fn collect_mkv_simple_tags(payload: &[u8], start: usize, end: usize, out: &mut Vec<(String, String)>) {
    let mut pos = start;
    while pos < end {
        let Some((id, id_len)) = parse_ebml_id(payload, pos) else { break };
        let Some((size, size_len)) = parse_ebml_size(payload, pos + id_len) else { break };
        let Some(size) = size else { break };
        let data_start = pos + id_len + size_len;
        let data_end = data_start.saturating_add(size as usize).min(end);
        if data_start > end {
            break;
        }
        if id == 0x67C8 {
            let mut name = String::new();
            let mut value = String::new();
            let mut cpos = data_start;
            while cpos < data_end {
                let Some((cid, clen)) = parse_ebml_id(payload, cpos) else { break };
                let Some((csize, cslen)) = parse_ebml_size(payload, cpos + clen) else { break };
                let Some(csize) = csize else { break };
                let cs = cpos + clen + cslen;
                let ce = cs.saturating_add(csize as usize).min(data_end);
                if cs > data_end {
                    break;
                }
                match cid {
                    0x45A3 => {
                        name = String::from_utf8_lossy(&payload[cs..ce])
                            .trim_end_matches('\0')
                            .to_string()
                    }
                    0x4487 => {
                        value = String::from_utf8_lossy(&payload[cs..ce])
                            .trim_end_matches('\0')
                            .to_string()
                    }
                    0x67C8 => collect_mkv_simple_tags(payload, cpos, ce, out),
                    _ => {}
                }
                if ce <= cpos {
                    break;
                }
                cpos = ce;
            }
            if !name.is_empty() && !value.is_empty() && !name.eq_ignore_ascii_case("cover") {
                out.push((name, value));
            }
        }
        pos = data_end.max(pos + id_len + size_len);
    }
}

fn parse_mkv_tag_pairs(payload: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < payload.len() {
        let Some((id, id_len)) = parse_ebml_id(payload, pos) else { break };
        let Some((size, size_len)) = parse_ebml_size(payload, pos + id_len) else { break };
        let Some(size) = size else { break };
        let data_start = pos + id_len + size_len;
        let data_end = data_start.saturating_add(size as usize).min(payload.len());
        if data_start > payload.len() {
            break;
        }
        if id == 0x7373 {
            collect_mkv_simple_tags(payload, data_start, data_end, &mut out);
        }
        pos = data_end.max(pos + id_len + size_len);
    }
    out
}

fn mkv_name_for(field: &str) -> String {
    match canon(field).as_str() {
        "title" => "TITLE".into(),
        "artist" => "ARTIST".into(),
        "album" => "ALBUM".into(),
        "album_artist" => "ALBUM_ARTIST".into(),
        "year" => "DATE_RELEASED".into(),
        "track" => "PART_NUMBER".into(),
        "genre" => "GENRE".into(),
        "comment" => "COMMENT".into(),
        "composer" => "COMPOSER".into(),
        "disc" => "DISC".into(),
        "copyright" => "COPYRIGHT".into(),
        "encoder" => "ENCODER".into(),
        "lyricist" => "LYRICIST".into(),
        "description" => "DESCRIPTION".into(),
        "director" => "DIRECTOR".into(),
        "bpm" => "BPM".into(),
        "isrc" => "ISRC".into(),
        "language" => "LANGUAGE".into(),
        other => other.to_ascii_uppercase(),
    }
}

fn encode_ebml_size_width(value: u64, width: usize) -> Option<Vec<u8>> {
    if width == 0 || width > 8 {
        return None;
    }
    let max_known = if width == 8 {
        (1u64 << 56) - 2
    } else {
        (1u64 << (7 * width)) - 2
    };
    if value > max_known {
        return None;
    }
    let mut bytes = vec![0u8; width];
    let mut v = value;
    for i in (0..width).rev() {
        bytes[i] = (v & 0xFF) as u8;
        v >>= 8;
    }
    bytes[0] |= 1u8 << (8 - width);
    Some(bytes)
}

fn ebml_id_bytes(id: u32) -> Vec<u8> {
    if id > 0x00FF_FFFF {
        id.to_be_bytes().to_vec()
    } else if id > 0x0000_FFFF {
        vec![(id >> 16) as u8, (id >> 8) as u8, id as u8]
    } else if id > 0x0000_00FF {
        vec![(id >> 8) as u8, id as u8]
    } else {
        vec![id as u8]
    }
}

fn ebml_element(id: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = ebml_id_bytes(id);
    let size = payload.len() as u64;
    // 8 字节 vint 长度编码：0x01 后跟 7 字节大端数值（可表示到 2^56-1）。
    out.push(0x01);
    out.extend_from_slice(&size.to_be_bytes()[1..]);
    out.extend_from_slice(payload);
    out
}

fn mkv_simple_tag(name: &str, value: &str) -> Vec<u8> {
    let mut inner = Vec::new();
    inner.extend_from_slice(&ebml_element(0x45A3, name.as_bytes()));
    inner.extend_from_slice(&ebml_element(0x4487, value.as_bytes()));
    ebml_element(0x67C8, &inner)
}

fn build_mkv_tags_element(entries: &[(String, String)]) -> Vec<u8> {
    let mut tag_body = Vec::new();
    tag_body.extend_from_slice(&ebml_element(0x63C0, &[])); // Targets（空 = 全局）
    for (name, value) in entries {
        tag_body.extend_from_slice(&mkv_simple_tag(name, value));
    }
    let tag = ebml_element(0x7373, &tag_body);
    ebml_element(MKV_TAGS, &tag)
}

#[derive(Clone)]
struct MkvAttachment {
    el: EbmlHeader,
    mime: String,
    file_name: String,
    data_start: Option<u64>,
    data_len: u64,
}

impl MkvAttachment {
    fn is_image(&self) -> bool {
        if self.mime.to_ascii_lowercase().starts_with("image/") {
            return true;
        }
        let n = self.file_name.to_ascii_lowercase();
        [".jpg", ".jpeg", ".png", ".webp", ".bmp", ".gif"]
            .iter()
            .any(|ext| n.ends_with(ext))
    }
}

fn scan_mkv_attachments(file: &mut std::fs::File, attachments: &EbmlHeader) -> Result<Vec<MkvAttachment>, String> {
    if attachments.size.is_none() {
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    let mut cur = attachments.data_start;
    let mut guard = 0usize;
    while cur < attachments.end && guard < 100_000 {
        guard += 1;
        let Some(child) = read_ebml_header(file, cur, attachments.end) else { break };
        if child.size.is_none() || child.end <= cur {
            break;
        }
        if child.id == 0x61A7 {
            let mut mime = String::new();
            let mut file_name = String::new();
            let mut data_start = None;
            let mut data_len = 0u64;
            let mut cpos = child.data_start;
            while cpos < child.end {
                let Some(inner) = read_ebml_header(file, cpos, child.end) else { break };
                let Some(inner_size) = inner.size else { break };
                match inner.id {
                    0x4660 => {
                        let n = inner.end.saturating_sub(inner.data_start) as usize;
                        if n <= 1024 {
                            mime = String::from_utf8_lossy(&read_file_range(file, inner.data_start, n)?)
                                .trim_end_matches('\0')
                                .to_string();
                        }
                    }
                    0x466E => {
                        let n = inner.end.saturating_sub(inner.data_start) as usize;
                        if n <= 4096 {
                            file_name = String::from_utf8_lossy(&read_file_range(file, inner.data_start, n)?)
                                .trim_end_matches('\0')
                                .to_string();
                        }
                    }
                    0x465C => {
                        data_len = inner_size;
                        data_start = Some(inner.data_start);
                    }
                    _ => {}
                }
                if inner.end <= cpos {
                    break;
                }
                cpos = inner.end;
            }
            out.push(MkvAttachment { el: child, mime, file_name, data_start, data_len });
        }
        cur = child.end;
    }
    Ok(out)
}

fn read_mkv_file(path: &Path) -> Result<Vec<AudioTag>, String> {
    let mut file = std::fs::File::open(path).map_err(io_err)?;
    let file_len = file.metadata().map_err(io_err)?.len();
    let Some(seg) = mkv_segment_header(&mut file, file_len) else {
        return Ok(vec![]);
    };
    let children = scan_mkv_segment_children(&mut file, &seg, file_len);
    let mut tags = Vec::new();
    for child in &children {
        if child.id == MKV_INFO && child.size.is_some() {
            // Segment Info 里的 Title（0x7BA9）也是正式标题（ffmpeg 默认把 title 写在这里）。
            if let Ok(payload) = read_ebml_payload(&mut file, child, 1024 * 1024) {
                if let Some(title) = mkv_info_title(&payload) {
                    tags.push(AudioTag { name: "title".into(), value: title });
                }
            }
        } else if child.id == MKV_TAGS && child.size.is_some() {
            let payload = read_ebml_payload(&mut file, child, 32 * 1024 * 1024)?;
            for (name, value) in parse_mkv_tag_pairs(&payload) {
                let field = canon(&name);
                if !field.is_empty() {
                    tags.push(AudioTag { name: field, value });
                }
            }
        } else if child.id == MKV_ATTACHMENTS && child.size.is_some() {
            let list = scan_mkv_attachments(&mut file, child)?;
            if let Some(first) = list.iter().find(|a| a.is_image()) {
                tags.push(AudioTag {
                    name: "cover".into(),
                    value: format!("(内嵌图片，{} 字节)", first.data_len),
                });
            }
        }
    }
    Ok(tags)
}

fn mkv_cover_count(path: &Path) -> usize {
    let Ok(mut file) = std::fs::File::open(path) else { return 0 };
    let Ok(file_len) = file.metadata().map(|m| m.len()) else { return 0 };
    let Some(seg) = mkv_segment_header(&mut file, file_len) else { return 0 };
    let children = scan_mkv_segment_children(&mut file, &seg, file_len);
    let mut count = 0usize;
    for child in &children {
        if child.id == MKV_ATTACHMENTS && child.size.is_some() {
            if let Ok(list) = scan_mkv_attachments(&mut file, child) {
                count += list.iter().filter(|a| a.is_image()).count();
            }
        }
    }
    count
}

fn void_header_for_total(total_len: u64) -> Option<Vec<u8>> {
    if total_len < 2 {
        return None;
    }
    for width in 1usize..=8 {
        let header_len = 1 + width as u64;
        if header_len > total_len {
            continue;
        }
        let content_len = total_len - header_len;
        if let Some(size_bytes) = encode_ebml_size_width(content_len, width) {
            let mut out = vec![0xECu8];
            out.extend_from_slice(&size_bytes);
            return Some(out);
        }
    }
    None
}

fn encode_uint_width(value: u64, width: usize) -> Option<Vec<u8>> {
    if width == 0 || width > 8 {
        return None;
    }
    if width < 8 && value >= (1u64 << (8 * width)) {
        return None;
    }
    let mut out = vec![0u8; width];
    let mut v = value;
    for i in (0..width).rev() {
        out[i] = (v & 0xFF) as u8;
        v >>= 8;
    }
    if v != 0 {
        return None;
    }
    Some(out)
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// EBML 元素的 CRC-32（ID 0xBF）是它的第一个子元素；修改父元素内容后重新计算（小端 4 字节）。
fn refresh_ebml_crc(payload: &mut [u8]) {
    if payload.len() < 2 {
        return;
    }
    let Some((id, ilen)) = parse_ebml_id(payload, 0) else { return };
    if id != 0xBF {
        return;
    }
    let Some((sz, slen)) = parse_ebml_size(payload, ilen) else { return };
    let Some(sz) = sz else { return };
    if sz != 4 {
        return;
    }
    let start = ilen + slen;
    let end = start + 4;
    if end > payload.len() {
        return;
    }
    let crc = crc32_ieee(&payload[end..]);
    payload[start..end].copy_from_slice(&crc.to_le_bytes());
}

fn find_ebml_child_range(payload: &[u8], want: u32) -> Option<(usize, usize)> {
    let mut pos = 0usize;
    while pos < payload.len() {
        let (id, ilen) = parse_ebml_id(payload, pos)?;
        let (sz, slen) = parse_ebml_size(payload, pos + ilen)?;
        let sz = sz?;
        let ds = pos + ilen + slen;
        let de = ds.saturating_add(sz as usize).min(payload.len());
        if ds > payload.len() {
            break;
        }
        if id == want {
            return Some((pos, de));
        }
        pos = de.max(pos + ilen + slen);
    }
    None
}

fn mkv_info_title(payload: &[u8]) -> Option<String> {
    let mut pos = 0usize;
    while pos < payload.len() {
        let (id, ilen) = parse_ebml_id(payload, pos)?;
        let (sz, slen) = parse_ebml_size(payload, pos + ilen)?;
        let sz = sz?;
        let ds = pos + ilen + slen;
        let de = ds.saturating_add(sz as usize).min(payload.len());
        if ds > payload.len() {
            break;
        }
        if id == 0x7BA9 {
            let text = String::from_utf8_lossy(&payload[ds..de])
                .trim_end_matches('\0')
                .trim()
                .to_string();
            if !text.is_empty() {
                return Some(text);
            }
        }
        pos = de.max(pos + ilen + slen);
    }
    None
}

/// 更新 SeekHead 里所有指向 `anchor_end` 之后元素的 SeekPosition。
fn patch_seek_head(
    payload: &mut [u8],
    anchor_end_abs: u64,
    delta: i64,
    seg_data_start: u64,
) -> Result<(), String> {
    let mut pos = 0usize;
    while pos < payload.len() {
        let Some((id, ilen)) = parse_ebml_id(payload, pos) else { break };
        let Some((sz, slen)) = parse_ebml_size(payload, pos + ilen) else { break };
        let Some(sz) = sz else { break };
        let ds = pos + ilen + slen;
        let de = ds.saturating_add(sz as usize).min(payload.len());
        if ds > payload.len() {
            break;
        }
        if id == 0x4DBB {
            let mut p = ds;
            while p < de {
                let Some((cid, cl)) = parse_ebml_id(payload, p) else { break };
                let Some((csz, csl)) = parse_ebml_size(payload, p + cl) else { break };
                let Some(csz) = csz else { break };
                let cds = p + cl + csl;
                let cde = cds.saturating_add(csz as usize).min(de);
                if cds > de {
                    break;
                }
                if cid == 0x53AC {
                    let old_pos = payload[cds..cde].iter().fold(0u64, |a, b| (a << 8) | *b as u64);
                    let abs = seg_data_start.saturating_add(old_pos);
                    let new_abs = if abs >= anchor_end_abs {
                        (abs as i64 + delta).max(0) as u64
                    } else {
                        abs
                    };
                    let new_pos = new_abs.saturating_sub(seg_data_start);
                    let bytes = encode_uint_width(new_pos, cde - cds)
                        .ok_or("SeekHead 偏移超出原有编码宽度")?;
                    payload[cds..cde].copy_from_slice(&bytes);
                }
                if cde <= p {
                    break;
                }
                p = cde;
            }
        }
        if de <= pos {
            break;
        }
        pos = de;
    }
    refresh_ebml_crc(payload);
    Ok(())
}

/// 更新 Cues 里所有 CueClusterPosition（0xF1）指向的簇位置。
fn patch_cues(
    payload: &mut [u8],
    anchor_end_abs: u64,
    delta: i64,
    seg_data_start: u64,
) -> Result<(), String> {
    let mut pos = 0usize;
    while pos < payload.len() {
        let Some((id, ilen)) = parse_ebml_id(payload, pos) else { break };
        let Some((sz, slen)) = parse_ebml_size(payload, pos + ilen) else { break };
        let Some(sz) = sz else { break };
        let ds = pos + ilen + slen;
        let de = ds.saturating_add(sz as usize).min(payload.len());
        if ds > payload.len() {
            break;
        }
        if id == 0xF1 {
            let old_pos = payload[ds..de].iter().fold(0u64, |a, b| (a << 8) | *b as u64);
            let abs = seg_data_start.saturating_add(old_pos);
            let new_abs = if abs >= anchor_end_abs {
                (abs as i64 + delta).max(0) as u64
            } else {
                abs
            };
            let new_pos = new_abs.saturating_sub(seg_data_start);
            let bytes = encode_uint_width(new_pos, de - ds).ok_or("Cues 偏移超出原有编码宽度")?;
            payload[ds..de].copy_from_slice(&bytes);
        } else if id == 0xBB || id == 0xB7 {
            patch_cues(&mut payload[ds..de], anchor_end_abs, delta, seg_data_start)?;
        }
        if de <= pos {
            break;
        }
        pos = de;
    }
    refresh_ebml_crc(payload);
    Ok(())
}

/// 把 [tail_start, file_len) 整体移动 delta 字节（正数向右，负数向左），用于在文件中间插入/替换变长内容。
fn shift_file_tail(file: &mut std::fs::File, tail_start: u64, file_len: u64, delta: i64) -> Result<(), String> {
    if delta == 0 || tail_start >= file_len {
        return Ok(());
    }
    let chunk = 4 * 1024 * 1024u64;
    if delta > 0 {
        let d = delta as u64;
        let mut remaining = file_len - tail_start;
        let mut buf = vec![0u8; remaining.min(chunk) as usize];
        while remaining > 0 {
            let n = remaining.min(chunk);
            let src = tail_start + (remaining - n);
            let buf = &mut buf[..n as usize];
            file.seek(SeekFrom::Start(src)).map_err(io_err)?;
            file.read_exact(buf).map_err(io_err)?;
            file.seek(SeekFrom::Start(src + d)).map_err(io_err)?;
            file.write_all(buf).map_err(io_err)?;
            remaining -= n;
        }
    } else {
        let d = (-delta) as u64;
        let mut pos = tail_start;
        let mut buf = vec![0u8; (file_len - tail_start).min(chunk) as usize];
        while pos < file_len {
            let n = (file_len - pos).min(chunk);
            let buf = &mut buf[..n as usize];
            file.seek(SeekFrom::Start(pos)).map_err(io_err)?;
            file.read_exact(buf).map_err(io_err)?;
            file.seek(SeekFrom::Start(pos - d)).map_err(io_err)?;
            file.write_all(buf).map_err(io_err)?;
            pos += n;
        }
    }
    Ok(())
}

fn edit_mkv_file(path: &Path, sets: &[(String, String)], deletes: &[String]) -> Result<usize, String> {
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(io_err)?;
    let file_len = file.metadata().map_err(io_err)?.len();
    let Some(seg) = mkv_segment_header(&mut file, file_len) else {
        return Err("不是有效的 MKV / WEBM 文件（缺少 Segment）".into());
    };
    let children = scan_mkv_segment_children(&mut file, &seg, file_len);
    let tag_elements: Vec<EbmlHeader> = children
        .iter()
        .filter(|c| c.id == MKV_TAGS && c.size.is_some())
        .cloned()
        .collect();
    let mut pairs: Vec<(String, String)> = Vec::new();
    for el in &tag_elements {
        let payload = read_ebml_payload(&mut file, el, 64 * 1024 * 1024)?;
        pairs.extend(parse_mkv_tag_pairs(&payload));
    }
    let mut touched = 0usize;
    let mut handled: Vec<String> = Vec::new();
    let mut kept: Vec<(String, String)> = Vec::new();
    for (name, value) in pairs {
        let field = canon(&name);
        if !field.is_empty() && deletes.iter().any(|d| same_field(d, &field)) {
            touched += 1;
            continue;
        }
        if let Some((_, new_value)) = sets.iter().find(|(k, _)| same_field(k, &field)) {
            if handled.iter().any(|h| same_field(h, &field)) {
                continue;
            }
            kept.push((name, new_value.clone()));
            handled.push(field);
            touched += 1;
            continue;
        }
        kept.push((name, value));
    }
    for (name, value) in sets {
        if handled.iter().any(|h| same_field(h, name)) {
            continue;
        }
        kept.push((mkv_name_for(name), value.clone()));
        handled.push(name.clone());
        touched += 1;
    }
    if touched == 0 {
        return Ok(0);
    }
    let new_tags = build_mkv_tags_element(&kept);
    let first_cluster_pos = children
        .iter()
        .find(|c| c.id == MKV_CLUSTER)
        .map(|c| c.start)
        .unwrap_or(file_len);
    // 找到第一个 Cluster 之前的 Tags 作为锚点（ffmpeg 等播放器只顺序读取到第一个 Cluster 为止）；
    // 没有的话就插到第一个 Cluster 之前。
    let pre_tags = children
        .iter()
        .find(|c| c.id == MKV_TAGS && c.size.is_some() && c.start < first_cluster_pos)
        .cloned();
    let anchor = pre_tags.as_ref().map(|t| t.start).unwrap_or(first_cluster_pos);
    let old_anchor_len = pre_tags.as_ref().map(|t| t.end.saturating_sub(t.start)).unwrap_or(0);
    let anchor_end = anchor + old_anchor_len;
    let delta = new_tags.len() as i64 - old_anchor_len as i64;
    let seg_data_start = seg.data_start;

    // 先准备好要修改的 Info / SeekHead / Cues 内容（使用旧偏移 + delta 计算新偏移）。
    let mut overwrites: Vec<(u64, Vec<u8>)> = Vec::new();
    for child in &children {
        if child.size.is_none() {
            continue;
        }
        match child.id {
            MKV_INFO => {
                let touches_title = sets.iter().any(|(k, _)| canon(k) == "title")
                    || deletes.iter().any(|d| canon(d) == "title");
                if touches_title {
                    let mut payload = read_ebml_payload(&mut file, child, 16 * 1024 * 1024)?;
                    if let Some((ts, te)) = find_ebml_child_range(&payload, 0x7BA9) {
                        let total = (te - ts) as u64;
                        if let Some(hdr) = void_header_for_total(total) {
                            for b in &mut payload[ts..te] {
                                *b = 0;
                            }
                            payload[ts..ts + hdr.len()].copy_from_slice(&hdr);
                            refresh_ebml_crc(&mut payload);
                            let new_abs = if child.data_start >= anchor_end {
                                (child.data_start as i64 + delta).max(0) as u64
                            } else {
                                child.data_start
                            };
                            overwrites.push((new_abs, payload));
                        }
                    }
                }
            }
            MKV_SEEKHEAD => {
                let mut payload = read_ebml_payload(&mut file, child, 16 * 1024 * 1024)?;
                patch_seek_head(&mut payload, anchor_end, delta, seg_data_start)?;
                let new_abs = if child.data_start >= anchor_end {
                    (child.data_start as i64 + delta).max(0) as u64
                } else {
                    child.data_start
                };
                overwrites.push((new_abs, payload));
            }
            MKV_CUES => {
                let mut payload = read_ebml_payload(&mut file, child, 256 * 1024 * 1024)?;
                patch_cues(&mut payload, anchor_end, delta, seg_data_start)?;
                let new_abs = if child.data_start >= anchor_end {
                    (child.data_start as i64 + delta).max(0) as u64
                } else {
                    child.data_start
                };
                overwrites.push((new_abs, payload));
            }
            _ => {}
        }
    }

    // 其它旧 Tags 元素（锚点本身以外的，例如位于 Cluster 之后的）原地改写成等长 Void。
    for el in &tag_elements {
        if Some(el.start) == pre_tags.as_ref().map(|t| t.start) {
            continue;
        }
        let total = el.end.saturating_sub(el.start);
        let header = void_header_for_total(total).ok_or("无法将旧 MKV 标签块置空")?;
        file.seek(SeekFrom::Start(el.start)).map_err(io_err)?;
        file.write_all(&header).map_err(io_err)?;
    }

    if delta != 0 {
        shift_file_tail(&mut file, anchor_end, file_len, delta)?;
    }
    file.seek(SeekFrom::Start(anchor)).map_err(io_err)?;
    file.write_all(&new_tags).map_err(io_err)?;
    let new_file_len = (file_len as i64 + delta).max(0) as u64;
    file.set_len(new_file_len).map_err(io_err)?;
    for (abs, bytes) in overwrites {
        if abs + bytes.len() as u64 <= new_file_len {
            file.seek(SeekFrom::Start(abs)).map_err(io_err)?;
            file.write_all(&bytes).map_err(io_err)?;
        }
    }
    if let Some(old_size) = seg.size {
        let new_size = (old_size as i64 + delta).max(0) as u64;
        let bytes = encode_ebml_size_width(new_size, seg.size_len)
            .ok_or("MKV 段大小超出可写范围")?;
        file.seek(SeekFrom::Start(seg.size_offset)).map_err(io_err)?;
        file.write_all(&bytes).map_err(io_err)?;
    }
    file.flush().map_err(io_err)?;
    Ok(touched)
}

fn remove_mkv_cover(path: &Path) -> Result<usize, String> {
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(io_err)?;
    let file_len = file.metadata().map_err(io_err)?.len();
    let Some(seg) = mkv_segment_header(&mut file, file_len) else { return Ok(0) };
    let children = scan_mkv_segment_children(&mut file, &seg, file_len);
    let mut removed = 0usize;
    for child in &children {
        if child.id == MKV_ATTACHMENTS && child.size.is_some() {
            let list = scan_mkv_attachments(&mut file, child)?;
            for att in list {
                if !att.is_image() {
                    continue;
                }
                let total = att.el.end.saturating_sub(att.el.start);
                let header = void_header_for_total(total).ok_or("无法置空 MKV 封面附件")?;
                file.seek(SeekFrom::Start(att.el.start)).map_err(io_err)?;
                file.write_all(&header).map_err(io_err)?;
                removed += 1;
            }
        }
    }
    if removed > 0 {
        file.flush().map_err(io_err)?;
    }
    Ok(removed)
}

// ---------- AVI（RIFF INFO + 内嵌 ID3） ----------

#[derive(Clone, Copy, Debug)]
struct RiffChunk {
    id: [u8; 4],
    start: u64,
    data_start: u64,
    size: u32,
    end: u64,
}

fn scan_riff_chunks(file: &mut std::fs::File, file_len: u64) -> Result<Vec<RiffChunk>, String> {
    let mut out = Vec::new();
    let mut pos = 12u64;
    while pos + 8 <= file_len {
        file.seek(SeekFrom::Start(pos)).map_err(io_err)?;
        let mut head = [0u8; 8];
        if file.read_exact(&mut head).is_err() {
            break;
        }
        let id: [u8; 4] = head[0..4].try_into().unwrap();
        let size = u32::from_le_bytes(head[4..8].try_into().unwrap());
        let data_start = pos + 8;
        if data_start > file_len {
            break;
        }
        let padded = size as u64 + (size as u64 & 1);
        let end = data_start.saturating_add(padded).min(file_len);
        out.push(RiffChunk { id, start: pos, data_start, size, end });
        let next = data_start + padded;
        if next <= pos {
            break;
        }
        pos = next;
    }
    Ok(out)
}

fn parse_riff_info(body: &[u8]) -> Vec<AudioTag> {
    let mut tags = Vec::new();
    for (id, data) in parse_riff_info_raw(body) {
        let value = String::from_utf8_lossy(&data).trim().to_string();
        if value.is_empty() {
            continue;
        }
        let name = String::from_utf8_lossy(&id).into_owned();
        let field = canon(&name);
        tags.push(AudioTag {
            name: if field.is_empty() { name } else { field },
            value,
        });
    }
    tags
}

fn parse_riff_info_raw(body: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= body.len() {
        let id: [u8; 4] = body[pos..pos + 4].try_into().unwrap();
        let size = u32::from_le_bytes(body[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let start = pos + 8;
        if start + size > body.len() {
            break;
        }
        let mut data = body[start..start + size].to_vec();
        while data.last() == Some(&0) {
            data.pop();
        }
        out.push((id, data));
        pos = start + size + (size & 1);
    }
    out
}

const RIFF_INFO_4CC: [(&str, &[u8; 4]); 14] = [
    ("title", b"INAM"),
    ("artist", b"IART"),
    ("album", b"IPRD"),
    ("album_artist", b"IAAR"),
    ("year", b"ICRD"),
    ("track", b"ITRK"),
    ("genre", b"IGNR"),
    ("comment", b"ICMT"),
    ("composer", b"IWRI"),
    ("copyright", b"ICOP"),
    ("encoder", b"ISFT"),
    ("disc", b"IDIS"),
    ("language", b"ILNG"),
    ("description", b"ISBJ"),
];

fn riff_info_4cc(field: &str) -> Option<[u8; 4]> {
    let c = canon(field);
    RIFF_INFO_4CC
        .iter()
        .find(|(k, _)| *k == c)
        .map(|(_, v)| **v)
}

fn build_riff_info_chunk(entries: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut body = b"INFO".to_vec();
    for (id, data) in entries {
        body.extend_from_slice(id);
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(data);
        if data.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut out = b"LIST".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

fn read_avi_file(path: &Path) -> Result<Vec<AudioTag>, String> {
    let mut file = std::fs::File::open(path).map_err(io_err)?;
    let file_len = file.metadata().map_err(io_err)?.len();
    if file_len < 12 {
        return Err("不是有效的 AVI 文件".into());
    }
    let head = read_file_range(&mut file, 0, 12)?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"AVI " {
        return Err("不是有效的 AVI 文件".into());
    }
    let chunks = scan_riff_chunks(&mut file, file_len)?;
    let mut tags = Vec::new();
    for chunk in &chunks {
        if &chunk.id == b"LIST" && chunk.size >= 4 {
            let kind = read_file_range(&mut file, chunk.data_start, 4)?;
            if &kind == b"INFO" {
                let len = (chunk.size as usize).saturating_sub(4).min(16 * 1024 * 1024);
                let body = read_file_range(&mut file, chunk.data_start + 4, len)?;
                tags.extend(parse_riff_info(&body));
            }
        } else if (&chunk.id == b"id3 " || &chunk.id == b"ID3 ") && chunk.size >= 10 {
            let len = (chunk.size as usize).min(32 * 1024 * 1024);
            let data = read_file_range(&mut file, chunk.data_start, len)?;
            if data.len() >= 10 && &data[0..3] == b"ID3" {
                tags.extend(read_id3v2(&data));
            }
        }
    }
    Ok(tags)
}

fn avi_has_cover(path: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else { return false };
    let Ok(file_len) = file.metadata().map(|m| m.len()) else { return false };
    let Ok(chunks) = scan_riff_chunks(&mut file, file_len) else { return false };
    for chunk in chunks {
        if (&chunk.id == b"id3 " || &chunk.id == b"ID3 ") && chunk.size >= 10 {
            let len = (chunk.size as usize).min(32 * 1024 * 1024);
            if let Ok(data) = read_file_range(&mut file, chunk.data_start, len) {
                if data.len() >= 10 && &data[0..3] == b"ID3" && id3_has_apic(&data, 0) {
                    return true;
                }
            }
        }
    }
    false
}

fn copy_file_range(
    src: &mut std::fs::File,
    dst: &mut std::fs::File,
    start: u64,
    len: u64,
    written: &mut u64,
) -> Result<(), String> {
    let mut remaining = len;
    let mut pos = start;
    let mut buf = vec![0u8; 1024 * 1024];
    while remaining > 0 {
        let n = remaining.min(buf.len() as u64) as usize;
        src.seek(SeekFrom::Start(pos)).map_err(io_err)?;
        src.read_exact(&mut buf[..n]).map_err(io_err)?;
        dst.write_all(&buf[..n]).map_err(io_err)?;
        pos += n as u64;
        remaining -= n as u64;
        *written += n as u64;
    }
    Ok(())
}

enum AviId3Edit {
    Keep,
    Replace(Option<Vec<u8>>),
}

/// 通过同目录临时文件流式重写 AVI：替换/插入 INFO 块、按需替换 ID3 块，再写回总长度。
fn rewrite_avi_stream(path: &Path, new_info: Option<Vec<u8>>, id3_edit: AviId3Edit) -> Result<(), String> {
    let mut src = std::fs::File::open(path).map_err(io_err)?;
    let file_len = src.metadata().map_err(io_err)?.len();
    let head = read_file_range(&mut src, 0, 12)?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"AVI " {
        return Err("不是有效的 AVI 文件".into());
    }
    let chunks = scan_riff_chunks(&mut src, file_len)?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = parent.join(format!(".filepilot-avi-{}-{stamp}.tmp", std::process::id()));
    let result = (|| -> Result<(), String> {
        let mut dst = std::fs::File::create(&tmp).map_err(io_err)?;
        let mut written = 0u64;
        let mut header = head.clone();
        header[4..8].copy_from_slice(&0u32.to_le_bytes());
        dst.write_all(&header).map_err(io_err)?;
        written += header.len() as u64;
        let mut info_done = false;
        let mut wrote_id3 = false;
        for chunk in &chunks {
            let mut is_info = false;
            let mut is_hdrl = false;
            if &chunk.id == b"LIST" && chunk.size >= 4 {
                let kind = read_file_range(&mut src, chunk.data_start, 4)?;
                is_info = &kind == b"INFO";
                is_hdrl = &kind == b"hdrl";
            }
            if is_info && new_info.is_some() {
                if !info_done {
                    if let Some(info) = &new_info {
                        dst.write_all(info).map_err(io_err)?;
                        written += info.len() as u64;
                        if info.len() % 2 == 1 {
                            dst.write_all(&[0]).map_err(io_err)?;
                            written += 1;
                        }
                    }
                    info_done = true;
                }
                continue;
            }
            if &chunk.id == b"id3 " || &chunk.id == b"ID3 " {
                if let AviId3Edit::Replace(tag_opt) = &id3_edit {
                    if let Some(tag) = tag_opt {
                        let mut ch = chunk.id.to_vec();
                        ch.extend_from_slice(&(tag.len() as u32).to_le_bytes());
                        ch.extend_from_slice(tag);
                        if tag.len() % 2 == 1 {
                            ch.push(0);
                        }
                        dst.write_all(&ch).map_err(io_err)?;
                        written += ch.len() as u64;
                    }
                    wrote_id3 = true;
                    continue;
                }
            }
            copy_file_range(&mut src, &mut dst, chunk.start, chunk.end - chunk.start, &mut written)?;
            if new_info.is_some() && !info_done && is_hdrl {
                if let Some(info) = &new_info {
                    dst.write_all(info).map_err(io_err)?;
                    written += info.len() as u64;
                    if info.len() % 2 == 1 {
                        dst.write_all(&[0]).map_err(io_err)?;
                        written += 1;
                    }
                }
                info_done = true;
            }
        }
        if let AviId3Edit::Replace(Some(tag)) = &id3_edit {
            if !wrote_id3 {
                let mut ch = b"id3 ".to_vec();
                ch.extend_from_slice(&(tag.len() as u32).to_le_bytes());
                ch.extend_from_slice(tag);
                if tag.len() % 2 == 1 {
                    ch.push(0);
                }
                dst.write_all(&ch).map_err(io_err)?;
                written += ch.len() as u64;
            }
        }
        if let Some(info) = &new_info {
            if !info_done {
                dst.write_all(info).map_err(io_err)?;
                written += info.len() as u64;
                if info.len() % 2 == 1 {
                    dst.write_all(&[0]).map_err(io_err)?;
                    written += 1;
                }
            }
        }
        let riff_size = written.saturating_sub(8) as u32;
        dst.seek(SeekFrom::Start(0)).map_err(io_err)?;
        dst.write_all(b"RIFF").map_err(io_err)?;
        dst.write_all(&riff_size.to_le_bytes()).map_err(io_err)?;
        dst.write_all(&head[8..12]).map_err(io_err)?;
        dst.flush().map_err(io_err)?;
        Ok(())
    })();
    drop(src);
    match result {
        Ok(()) => std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("替换 AVI 文件失败：{e}")
        }),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn edit_avi_file(path: &Path, sets: &[(String, String)], deletes: &[String]) -> Result<usize, String> {
    let mut src = std::fs::File::open(path).map_err(io_err)?;
    let file_len = src.metadata().map_err(io_err)?.len();
    let head = read_file_range(&mut src, 0, 12)?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"AVI " {
        return Err("不是有效的 AVI 文件".into());
    }
    let chunks = scan_riff_chunks(&mut src, file_len)?;
    let mut info_chunk: Option<RiffChunk> = None;
    let mut id3_chunk: Option<RiffChunk> = None;
    for chunk in &chunks {
        if &chunk.id == b"LIST" && chunk.size >= 4 && info_chunk.is_none() {
            let kind = read_file_range(&mut src, chunk.data_start, 4)?;
            if &kind == b"INFO" {
                info_chunk = Some(*chunk);
            }
        } else if (&chunk.id == b"id3 " || &chunk.id == b"ID3 ") && id3_chunk.is_none() {
            id3_chunk = Some(*chunk);
        }
    }
    let existing = if let Some(chunk) = info_chunk {
        let len = (chunk.size as usize).saturating_sub(4).min(16 * 1024 * 1024);
        let body = read_file_range(&mut src, chunk.data_start + 4, len)?;
        parse_riff_info_raw(&body)
    } else {
        Vec::new()
    };
    let mut touched = 0usize;
    let mut handled: Vec<String> = Vec::new();
    let mut kept: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    for (id, data) in existing {
        let raw_name = String::from_utf8_lossy(&id).into_owned();
        let canon_name = canon(&raw_name);
        let field = if canon_name.is_empty() {
            raw_name.to_ascii_lowercase()
        } else {
            canon_name
        };
        if deletes.iter().any(|d| same_field(d, &field)) {
            touched += 1;
            continue;
        }
        if let Some((_, value)) = sets.iter().find(|(k, _)| same_field(k, &field)) {
            if handled.iter().any(|h| same_field(h, &field)) {
                continue;
            }
            kept.push((id, value.as_bytes().to_vec()));
            handled.push(field);
            touched += 1;
            continue;
        }
        kept.push((id, data));
    }
    for (name, value) in sets {
        if handled.iter().any(|h| same_field(h, name)) {
            continue;
        }
        let Some(cc) = riff_info_4cc(name) else { continue };
        kept.push((cc, value.as_bytes().to_vec()));
        handled.push(name.clone());
        touched += 1;
    }
    if touched == 0 {
        return Ok(0);
    }
    let new_info = build_riff_info_chunk(&kept);
    let id3_edit = if let Some(chunk) = id3_chunk {
        let len = (chunk.size as usize).min(32 * 1024 * 1024);
        let data = read_file_range(&mut src, chunk.data_start, len)?;
        if data.len() >= 10 && &data[0..3] == b"ID3" {
            match edit_id3v2(&data, sets, deletes, 0) {
                Some((tag, _, _)) if tag.len() >= 10 => AviId3Edit::Replace(Some(tag)),
                _ => AviId3Edit::Keep,
            }
        } else {
            AviId3Edit::Keep
        }
    } else {
        AviId3Edit::Keep
    };
    rewrite_avi_stream(path, Some(new_info), id3_edit)?;
    Ok(touched)
}

fn remove_avi_cover(path: &Path) -> Result<usize, String> {
    let mut file = std::fs::File::open(path).map_err(io_err)?;
    let file_len = file.metadata().map_err(io_err)?.len();
    let chunks = scan_riff_chunks(&mut file, file_len)?;
    for chunk in &chunks {
        if (&chunk.id == b"id3 " || &chunk.id == b"ID3 ") && chunk.size >= 10 {
            let len = (chunk.size as usize).min(32 * 1024 * 1024);
            let data = read_file_range(&mut file, chunk.data_start, len)?;
            if data.len() >= 10 && &data[0..3] == b"ID3" {
                if let Some((tag, _, removed)) = strip_id3_apic(&data, 0) {
                    let new_tag = if tag.is_empty() { None } else { Some(tag) };
                    drop(file);
                    rewrite_avi_stream(path, None, AviId3Edit::Replace(new_tag))?;
                    return Ok(removed);
                }
            }
        }
    }
    Ok(0)
}

// ---------- 封面与 OGG/Opus 标签写入 ----------

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut vals: Vec<u32> = Vec::new();
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            b'=' => 64,
            b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return None,
        };
        vals.push(v);
    }
    // 兼容省略末尾 '=' 的非标准 base64。
    while vals.len() % 4 != 0 {
        vals.push(64);
    }
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 4 <= vals.len() {
        let a = vals[i];
        let b = vals[i + 1];
        let c = vals[i + 2];
        let d = vals[i + 3];
        if a >= 64 || b >= 64 {
            break;
        }
        out.push(((a << 2) | (b >> 4)) as u8);
        if c < 64 {
            out.push((((b & 15) << 4) | (c >> 2)) as u8);
            if d < 64 {
                out.push((((c & 3) << 6) | d) as u8);
            }
        }
        i += 4;
    }
    Some(out)
}

fn sniff_mime(bytes: &[u8]) -> &'static str {
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        "image/png"
    } else if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        "image/jpeg"
    } else if bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        "image/gif"
    } else if bytes.len() >= 2 && &bytes[0..2] == b"BM" {
        "image/bmp"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

fn image_dimensions(bytes: &[u8]) -> (u32, u32) {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        return (w, h);
    }
    if bytes.len() >= 10 && &bytes[0..3] == b"GIF" {
        let w = u16::from_le_bytes(bytes[6..8].try_into().unwrap()) as u32;
        let h = u16::from_le_bytes(bytes[8..10].try_into().unwrap()) as u32;
        return (w, h);
    }
    if bytes.len() >= 26 && &bytes[0..2] == b"BM" {
        let w = i32::from_le_bytes(bytes[18..22].try_into().unwrap()).unsigned_abs();
        let h = i32::from_le_bytes(bytes[22..26].try_into().unwrap()).unsigned_abs();
        return (w, h);
    }
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut pos = 2usize;
        while pos + 4 <= bytes.len() {
            if bytes[pos] != 0xFF {
                pos += 1;
                continue;
            }
            let marker = bytes[pos + 1];
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) || marker == 0xFF {
                pos += 1;
                continue;
            }
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
            if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
                if pos + 9 <= bytes.len() {
                    let h = u16::from_be_bytes([bytes[pos + 5], bytes[pos + 6]]) as u32;
                    let w = u16::from_be_bytes([bytes[pos + 7], bytes[pos + 8]]) as u32;
                    return (w, h);
                }
                break;
            }
            pos += 2 + seg_len.max(2);
        }
    }
    (0, 0)
}

/// 构造 FLAC PICTURE 块内容 / Vorbis METADATA_BLOCK_PICTURE 原始数据（不含 4 字节块头）。
fn build_picture_payload(image: &[u8], mime: &str) -> Vec<u8> {
    let (w, h) = image_dimensions(image);
    let mut out = Vec::with_capacity(32 + mime.len() + image.len());
    out.extend_from_slice(&3u32.to_be_bytes()); // front cover
    out.extend_from_slice(&(mime.len() as u32).to_be_bytes());
    out.extend_from_slice(mime.as_bytes());
    out.extend_from_slice(&0u32.to_be_bytes()); // empty description
    out.extend_from_slice(&w.to_be_bytes());
    out.extend_from_slice(&h.to_be_bytes());
    out.extend_from_slice(&24u32.to_be_bytes()); // depth
    out.extend_from_slice(&0u32.to_be_bytes()); // colors
    out.extend_from_slice(&(image.len() as u32).to_be_bytes());
    out.extend_from_slice(image);
    out
}

fn parse_picture_payload(data: &[u8]) -> Option<(Vec<u8>, String)> {
    if data.len() < 32 {
        return None;
    }
    let mut pos = 0usize;
    let read_u32 = |pos: &mut usize| -> Option<u32> {
        if *pos + 4 > data.len() {
            return None;
        }
        let v = u32::from_be_bytes(data[*pos..*pos + 4].try_into().ok()?);
        *pos += 4;
        Some(v)
    };
    let _pic_type = read_u32(&mut pos)?;
    let mime_len = read_u32(&mut pos)? as usize;
    if pos + mime_len > data.len() {
        return None;
    }
    let mime = String::from_utf8_lossy(&data[pos..pos + mime_len]).to_string();
    pos += mime_len;
    let desc_len = read_u32(&mut pos)? as usize;
    if pos + desc_len > data.len() {
        return None;
    }
    pos += desc_len;
    if pos + 16 > data.len() {
        return None;
    }
    pos += 16; // width, height, depth, colors
    let image_len = read_u32(&mut pos)? as usize;
    if pos + image_len > data.len() {
        return None;
    }
    let image = data[pos..pos + image_len].to_vec();
    let mime = if mime.trim().is_empty() {
        sniff_mime(&image).to_string()
    } else {
        mime
    };
    Some((image, mime))
}

// ---------- ID3 / WAV / AVI 封面 ----------

fn parse_id3_apic(payload: &[u8]) -> Option<(Vec<u8>, String)> {
    if payload.len() < 5 {
        return None;
    }
    let enc = payload[0];
    let rest = &payload[1..];
    let mime_end = rest.iter().position(|&b| b == 0)?;
    let mime = String::from_utf8_lossy(&rest[..mime_end]).to_string();
    let mut pos = mime_end + 1;
    if pos >= rest.len() {
        return None;
    }
    pos += 1; // picture type
    let (_, after_desc) = take_id3_string(&rest[pos..], enc);
    if after_desc.is_empty() {
        return None;
    }
    let mime = if mime.trim().is_empty() {
        sniff_mime(after_desc).to_string()
    } else {
        mime
    };
    Some((after_desc.to_vec(), mime))
}

fn find_id3_apic_in_tag(tag_bytes: &[u8]) -> Option<(Vec<u8>, String)> {
    let (ver, end, pos) = id3v2_content_start(tag_bytes, 0)?;
    for (fs, fe, id) in id3v2_frames(tag_bytes, pos, end, ver) {
        let payload = &tag_bytes[fs + 10..fe];
        if &id == b"APIC" {
            if let Some(found) = parse_id3_apic(payload) {
                return Some(found);
            }
        } else if &id[..3] == b"PIC" && payload.len() > 5 {
            let mime = match &payload[1..4] {
                b"PNG" => "image/png",
                _ => "image/jpeg",
            };
            let (_, after) = take_id3_string(&payload[5..], payload[0]);
            if !after.is_empty() {
                return Some((after.to_vec(), mime.to_string()));
            }
        }
    }
    None
}

fn make_apic_frame(image: &[u8], mime: &str, ver: u8) -> Vec<u8> {
    let mut payload = vec![0u8]; // latin1
    payload.extend_from_slice(mime.as_bytes());
    payload.push(0);
    payload.push(3); // front cover
    payload.push(0); // empty description
    payload.extend_from_slice(image);
    let size = if ver >= 4 {
        syncsafe_bytes(payload.len() as u32).to_vec()
    } else {
        (payload.len() as u32).to_be_bytes().to_vec()
    };
    let mut frame = b"APIC".to_vec();
    frame.extend_from_slice(&size);
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&payload);
    frame
}

/// 用现有 ID3v2 标签重建一个标签：保留文字帧，去掉旧封面帧，按需加入新的 APIC。
fn rebuild_id3v2_with_cover(existing_tag: &[u8], image: Option<&[u8]>, mime: &str) -> Vec<u8> {
    let mut ver = 3u8;
    let mut body = Vec::new();
    if existing_tag.len() >= 10 && &existing_tag[0..3] == b"ID3" {
        if let Some((v, end, pos)) = id3v2_content_start(existing_tag, 0) {
            if v >= 3 {
                ver = v;
                for (fs, fe, id) in id3v2_frames(existing_tag, pos, end, v) {
                    if &id == b"APIC" || &id[..3] == b"PIC" {
                        continue;
                    }
                    body.extend_from_slice(&existing_tag[fs..fe]);
                }
            }
        }
    }
    if let Some(img) = image {
        body.extend_from_slice(&make_apic_frame(img, mime, ver));
    }
    if body.is_empty() {
        return Vec::new();
    }
    let mut tag = b"ID3".to_vec();
    tag.push(ver);
    tag.push(0);
    tag.push(0);
    tag.extend_from_slice(&syncsafe_bytes(body.len() as u32));
    tag.extend_from_slice(&body);
    tag
}

fn set_wav_cover(bytes: &mut Vec<u8>, image: Option<&[u8]>, mime: &str) -> Result<(), String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("不是有效的 WAV 文件".into());
    }
    if let Some((chunk_start, tag_start)) = wav_id3_chunk(bytes) {
        let size = u32::from_le_bytes(bytes[chunk_start + 4..chunk_start + 8].try_into().unwrap()) as usize;
        let old_end = (tag_start + size + (size & 1)).min(bytes.len());
        let old_tag = &bytes[tag_start..(tag_start + size).min(bytes.len())];
        let new_tag = rebuild_id3v2_with_cover(old_tag, image, mime);
        let mut out = bytes[..chunk_start].to_vec();
        if !new_tag.is_empty() {
            out.extend_from_slice(b"id3 ");
            out.extend_from_slice(&(new_tag.len() as u32).to_le_bytes());
            out.extend_from_slice(&new_tag);
            if new_tag.len() % 2 == 1 {
                out.push(0);
            }
        }
        out.extend_from_slice(&bytes[old_end..]);
        let riff = out.len().saturating_sub(8) as u32;
        out[4..8].copy_from_slice(&riff.to_le_bytes());
        *bytes = out;
        return Ok(());
    }
    if let Some(img) = image {
        let tag = rebuild_id3v2_with_cover(&[], Some(img), mime);
        if tag.is_empty() {
            return Ok(());
        }
        let mut chunk = b"id3 ".to_vec();
        chunk.extend_from_slice(&(tag.len() as u32).to_le_bytes());
        chunk.extend_from_slice(&tag);
        if tag.len() % 2 == 1 {
            chunk.push(0);
        }
        bytes.extend_from_slice(&chunk);
        let riff = bytes.len().saturating_sub(8) as u32;
        bytes[4..8].copy_from_slice(&riff.to_le_bytes());
    }
    Ok(())
}

fn read_avi_cover(path: &Path) -> Result<Option<(Vec<u8>, String)>, String> {
    let mut file = std::fs::File::open(path).map_err(io_err)?;
    let file_len = file.metadata().map_err(io_err)?.len();
    if file_len < 12 {
        return Ok(None);
    }
    let head = read_file_range(&mut file, 0, 12)?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"AVI " {
        return Ok(None);
    }
    let chunks = scan_riff_chunks(&mut file, file_len)?;
    for chunk in chunks {
        if (&chunk.id == b"id3 " || &chunk.id == b"ID3 ") && chunk.size >= 10 {
            let len = (chunk.size as usize).min(32 * 1024 * 1024);
            let data = read_file_range(&mut file, chunk.data_start, len)?;
            if data.len() >= 10 && &data[0..3] == b"ID3" {
                return Ok(find_id3_apic_in_tag(&data));
            }
        }
    }
    Ok(None)
}

fn set_avi_cover(path: &Path, image: &[u8], mime: &str) -> Result<(), String> {
    let mut file = std::fs::File::open(path).map_err(io_err)?;
    let file_len = file.metadata().map_err(io_err)?.len();
    let head = read_file_range(&mut file, 0, 12)?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"AVI " {
        return Err("不是有效的 AVI 文件".into());
    }
    let chunks = scan_riff_chunks(&mut file, file_len)?;
    let mut existing_tag = Vec::new();
    for chunk in &chunks {
        if (&chunk.id == b"id3 " || &chunk.id == b"ID3 ") && chunk.size >= 10 {
            let len = (chunk.size as usize).min(32 * 1024 * 1024);
            let data = read_file_range(&mut file, chunk.data_start, len)?;
            if data.len() >= 10 && &data[0..3] == b"ID3" {
                existing_tag = data;
                break;
            }
        }
    }
    drop(file);
    let new_tag = rebuild_id3v2_with_cover(&existing_tag, Some(image), mime);
    if new_tag.is_empty() {
        return Ok(());
    }
    rewrite_avi_stream(path, None, AviId3Edit::Replace(Some(new_tag)))
}

// ---------- MP4 / FLAC 封面 ----------

fn read_mp4_cover_from_bytes(bytes: &[u8]) -> Option<(Vec<u8>, String)> {
    let moov = find_atom(bytes, 0, bytes.len(), b"moov")?;
    let udta = find_atom(bytes, moov.0, moov.1, b"udta")?;
    let meta = find_atom(bytes, udta.0, udta.1, b"meta")?;
    let ilst = find_atom(bytes, meta.0 + 4, meta.1, b"ilst")?;
    let mut cursor = ilst.0;
    while cursor + 8 <= ilst.1 {
        let (item_start, item_end) = atom_range(bytes, cursor, ilst.1)?;
        if &bytes[cursor + 4..cursor + 8] == b"covr" {
            if let Some(data) = find_atom(bytes, item_start, item_end, b"data") {
                if data.0 + 8 <= data.1 {
                    let kind = u32::from_be_bytes(bytes[data.0..data.0 + 4].try_into().ok()?);
                    let payload = &bytes[data.0 + 8..data.1];
                    if !payload.is_empty() {
                        let mime = match kind {
                            14 => "image/png".to_string(),
                            13 => "image/jpeg".to_string(),
                            _ => sniff_mime(payload).to_string(),
                        };
                        return Some((payload.to_vec(), mime));
                    }
                }
            }
        }
        cursor = item_end;
    }
    None
}

/// 替换或删除 MP4 ilst 里的 covr 项（传入完整文件或独立 moov 字节均可，尺寸会同步递归更新）。
fn set_mp4_cover_bytes(bytes: &mut Vec<u8>, image: Option<&[u8]>, mime: &str) -> Result<bool, String> {
    ensure_mp4_ilst(bytes)?;
    let moov = find_atom(bytes, 0, bytes.len(), b"moov").ok_or("MP4 缺少 moov 原子")?;
    let udta = find_atom(bytes, moov.0, moov.1, b"udta").ok_or("MP4 缺少 udta 原子")?;
    let meta = find_atom(bytes, udta.0, udta.1, b"meta").ok_or("MP4 缺少 meta 原子")?;
    let ilst = find_atom(bytes, meta.0 + 4, meta.1, b"ilst").ok_or("MP4 缺少 ilst 原子")?;
    let mut body = Vec::new();
    let mut had_covr = false;
    let mut cursor = ilst.0;
    while cursor + 8 <= ilst.1 {
        let Some((_, item_end)) = atom_range(bytes, cursor, ilst.1) else { break };
        if &bytes[cursor + 4..cursor + 8] == b"covr" {
            had_covr = true;
            cursor = item_end;
            continue;
        }
        body.extend_from_slice(&bytes[cursor..item_end]);
        cursor = item_end;
    }
    if let Some(img) = image {
        let kind: u32 = if mime.eq_ignore_ascii_case("image/png") { 14 } else { 13 };
        let mut data_body = Vec::with_capacity(8 + img.len());
        data_body.extend_from_slice(&kind.to_be_bytes());
        data_body.extend_from_slice(&[0, 0, 0, 0]);
        data_body.extend_from_slice(img);
        let item = mp4_atom(b"data", &data_body);
        body.extend_from_slice(&mp4_atom(b"covr", &item));
    }
    if !had_covr && image.is_none() {
        return Ok(false);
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
    Ok(true)
}

fn read_flac_cover(bytes: &[u8]) -> Option<(Vec<u8>, String)> {
    let blocks = flac_blocks(bytes)?;
    for (kind, start, end) in blocks {
        if kind == 6 {
            if let Some(found) = parse_picture_payload(&bytes[start..end]) {
                return Some(found);
            }
        }
    }
    None
}

fn set_flac_cover(bytes: &mut Vec<u8>, image: Option<&[u8]>, mime: &str) -> Result<(), String> {
    let blocks = flac_blocks(bytes).ok_or("不是有效的 FLAC 文件")?;
    let mut kept: Vec<(u8, Vec<u8>)> = blocks
        .iter()
        .filter(|(kind, _, _)| *kind != 6)
        .map(|&(kind, start, end)| (kind, bytes[start..end].to_vec()))
        .collect();
    if let Some(img) = image {
        kept.push((6, build_picture_payload(img, mime)));
    }
    let mut out = b"fLaC".to_vec();
    for (i, (kind, payload)) in kept.iter().enumerate() {
        let last = i + 1 == kept.len();
        let n = payload.len();
        if n > 0x00FF_FFFF {
            return Err("封面图片过大（FLAC 元数据块上限 16MB）".into());
        }
        out.push(if last { kind | 0x80 } else { *kind });
        out.push((n >> 16) as u8);
        out.push((n >> 8) as u8);
        out.push(n as u8);
        out.extend_from_slice(payload);
    }
    *bytes = out;
    Ok(())
}

// ---------- OGG / Vorbis / Opus 注释写入与封面 ----------

#[derive(Clone, Debug)]
struct OggPageInfo {
    start: usize,
    end: usize,
    header_type: u8,
    granule: u64,
    serial: u32,
    seq: u32,
    lacing: Vec<u8>,
    payload_start: usize,
    payload_len: usize,
}

fn parse_ogg_pages(bytes: &[u8]) -> Vec<OggPageInfo> {
    let mut pages = Vec::new();
    let mut pos = 0usize;
    while pos + 27 <= bytes.len() {
        let rel = match bytes[pos..].windows(4).position(|w| w == b"OggS") {
            Some(r) => r,
            None => break,
        };
        pos += rel;
        if pos + 27 > bytes.len() {
            break;
        }
        if bytes[pos + 4] != 0 {
            pos += 4;
            continue;
        }
        let header_type = bytes[pos + 5];
        let granule = u64::from_le_bytes(bytes[pos + 6..pos + 14].try_into().unwrap());
        let serial = u32::from_le_bytes(bytes[pos + 14..pos + 18].try_into().unwrap());
        let seq = u32::from_le_bytes(bytes[pos + 18..pos + 22].try_into().unwrap());
        let nseg = bytes[pos + 26] as usize;
        if pos + 27 + nseg > bytes.len() {
            break;
        }
        let lacing = bytes[pos + 27..pos + 27 + nseg].to_vec();
        let body_len: usize = lacing.iter().map(|&v| v as usize).sum();
        let payload_start = pos + 27 + nseg;
        let end = payload_start + body_len;
        if end > bytes.len() {
            break;
        }
        pages.push(OggPageInfo {
            start: pos,
            end,
            header_type,
            granule,
            serial,
            seq,
            lacing,
            payload_start,
            payload_len: body_len,
        });
        pos = end;
    }
    pages
}

fn ogg_crc(data: &[u8]) -> u32 {
    let mut crc: u32 = 0;
    for &b in data {
        crc ^= (b as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04C1_1DB7
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn ogg_build_page(header_type: u8, granule: u64, serial: u32, seq: u32, lacing: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(27 + lacing.len() + payload.len());
    out.extend_from_slice(b"OggS");
    out.push(0);
    out.push(header_type);
    out.extend_from_slice(&granule.to_le_bytes());
    out.extend_from_slice(&serial.to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.push(lacing.len() as u8);
    out.extend_from_slice(lacing);
    out.extend_from_slice(payload);
    let crc = ogg_crc(&out);
    out[22..26].copy_from_slice(&crc.to_le_bytes());
    out
}

struct OggPacket {
    data: Vec<u8>,
    start_page: usize,
    end_page: usize,
    end_segment_index: usize,
}

fn ogg_collect_packets(bytes: &[u8], pages: &[OggPageInfo], serial: u32) -> Vec<OggPacket> {
    let mut packets = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut start_page = 0usize;
    let mut started = false;
    for (pi, page) in pages.iter().enumerate() {
        if page.serial != serial {
            continue;
        }
        let mut off = page.payload_start;
        for (si, &lace) in page.lacing.iter().enumerate() {
            let l = lace as usize;
            if !started {
                start_page = pi;
                started = true;
            }
            cur.extend_from_slice(&bytes[off..off + l]);
            off += l;
            if lace < 255 {
                packets.push(OggPacket {
                    data: std::mem::take(&mut cur),
                    start_page,
                    end_page: pi,
                    end_segment_index: si,
                });
                started = false;
            }
        }
    }
    packets
}

struct OggComment {
    prefix: Vec<u8>,
    vendor: Vec<u8>,
    entries: Vec<String>,
    trailing: Vec<u8>,
}

fn parse_ogg_comment_packet(packet: &[u8]) -> Option<OggComment> {
    let (prefix, rest) = if packet.starts_with(b"\x03vorbis") {
        (b"\x03vorbis".to_vec(), &packet[7..])
    } else if packet.starts_with(b"OpusTags") {
        (b"OpusTags".to_vec(), &packet[8..])
    } else {
        return None;
    };
    if rest.len() < 8 {
        return None;
    }
    let vendor_len = u32::from_le_bytes(rest[0..4].try_into().ok()?) as usize;
    let mut pos = 4usize.checked_add(vendor_len)?;
    if pos + 4 > rest.len() {
        return None;
    }
    let vendor = rest[4..4 + vendor_len].to_vec();
    let count = u32::from_le_bytes(rest[pos..pos + 4].try_into().ok()?) as usize;
    pos += 4;
    let mut entries = Vec::new();
    for _ in 0..count.min(65536) {
        if pos + 4 > rest.len() {
            break;
        }
        let len = u32::from_le_bytes(rest[pos..pos + 4].try_into().ok()?) as usize;
        pos += 4;
        if pos + len > rest.len() {
            break;
        }
        entries.push(String::from_utf8_lossy(&rest[pos..pos + len]).into_owned());
        pos += len;
    }
    let trailing = rest[pos.min(rest.len())..].to_vec();
    Some(OggComment { prefix, vendor, entries, trailing })
}

fn build_ogg_comment_packet(comment: &OggComment) -> Vec<u8> {
    let mut out = comment.prefix.clone();
    out.extend_from_slice(&(comment.vendor.len() as u32).to_le_bytes());
    out.extend_from_slice(&comment.vendor);
    out.extend_from_slice(&(comment.entries.len() as u32).to_le_bytes());
    for entry in &comment.entries {
        out.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        out.extend_from_slice(entry.as_bytes());
    }
    if !comment.trailing.is_empty() {
        out.extend_from_slice(&comment.trailing);
    } else if comment.prefix == b"\x03vorbis" {
        out.push(1);
    }
    out
}

/// 在可能多路复用的 OGG 里找到 Vorbis / Opus 音频流的 serial。
fn ogg_audio_serial(bytes: &[u8], pages: &[OggPageInfo]) -> Option<u32> {
    let mut serials: Vec<u32> = Vec::new();
    for page in pages {
        if !serials.contains(&page.serial) {
            serials.push(page.serial);
        }
    }
    for serial in serials {
        let packets = ogg_collect_packets(bytes, pages, serial);
        if packets.len() >= 2 {
            let is_vorbis = packets[0].data.starts_with(b"\x01vorbis")
                && packets[1].data.starts_with(b"\x03vorbis");
            let is_opus =
                packets[0].data.starts_with(b"OpusHead") && packets[1].data.starts_with(b"OpusTags");
            if is_vorbis || is_opus {
                return Some(serial);
            }
        }
    }
    None
}

fn ogg_comment_packet(bytes: &[u8]) -> Option<Vec<u8>> {
    let pages = parse_ogg_pages(bytes);
    if pages.is_empty() {
        return None;
    }
    let serial = ogg_audio_serial(bytes, &pages)?;
    let packets = ogg_collect_packets(bytes, &pages, serial);
    for packet in packets {
        if packet.data.starts_with(b"\x03vorbis") || packet.data.starts_with(b"OpusTags") {
            return Some(packet.data);
        }
    }
    None
}

fn ogg_paginate_group(packets: &[Vec<u8>], serial: u32, start_seq: u32, first_bos: bool) -> (Vec<Vec<u8>>, u32) {
    let mut segs: Vec<(u8, usize, usize)> = Vec::new();
    for (pi, packet) in packets.iter().enumerate() {
        if packet.is_empty() {
            segs.push((0, pi, 0));
            continue;
        }
        let mut off = 0usize;
        while off + 255 <= packet.len() {
            segs.push((255, pi, off));
            off += 255;
        }
        segs.push(((packet.len() - off) as u8, pi, off));
    }
    let mut out = Vec::new();
    let mut seq = start_seq;
    let mut i = 0usize;
    let mut first = first_bos;
    let mut starts_mid = false;
    while i < segs.len() {
        let mut lacing: Vec<u8> = Vec::with_capacity(255);
        let mut payload: Vec<u8> = Vec::new();
        let mut ends_mid = false;
        while i < segs.len() && lacing.len() < 255 {
            let (lace, pi, off) = segs[i];
            lacing.push(lace);
            if lace > 0 {
                payload.extend_from_slice(&packets[pi][off..off + lace as usize]);
            }
            ends_mid = lace == 255;
            i += 1;
        }
        let header_type = if first {
            0x02
        } else if starts_mid {
            0x01
        } else {
            0x00
        };
        let granule = if ends_mid { u64::MAX } else { 0 };
        out.push(ogg_build_page(header_type, granule, serial, seq, &lacing, &payload));
        seq += 1;
        first = false;
        starts_mid = ends_mid;
    }
    (out, seq)
}

/// 重写 OGG（Vorbis / Opus）的注释包并重新分页头部，后续音频页只改序号与 CRC。
/// 返回 true 表示确实修改了文件。
fn ogg_rewrite_comment<F>(path: &Path, transform: F) -> Result<bool, String>
where
    F: FnOnce(&mut OggComment) -> Result<bool, String>,
{
    let len = std::fs::metadata(path).map_err(io_err)?.len();
    if len > MAX_AUDIO_BYTES {
        return Err("文件超过 512MB，暂不支持标签编辑".into());
    }
    let bytes = std::fs::read(path).map_err(io_err)?;
    let pages = parse_ogg_pages(&bytes);
    if pages.is_empty() {
        return Err("不是有效的 OGG / Opus 文件".into());
    }
    let serial = ogg_audio_serial(&bytes, &pages).ok_or("没有找到 Vorbis / Opus 音频流")?;
    let target_indices: Vec<usize> = pages
        .iter()
        .enumerate()
        .filter(|(_, p)| p.serial == serial)
        .map(|(i, _)| i)
        .collect();
    let first_idx = *target_indices.first().ok_or("OGG 流为空")?;
    let last_idx = *target_indices.last().unwrap();
    let packets = ogg_collect_packets(&bytes, &pages, serial);
    if packets.is_empty() {
        return Err("OGG 流中没有数据包".into());
    }
    let is_vorbis = packets[0].data.starts_with(b"\x01vorbis");
    let is_opus = packets[0].data.starts_with(b"OpusHead");
    if !is_vorbis && !is_opus {
        return Err("不支持的 OGG 编码（仅支持 Vorbis / Opus）".into());
    }
    let header_count = if is_vorbis { 3usize } else { 2usize };
    if packets.len() < header_count {
        return Err("OGG 头部数据不完整".into());
    }
    let mut comment = parse_ogg_comment_packet(&packets[1].data).ok_or("无法解析 OGG 注释头")?;
    let changed = transform(&mut comment)?;
    if !changed {
        return Ok(false);
    }
    let new_comment_packet = build_ogg_comment_packet(&comment);
    let ident_packet = packets[0].data.clone();
    let setup_packet = if is_vorbis { Some(packets[2].data.clone()) } else { None };
    let last_header_packet = if is_vorbis { &packets[2] } else { &packets[1] };
    let end_page_idx = last_header_packet.end_page;
    let end_seg = last_header_packet.end_segment_index;
    if end_page_idx < first_idx || end_page_idx > last_idx {
        return Err("OGG 页结构异常".into());
    }
    let end_page = &pages[end_page_idx];
    let suffix_lacing: Vec<u8> = end_page.lacing.iter().skip(end_seg + 1).copied().collect();
    let consumed_seg_bytes: usize = end_page.lacing.iter().take(end_seg + 1).map(|&v| v as usize).sum();
    let suffix_start = end_page.payload_start + consumed_seg_bytes;
    let suffix_end = end_page.payload_start + end_page.payload_len;
    let suffix_payload = if !suffix_lacing.is_empty() && suffix_start <= suffix_end {
        bytes[suffix_start..suffix_end].to_vec()
    } else {
        Vec::new()
    };
    let (ident_pages, next_seq) = ogg_paginate_group(&[ident_packet], serial, 0, true);
    let mut group2 = vec![new_comment_packet];
    if let Some(setup) = setup_packet {
        group2.push(setup);
    }
    let (header_pages, mut next_seq) = ogg_paginate_group(&group2, serial, next_seq, false);
    let mut prefix_pages: Vec<Vec<u8>> = Vec::new();
    prefix_pages.extend(ident_pages);
    prefix_pages.extend(header_pages);
    if !suffix_lacing.is_empty() {
        prefix_pages.push(ogg_build_page(
            0,
            end_page.granule,
            serial,
            next_seq,
            &suffix_lacing,
            &suffix_payload,
        ));
        next_seq += 1;
    }
    // 其余音频/尾部页只是重排序号与 CRC；页数与原来一一对应，保持多路复用里的页交错位置。
    let mut remaining_pages: Vec<Vec<u8>> = Vec::new();
    for &pi in target_indices.iter().filter(|&&pi| pi > end_page_idx) {
        let page = &pages[pi];
        let mut pb = bytes[page.start..page.end].to_vec();
        if pb.len() >= 26 {
            pb[18..22].copy_from_slice(&next_seq.to_le_bytes());
            pb[22..26].copy_from_slice(&[0; 4]);
            let crc = ogg_crc(&pb);
            pb[22..26].copy_from_slice(&crc.to_le_bytes());
        }
        remaining_pages.push(pb);
        next_seq += 1;
    }
    let mut out = Vec::with_capacity(bytes.len() + 4096);
    let mut remaining_iter = remaining_pages.into_iter();
    for (idx, page) in pages.iter().enumerate() {
        if page.serial != serial {
            out.extend_from_slice(&bytes[page.start..page.end]);
        } else if idx == first_idx {
            // 在目标流的第一个页位置放入重建后的 头部页（ident / comment / setup / 可能的后缀页）。
            for p in &prefix_pages {
                out.extend_from_slice(p);
            }
        } else if idx <= end_page_idx {
            // 原头部页已被 prefix_pages 取代
        } else if let Some(p) = remaining_iter.next() {
            out.extend_from_slice(&p);
        }
    }
    let file_pages_end = pages.last().map(|p| p.end).unwrap_or(bytes.len());
    out.extend_from_slice(&bytes[file_pages_end..]);
    std::fs::write(path, &out).map_err(io_err)?;
    Ok(true)
}

fn edit_ogg_comment_entries(comment: &mut OggComment, sets: &[(String, String)], deletes: &[String]) -> usize {
    let mut touched = 0usize;
    let mut handled: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    let remove_cover = deletes.iter().any(|d| canon(d) == "cover");
    for entry in std::mem::take(&mut comment.entries) {
        let Some((key, _)) = entry.split_once('=') else {
            out.push(entry);
            continue;
        };
        if key.eq_ignore_ascii_case("METADATA_BLOCK_PICTURE")
            || key.eq_ignore_ascii_case("COVERART")
            || key.eq_ignore_ascii_case("COVERARTMIME")
        {
            if remove_cover {
                touched += 1;
                continue;
            }
            out.push(entry);
            continue;
        }
        let field = canon(key);
        if deletes.iter().any(|d| same_field(d, &field)) {
            touched += 1;
            continue;
        }
        if let Some((_, value)) = sets.iter().find(|(k, _)| same_field(k, &field)) {
            if handled.iter().any(|h| same_field(h, &field)) {
                continue;
            }
            out.push(format!("{}={}", key.to_ascii_uppercase(), value));
            handled.push(field);
            touched += 1;
            continue;
        }
        out.push(entry);
    }
    for (name, value) in sets {
        if canon(name) == "cover" || handled.iter().any(|h| same_field(h, name)) {
            continue;
        }
        out.push(format!("{}={}", name.to_ascii_uppercase(), value));
        handled.push(name.clone());
        touched += 1;
    }
    comment.entries = out;
    touched
}

fn edit_ogg_file(path: &Path, sets: &[(String, String)], deletes: &[String]) -> Result<usize, String> {
    // 先统计触碰数，再决定是否写回；这里用 Cell 在闭包里传递计数。
    let count = std::cell::Cell::new(0usize);
    let changed = ogg_rewrite_comment(path, |comment| {
        let n = edit_ogg_comment_entries(comment, sets, deletes);
        count.set(n);
        Ok(n > 0)
    })?;
    let _ = changed;
    Ok(count.get())
}

fn read_ogg_cover_from_packet(packet: &[u8]) -> Option<(Vec<u8>, String)> {
    let comment = parse_ogg_comment_packet(packet)?;
    for entry in comment.entries {
        let Some((key, value)) = entry.split_once('=') else { continue };
        if key.eq_ignore_ascii_case("METADATA_BLOCK_PICTURE") {
            let raw = base64_decode(value.trim())?;
            if let Some(found) = parse_picture_payload(&raw) {
                return Some(found);
            }
        } else if key.eq_ignore_ascii_case("COVERART") {
            if let Some(img) = base64_decode(value.trim()) {
                let mime = sniff_mime(&img).to_string();
                return Some((img, mime));
            }
        }
    }
    None
}

fn read_ogg_cover_bytes(bytes: &[u8]) -> Option<(Vec<u8>, String)> {
    let packet = ogg_comment_packet(bytes)?;
    read_ogg_cover_from_packet(&packet)
}

fn set_ogg_cover(path: &Path, image: Option<&[u8]>, mime: &str) -> Result<usize, String> {
    let count = std::cell::Cell::new(0usize);
    ogg_rewrite_comment(path, |comment| {
        let mut removed = 0usize;
        comment.entries.retain(|entry| {
            if let Some((key, _)) = entry.split_once('=') {
                if key.eq_ignore_ascii_case("METADATA_BLOCK_PICTURE")
                    || key.eq_ignore_ascii_case("COVERART")
                    || key.eq_ignore_ascii_case("COVERARTMIME")
                {
                    removed += 1;
                    return false;
                }
            }
            true
        });
        if let Some(img) = image {
            let payload = build_picture_payload(img, mime);
            comment
                .entries
                .push(format!("METADATA_BLOCK_PICTURE={}", base64_encode(&payload)));
            count.set(removed.max(1));
            Ok(true)
        } else {
            count.set(removed);
            Ok(removed > 0)
        }
    })?;
    Ok(count.get())
}

fn remove_ogg_cover(path: &Path) -> Result<usize, String> {
    set_ogg_cover(path, None, "")
}

// ---------- MKV 封面读写 ----------

fn read_mkv_cover(path: &Path) -> Result<Option<(Vec<u8>, String)>, String> {
    let mut file = std::fs::File::open(path).map_err(io_err)?;
    let file_len = file.metadata().map_err(io_err)?.len();
    let Some(seg) = mkv_segment_header(&mut file, file_len) else {
        return Ok(None);
    };
    let children = scan_mkv_segment_children(&mut file, &seg, file_len);
    for child in &children {
        if child.id == MKV_ATTACHMENTS && child.size.is_some() {
            let list = scan_mkv_attachments(&mut file, child)?;
            for att in list {
                if !att.is_image() {
                    continue;
                }
                if let Some(ds) = att.data_start {
                    if att.data_len > 0 && att.data_len <= 64 * 1024 * 1024 {
                        let data = read_file_range(&mut file, ds, att.data_len as usize)?;
                        let mime = if att.mime.trim().is_empty() {
                            sniff_mime(&data).to_string()
                        } else {
                            att.mime.clone()
                        };
                        return Ok(Some((data, mime)));
                    }
                }
            }
        }
    }
    Ok(None)
}

fn build_mkv_cover_attachment(image: &[u8], mime: &str) -> Vec<u8> {
    let lower = mime.to_ascii_lowercase();
    let file_name = if lower.contains("png") {
        "cover.png"
    } else if lower.contains("webp") {
        "cover.webp"
    } else if lower.contains("gif") {
        "cover.gif"
    } else {
        "cover.jpg"
    };
    let mut inner = Vec::new();
    inner.extend_from_slice(&ebml_element(0x4660, mime.as_bytes()));
    inner.extend_from_slice(&ebml_element(0x466E, file_name.as_bytes()));
    inner.extend_from_slice(&ebml_element(0x465C, image));
    ebml_element(0x61A7, &inner)
}

/// 在 Segment 里替换（或插入）某个一级元素，处理长度变化后的偏移/CRC/段大小修正。
fn replace_mkv_element(path: &Path, element_id: u32, new_element: &[u8]) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(io_err)?;
    let file_len = file.metadata().map_err(io_err)?.len();
    let Some(seg) = mkv_segment_header(&mut file, file_len) else {
        return Err("不是有效的 MKV / WEBM 文件（缺少 Segment）".into());
    };
    if seg.size.is_some() && seg.end < file_len {
        return Err("MKV 段末尾还有额外数据，暂不支持写入".into());
    }
    let children = scan_mkv_segment_children(&mut file, &seg, file_len);
    let existing: Vec<EbmlHeader> = children
        .iter()
        .filter(|c| c.id == element_id && c.size.is_some())
        .cloned()
        .collect();
    let first_cluster_pos = children
        .iter()
        .find(|c| c.id == MKV_CLUSTER)
        .map(|c| c.start)
        .unwrap_or(file_len);
    let anchor = existing
        .first()
        .map(|e| e.start)
        .unwrap_or_else(|| first_cluster_pos.min(file_len));
    let old_len = existing
        .first()
        .map(|e| e.end.saturating_sub(e.start))
        .unwrap_or(0);
    let anchor_end = anchor + old_len;
    let delta = new_element.len() as i64 - old_len as i64;
    let seg_data_start = seg.data_start;
    let mut overwrites: Vec<(u64, Vec<u8>)> = Vec::new();
    for child in &children {
        if child.size.is_none() {
            continue;
        }
        match child.id {
            MKV_SEEKHEAD => {
                let mut payload = read_ebml_payload(&mut file, child, 16 * 1024 * 1024)?;
                patch_seek_head(&mut payload, anchor_end, delta, seg_data_start)?;
                let new_abs = if child.data_start >= anchor_end {
                    (child.data_start as i64 + delta).max(0) as u64
                } else {
                    child.data_start
                };
                overwrites.push((new_abs, payload));
            }
            MKV_CUES => {
                let mut payload = read_ebml_payload(&mut file, child, 256 * 1024 * 1024)?;
                patch_cues(&mut payload, anchor_end, delta, seg_data_start)?;
                let new_abs = if child.data_start >= anchor_end {
                    (child.data_start as i64 + delta).max(0) as u64
                } else {
                    child.data_start
                };
                overwrites.push((new_abs, payload));
            }
            _ => {}
        }
    }
    for el in existing.iter().skip(1) {
        let total = el.end.saturating_sub(el.start);
        let header = void_header_for_total(total).ok_or("无法置空旧 MKV 元素")?;
        file.seek(SeekFrom::Start(el.start)).map_err(io_err)?;
        file.write_all(&header).map_err(io_err)?;
    }
    if delta != 0 {
        shift_file_tail(&mut file, anchor_end, file_len, delta)?;
    }
    file.seek(SeekFrom::Start(anchor)).map_err(io_err)?;
    file.write_all(new_element).map_err(io_err)?;
    let new_file_len = (file_len as i64 + delta).max(0) as u64;
    file.set_len(new_file_len).map_err(io_err)?;
    for (abs, bytes) in overwrites {
        if abs + bytes.len() as u64 <= new_file_len {
            file.seek(SeekFrom::Start(abs)).map_err(io_err)?;
            file.write_all(&bytes).map_err(io_err)?;
        }
    }
    if let Some(old_size) = seg.size {
        let new_size = (old_size as i64 + delta).max(0) as u64;
        let bytes = encode_ebml_size_width(new_size, seg.size_len)
            .ok_or("MKV 段大小超出可写范围")?;
        file.seek(SeekFrom::Start(seg.size_offset)).map_err(io_err)?;
        file.write_all(&bytes).map_err(io_err)?;
    }
    file.flush().map_err(io_err)?;
    Ok(())
}

fn set_mkv_cover(path: &Path, image: &[u8], mime: &str) -> Result<(), String> {
    let mut file = std::fs::File::open(path).map_err(io_err)?;
    let file_len = file.metadata().map_err(io_err)?.len();
    let Some(seg) = mkv_segment_header(&mut file, file_len) else {
        return Err("不是有效的 MKV / WEBM 文件（缺少 Segment）".into());
    };
    let children = scan_mkv_segment_children(&mut file, &seg, file_len);
    let mut kept_payload: Vec<u8> = Vec::new();
    for child in children.iter().filter(|c| c.id == MKV_ATTACHMENTS && c.size.is_some()) {
        let list = scan_mkv_attachments(&mut file, child)?;
        let image_ranges: Vec<(u64, u64)> = list
            .iter()
            .filter(|a| a.is_image())
            .map(|a| (a.el.start, a.el.end))
            .collect();
        let mut cur = child.data_start;
        while cur < child.end {
            let Some(ch) = read_ebml_header(&mut file, cur, child.end) else { break };
            if ch.size.is_none() || ch.end <= cur {
                break;
            }
            if !image_ranges.iter().any(|&(s, e)| s == ch.start && e == ch.end) {
                let n = (ch.end - ch.start) as usize;
                if kept_payload.len() + n <= 64 * 1024 * 1024 {
                    let raw = read_file_range(&mut file, ch.start, n)?;
                    kept_payload.extend_from_slice(&raw);
                }
            }
            cur = ch.end;
        }
    }
    drop(file);
    kept_payload.extend_from_slice(&build_mkv_cover_attachment(image, mime));
    let new_element = ebml_element(MKV_ATTACHMENTS, &kept_payload);
    replace_mkv_element(path, MKV_ATTACHMENTS, &new_element)
}

// ---------- 统一封面入口 ----------

pub fn read_cover(path: &Path, ext: &str) -> Result<Option<(Vec<u8>, String)>, String> {
    let ext = normalize_ext(ext);
    if !audio_supported(&ext) {
        return Err(format!("暂不支持的媒体格式：{ext}"));
    }
    match ext.as_str() {
        ".mp4" | ".m4v" | ".mov" => {
            let (moov, _, _) = read_moov_bytes(path)?;
            return Ok(read_mp4_cover_from_bytes(&moov));
        }
        ".mkv" | ".webm" | ".mka" => return read_mkv_cover(path),
        ".avi" => return read_avi_cover(path),
        _ => {}
    }
    let len = std::fs::metadata(path).map_err(io_err)?.len();
    if len > MAX_AUDIO_BYTES {
        return Err("文件超过 512MB，暂不支持封面读取".into());
    }
    let bytes = std::fs::read(path).map_err(io_err)?;
    let found = match ext.as_str() {
        ".mp3" => find_id3_apic_in_tag(&bytes),
        ".wav" => wav_id3_chunk(&bytes).and_then(|(chunk_start, start)| {
            let size = u32::from_le_bytes(
                bytes.get(chunk_start + 4..chunk_start + 8)?.try_into().ok()?,
            ) as usize;
            let end = start.saturating_add(size).min(bytes.len());
            find_id3_apic_in_tag(&bytes[start..end])
        }),
        ".m4a" | ".m4b" => read_mp4_cover_from_bytes(&bytes),
        ".flac" => read_flac_cover(&bytes),
        ".ogg" | ".oga" | ".opus" => read_ogg_cover_bytes(&bytes),
        _ => None,
    };
    Ok(found)
}

pub fn set_cover(path: &Path, ext: &str, image: &[u8], mime: &str) -> Result<(), String> {
    let ext = normalize_ext(ext);
    if !audio_supported(&ext) {
        return Err(format!("暂不支持的媒体格式：{ext}"));
    }
    if image.is_empty() {
        return Err("封面图片为空".into());
    }
    let mime = if mime.trim().is_empty() {
        sniff_mime(image)
    } else {
        mime.trim()
    };
    match ext.as_str() {
        ".mp4" | ".m4v" | ".mov" => {
            let (mut moov, moov_start, file_len) = read_moov_bytes(path)?;
            let old_len = moov.len() as u64;
            let changed = set_mp4_cover_bytes(&mut moov, Some(image), mime)?;
            if changed {
                write_edited_moov(path, moov, moov_start, old_len, file_len)?;
            }
            return Ok(());
        }
        ".mkv" | ".webm" | ".mka" => return set_mkv_cover(path, image, mime),
        ".avi" => return set_avi_cover(path, image, mime),
        ".ogg" | ".oga" | ".opus" => {
            set_ogg_cover(path, Some(image), mime)?;
            return Ok(());
        }
        _ => {}
    }
    let len = std::fs::metadata(path).map_err(io_err)?.len();
    if len > MAX_AUDIO_BYTES {
        return Err("文件超过 512MB，暂不支持封面编辑".into());
    }
    let mut bytes = std::fs::read(path).map_err(io_err)?;
    match ext.as_str() {
        ".mp3" => {
            let old_end = if bytes.len() >= 10 && &bytes[0..3] == b"ID3" {
                (10 + syncsafe(&bytes[6..10]).unwrap_or(0) as usize).min(bytes.len())
            } else {
                0
            };
            let new_tag = rebuild_id3v2_with_cover(&bytes[..old_end], Some(image), mime);
            let mut out = new_tag;
            out.extend_from_slice(&bytes[old_end..]);
            bytes = out;
        }
        ".wav" => set_wav_cover(&mut bytes, Some(image), mime)?,
        ".m4a" | ".m4b" => {
            set_mp4_cover_bytes(&mut bytes, Some(image), mime)?;
        }
        ".flac" => set_flac_cover(&mut bytes, Some(image), mime)?,
        _ => return Err("该格式暂不支持替换封面".into()),
    }
    std::fs::write(path, &bytes).map_err(io_err)?;
    Ok(())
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

    fn mp4_text_data(value: &str) -> Vec<u8> {
        let mut body = vec![1u8, 0, 0, 0, 0, 0, 0, 0];
        body.extend_from_slice(value.as_bytes());
        mp4_atom_test(b"data", &body)
    }

    fn mp4_with_title(title: &str, with_mdat_before: Option<&[u8]>) -> Vec<u8> {
        let ilst = mp4_atom_test(b"ilst", &mp4_atom_test(b"\xa9nam", &mp4_text_data(title)));
        let mut meta_body = vec![0u8; 4];
        meta_body.extend_from_slice(&ilst);
        let meta = mp4_atom_test(b"meta", &meta_body);
        let udta = mp4_atom_test(b"udta", &meta);
        let moov = mp4_atom_test(b"moov", &udta);
        let mut bytes = mp4_atom_test(b"ftyp", b"isom\0\0\0\0");
        if let Some(payload) = with_mdat_before {
            bytes.extend_from_slice(&mp4_atom_test(b"mdat", payload));
            bytes.extend_from_slice(&moov);
        } else {
            bytes.extend_from_slice(&moov);
            bytes.extend_from_slice(&mp4_atom_test(b"mdat", b"VIDEO-DATA-0123456789"));
        }
        bytes
    }

    #[test]
    fn mp4_video_reads_and_edits_tags_and_keeps_mdat() {
        // moov 在 mdat 之后（普通 MP4 布局）
        let tail = mp4_with_title("旧标题", Some(b"VIDEO-DATA-0123456789"));
        let path = temp("clip.mp4", &tail);
        let tags = read_tags(&path, ".mp4").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "旧标题"), "{tags:?}");
        let touched = apply_tags(
            &path,
            ".mp4",
            &[("title".into(), "一个明显更长的新标题".into()), ("artist".into(), "作者".into())],
            &[],
        )
        .unwrap();
        assert_eq!(touched, 2);
        let tags = read_tags(&path, ".mp4").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "一个明显更长的新标题"));
        assert!(tags.iter().any(|t| t.name == "artist" && t.value == "作者"));
        let raw = std::fs::read(&path).unwrap();
        assert!(raw.windows(21).any(|w| w == b"VIDEO-DATA-0123456789"));

        // moov 在 mdat 之前（faststart 布局）：moov 变长时后面 mdat 必须整体后移
        let front = mp4_with_title("旧标题", None);
        let path2 = temp("fast.mp4", &front);
        let touched = apply_tags(&path2, ".mp4", &[("title".into(), "新标题-更长一些的内容".into())], &[])
            .unwrap();
        assert_eq!(touched, 1);
        let tags2 = read_tags(&path2, ".mp4").unwrap();
        assert!(tags2.iter().any(|t| t.name == "title" && t.value == "新标题-更长一些的内容"), "{tags2:?}");
        let raw2 = std::fs::read(&path2).unwrap();
        assert!(raw2.windows(21).any(|w| w == b"VIDEO-DATA-0123456789"), "mdat shifted/lost");
    }

    #[test]
    fn mp4_video_without_ilst_gets_metadata_structure_created() {
        let mut bytes = mp4_atom_test(b"ftyp", b"isom\0\0\0\0");
        bytes.extend_from_slice(&mp4_atom_test(b"moov", &[]));
        bytes.extend_from_slice(&mp4_atom_test(b"mdat", b"DATA"));
        let path = temp("bare.mp4", &bytes);
        let touched = apply_tags(&path, ".mp4", &[("title".into(), "新标题".into())], &[]).unwrap();
        assert_eq!(touched, 1);
        let tags = read_tags(&path, ".mp4").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "新标题"), "{tags:?}");
        let raw = std::fs::read(&path).unwrap();
        assert!(raw.windows(4).any(|w| w == b"DATA"));
    }

    fn mkv_unknown_segment(children: &[u8]) -> Vec<u8> {
        let mut out = ebml_element(0x1A45DFA3, &[0u8; 4]);
        out.extend_from_slice(&ebml_id_bytes(MKV_SEGMENT));
        // 8 字节未知长度：0x01FFFFFFFFFFFFFF
        out.extend_from_slice(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        out.extend_from_slice(children);
        out
    }

    #[test]
    fn mkv_unknown_segment_reads_edits_and_deletes_tags() {
        let mut children = Vec::new();
        children.extend_from_slice(&ebml_element(MKV_INFO, &[0u8; 8]));
        children.extend_from_slice(&ebml_element(MKV_CLUSTER, &[0u8; 16]));
        let path = temp("clip.mkv", &mkv_unknown_segment(&children));
        assert!(read_tags(&path, ".mkv").unwrap().is_empty());
        let touched = apply_tags(
            &path,
            ".mkv",
            &[
                ("title".into(), "我的视频".into()),
                ("artist".into(), "作者".into()),
                ("genre".into(), "剧情".into()),
            ],
            &[],
        )
        .unwrap();
        assert_eq!(touched, 3);
        let tags = read_tags(&path, ".mkv").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "我的视频"), "{tags:?}");
        assert!(tags.iter().any(|t| t.name == "artist" && t.value == "作者"), "{tags:?}");
        assert!(tags.iter().any(|t| t.name == "genre" && t.value == "剧情"), "{tags:?}");
        // 再次修改 + 删除
        let touched = apply_tags(
            &path,
            ".mkv",
            &[("title".into(), "新标题".into())],
            &["artist".into()],
        )
        .unwrap();
        assert_eq!(touched, 2);
        let tags = read_tags(&path, ".mkv").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "新标题"));
        assert!(!tags.iter().any(|t| t.name == "artist"));
        assert!(tags.iter().any(|t| t.name == "genre" && t.value == "剧情"));
    }

    #[test]
    fn mkv_known_segment_updates_segment_size() {
        let mut children = Vec::new();
        children.extend_from_slice(&ebml_element(MKV_INFO, &[0u8; 8]));
        children.extend_from_slice(&ebml_element(MKV_CLUSTER, &[0u8; 32]));
        let mut file = ebml_element(0x1A45DFA3, &[0u8; 4]);
        file.extend_from_slice(&ebml_element(MKV_SEGMENT, &children));
        let path = temp("known.webm", &file);
        let touched = apply_tags(&path, ".webm", &[("title".into(), "网页视频".into())], &[]).unwrap();
        assert_eq!(touched, 1);
        let tags = read_tags(&path, ".webm").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "网页视频"), "{tags:?}");
    }

    #[test]
    fn mkv_reads_info_title_and_voids_it_when_changed() {
        let mut info_body = Vec::new();
        info_body.extend_from_slice(&ebml_element(0x7BA9, "旧标题".as_bytes()));
        info_body.extend_from_slice(&ebml_element(0x4D80, b"TestMux"));
        let mut children = Vec::new();
        children.extend_from_slice(&ebml_element(MKV_INFO, &info_body));
        children.extend_from_slice(&ebml_element(MKV_CLUSTER, &[0u8; 16]));
        children.extend_from_slice(&ebml_element(MKV_CUES, &[0u8; 8]));
        let mut file = ebml_element(0x1A45DFA3, &[0u8; 4]);
        file.extend_from_slice(&ebml_element(MKV_SEGMENT, &children));
        let path = temp("title.mkv", &file);
        let tags = read_tags(&path, ".mkv").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "旧标题"), "{tags:?}");
        let touched = apply_tags(&path, ".mkv", &[("title".into(), "更长的全新标题内容".into())], &[]).unwrap();
        assert_eq!(touched, 1);
        let tags = read_tags(&path, ".mkv").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "更长的全新标题内容"), "{tags:?}");
        let touched = apply_tags(&path, ".mkv", &[], &["title".into()]).unwrap();
        assert_eq!(touched, 1);
        let tags = read_tags(&path, ".mkv").unwrap();
        assert!(!tags.iter().any(|t| t.name == "title"), "{tags:?}");
    }

    #[test]
    fn mkv_cover_attachment_detected_and_removed() {
        let mut att_body = Vec::new();
        att_body.extend_from_slice(&ebml_element(0x4660, b"image/jpeg"));
        att_body.extend_from_slice(&ebml_element(0x466E, b"cover.jpg"));
        att_body.extend_from_slice(&ebml_element(0x465C, b"\xFF\xD8FAKEJPEG"));
        let attached = ebml_element(0x61A7, &att_body);
        let attachments = ebml_element(MKV_ATTACHMENTS, &attached);
        let mut children = Vec::new();
        children.extend_from_slice(&ebml_element(MKV_INFO, &[0u8; 8]));
        children.extend_from_slice(&attachments);
        children.extend_from_slice(&ebml_element(MKV_CLUSTER, &[0u8; 16]));
        let path = temp("cover.mkv", &mkv_unknown_segment(&children));
        assert!(has_cover(&path, ".mkv"));
        assert!(read_tags(&path, ".mkv").unwrap().iter().any(|t| t.name == "cover"));
        assert_eq!(remove_cover(&path, ".mkv").unwrap(), 1);
        assert!(!has_cover(&path, ".mkv"));
        assert!(!read_tags(&path, ".mkv").unwrap().iter().any(|t| t.name == "cover"));
        // 删除封面后仍可正常写标签
        apply_tags(&path, ".mkv", &[("title".into(), "封面删了".into())], &[]).unwrap();
        let tags = read_tags(&path, ".mkv").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "封面删了"));
    }

    fn riff_chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    fn riff_list(kind: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
        let mut body = kind.to_vec();
        for c in children {
            body.extend_from_slice(c);
        }
        riff_chunk(b"LIST", &body)
    }

    fn riff_info_entry(id: &[u8; 4], value: &str) -> Vec<u8> {
        let mut data = value.as_bytes().to_vec();
        data.push(0);
        riff_chunk(id, &data)
    }

    fn avi_file(extra_chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(b"AVI ");
        body.extend_from_slice(&riff_list(b"hdrl", &[riff_chunk(b"avih", &[0u8; 16])]));
        body.extend_from_slice(&riff_list(
            b"INFO",
            &[riff_info_entry(b"INAM", "旧标题"), riff_info_entry(b"IART", "旧作者")],
        ));
        body.extend_from_slice(&riff_list(b"movi", &[riff_chunk(b"00dc", b"MOVI-PAYLOAD-0123456789")]));
        for c in extra_chunks {
            body.extend_from_slice(c);
        }
        body.extend_from_slice(&riff_chunk(b"idx1", &[0u8; 16]));
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&((body.len()) as u32).to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn avi_reads_and_edits_riff_info_and_keeps_movi() {
        let bytes = avi_file(&[]);
        let path = temp("clip.avi", &bytes);
        let tags = read_tags(&path, ".avi").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "旧标题"), "{tags:?}");
        assert!(tags.iter().any(|t| t.name == "artist" && t.value == "旧作者"), "{tags:?}");
        let touched = apply_tags(
            &path,
            ".avi",
            &[("title".into(), "新标题".into()), ("comment".into(), "备注".into())],
            &["artist".into()],
        )
        .unwrap();
        assert_eq!(touched, 3);
        let tags = read_tags(&path, ".avi").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "新标题"), "{tags:?}");
        assert!(tags.iter().any(|t| t.name == "comment" && t.value == "备注"), "{tags:?}");
        assert!(!tags.iter().any(|t| t.name == "artist"), "{tags:?}");
        let raw = std::fs::read(&path).unwrap();
        assert!(raw.windows(23).any(|w| w == b"MOVI-PAYLOAD-0123456789"));
        let riff_size = u32::from_le_bytes(raw[4..8].try_into().unwrap()) as usize;
        assert_eq!(riff_size + 8, raw.len());
    }

    #[test]
    fn avi_embedded_id3_cover_is_detected_and_removed() {
        let title = {
            let mut p = vec![3u8];
            p.extend_from_slice("标题".as_bytes());
            p
        };
        let tag = id3_raw(&[(b"TIT2", title), (b"APIC", apic_payload())]);
        let id3_chunk = riff_chunk(b"id3 ", &tag);
        let bytes = avi_file(&[id3_chunk]);
        let path = temp("cover.avi", &bytes);
        assert!(has_cover(&path, ".avi"));
        let tags = read_tags(&path, ".avi").unwrap();
        assert!(tags.iter().any(|t| t.name == "cover"), "{tags:?}");
        assert!(tags.iter().any(|t| t.name == "title"), "{tags:?}");
        assert_eq!(remove_cover(&path, ".avi").unwrap(), 1);
        assert!(!has_cover(&path, ".avi"));
        let tags = read_tags(&path, ".avi").unwrap();
        assert!(!tags.iter().any(|t| t.name == "cover"));
        let raw = std::fs::read(&path).unwrap();
        assert!(raw.windows(23).any(|w| w == b"MOVI-PAYLOAD-0123456789"));
    }

    #[test]
    fn mp4_faststart_updates_stco_offsets_when_moov_grows() {
        fn build_moov(title: &str, chunk_offset: u32) -> Vec<u8> {
            let ilst = mp4_atom_test(b"ilst", &mp4_atom_test(b"\xa9nam", &mp4_text_data(title)));
            let mut meta_body = vec![0u8; 4];
            meta_body.extend_from_slice(&ilst);
            let meta = mp4_atom_test(b"meta", &meta_body);
            let udta = mp4_atom_test(b"udta", &meta);
            let stco_body = [0u8, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0].to_vec();
            let mut stco_full = stco_body;
            stco_full[8..12].copy_from_slice(&chunk_offset.to_be_bytes());
            let stco = mp4_atom_test(b"stco", &stco_full);
            let stbl = mp4_atom_test(b"stbl", &stco);
            let minf = mp4_atom_test(b"minf", &stbl);
            let mdia = mp4_atom_test(b"mdia", &minf);
            let trak = mp4_atom_test(b"trak", &mdia);
            let mut body = Vec::new();
            body.extend_from_slice(&trak);
            body.extend_from_slice(&udta);
            mp4_atom_test(b"moov", &body)
        }
        let ftyp = mp4_atom_test(b"ftyp", b"isom\0\0\0\0");
        let placeholder = build_moov("旧标题", 0);
        let old_moov_len = placeholder.len() as u32;
        let old_mdat_data_start = ftyp.len() as u32 + old_moov_len + 8;
        let moov = build_moov("旧标题", old_mdat_data_start);
        assert_eq!(moov.len(), placeholder.len());
        let mut file_bytes = ftyp.clone();
        file_bytes.extend_from_slice(&moov);
        let mdat_payload = b"FASTSTART-MDAT-PAYLOAD";
        file_bytes.extend_from_slice(&mp4_atom_test(b"mdat", mdat_payload));
        let path = temp("fast_unit.mp4", &file_bytes);
        let touched = apply_tags(
            &path,
            ".mp4",
            &[("title".into(), "明显更长的新标题名称".into())],
            &[],
        )
        .unwrap();
        assert_eq!(touched, 1);
        let out = std::fs::read(&path).unwrap();
        let new_moov = build_moov("明显更长的新标题名称", 0);
        let delta = new_moov.len() as i64 - old_moov_len as i64;
        assert!(delta > 0);
        // 找到 stco 原子并读出唯一偏移
        let stco_pos = out.windows(4).position(|w| w == b"stco").unwrap();
        let entry = u32::from_be_bytes(out[stco_pos + 12..stco_pos + 16].try_into().unwrap());
        assert_eq!(entry as i64, old_mdat_data_start as i64 + delta, "stco offset must shift with mdat");
        // mdat 载荷原样保留
        assert!(out.windows(mdat_payload.len()).any(|w| w == mdat_payload));
        let tags = read_tags(&path, ".mp4").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "明显更长的新标题名称"));
    }

    #[test]
    fn base64_and_picture_payload_round_trip() {
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGVsbG8").unwrap(), b"hello");
        let fake_png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x10\x00\x00\x00\x08\x08\x02\x00\x00\x00";
        let payload = build_picture_payload(fake_png, "image/png");
        let (img, mime) = parse_picture_payload(&payload).unwrap();
        assert_eq!(img, fake_png);
        assert_eq!(mime, "image/png");
    }

    #[test]
    fn ogg_comment_packet_round_trip_vorbis_and_opus() {
        for prefix in [b"\x03vorbis".as_slice(), b"OpusTags".as_slice()] {
            let comment = OggComment {
                prefix: prefix.to_vec(),
                vendor: b"vendor-x".to_vec(),
                entries: vec!["TITLE=Old".into(), "ARTIST=A".into()],
                trailing: if prefix == b"\x03vorbis" { vec![1] } else { vec![] },
            };
            let packet = build_ogg_comment_packet(&comment);
            let parsed = parse_ogg_comment_packet(&packet).unwrap();
            assert_eq!(parsed.prefix, comment.prefix);
            assert_eq!(parsed.vendor, comment.vendor);
            assert_eq!(parsed.entries, comment.entries);
            let mut comment2 = parsed;
            let n = edit_ogg_comment_entries(
                &mut comment2,
                &[("title".into(), "New".into()), ("genre".into(), "Rock".into())],
                &["artist".into()],
            );
            assert_eq!(n, 3);
            assert!(comment2.entries.iter().any(|e| e == "TITLE=New"));
            assert!(comment2.entries.iter().any(|e| e == "GENRE=Rock"));
            assert!(!comment2.entries.iter().any(|e| e.starts_with("ARTIST=")));
        }
    }

    #[test]
    fn avi_cover_is_added_as_id3_chunk_and_removed() {
        let bytes = avi_file(&[]);
        let path = temp("setcover.avi", &bytes);
        let fake_jpg = b"\xFF\xD8FAKEJPEGDATA";
        set_cover(&path, ".avi", fake_jpg, "image/jpeg").unwrap();
        assert!(has_cover(&path, ".avi"));
        let (img, mime) = read_cover(&path, ".avi").unwrap().unwrap();
        assert_eq!(img, fake_jpg);
        assert_eq!(mime, "image/jpeg");
        assert_eq!(remove_cover(&path, ".avi").unwrap(), 1);
        assert!(!has_cover(&path, ".avi"));
        let raw = std::fs::read(&path).unwrap();
        assert!(raw.windows(23).any(|w| w == b"MOVI-PAYLOAD-0123456789"));
    }

    #[test]
    fn mkv_cover_can_be_replaced_and_keeps_tags() {
        let mut children = Vec::new();
        children.extend_from_slice(&ebml_element(MKV_INFO, &[0u8; 8]));
        children.extend_from_slice(&ebml_element(MKV_CLUSTER, &[0u8; 16]));
        let path = temp("replacecover.mkv", &mkv_unknown_segment(&children));
        apply_tags(&path, ".mkv", &[("title".into(), "有标签".into())], &[]).unwrap();
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x02\x00\x00\x00\x03\x08\x02\x00\x00\x00";
        set_cover(&path, ".mkv", png, "image/png").unwrap();
        assert!(has_cover(&path, ".mkv"));
        assert_eq!(read_cover(&path, ".mkv").unwrap().unwrap().0, png);
        let tags = read_tags(&path, ".mkv").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "有标签"), "{tags:?}");
        let jpg = b"\xFF\xD8NEWJPEG";
        set_cover(&path, ".mkv", jpg, "image/jpeg").unwrap();
        assert_eq!(read_cover(&path, ".mkv").unwrap().unwrap().0, jpg);
        assert_eq!(remove_cover(&path, ".mkv").unwrap(), 1);
        assert!(!has_cover(&path, ".mkv"));
        let tags = read_tags(&path, ".mkv").unwrap();
        assert!(tags.iter().any(|t| t.name == "title" && t.value == "有标签"));
    }

    #[test]
    fn video_extensions_are_supported() {
        for ext in [".mp4", ".m4v", ".mov", ".mkv", ".webm", ".mka", ".avi"] {
            assert!(audio_supported(ext), "{ext}");
            assert!(crate::audio_support::video_supported(ext), "{ext}");
        }
        assert!(!crate::audio_support::video_supported(".mp3"));
    }
}
