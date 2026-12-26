//! Low-level audio/video metadata helpers used by the portable tag editor.
//!
//! These are the format-parsing routines extracted from MultiTool Office Next's
//! `book_organizer::audio_meta`; no database, Tauri state or book metadata model
//! is required here.

fn dotted(ext: &str) -> String {
    let e = ext.trim().to_ascii_lowercase();
    if e.starts_with('.') {
        e
    } else {
        format!(".{e}")
    }
}

pub fn audio_supported(ext: &str) -> bool {
    matches!(
        dotted(ext).as_str(),
        ".mp3" | ".m4a" | ".m4b" | ".flac" | ".wav" | ".ogg" | ".oga" | ".opus"
            | ".mp4" | ".m4v" | ".mov"
            | ".mkv" | ".webm" | ".mka"
            | ".avi"
    )
}

/// 常见视频容器（MP4 系 / Matroska 系 / AVI），标签编辑与音频共用同一入口。
#[allow(dead_code)]
pub fn video_supported(ext: &str) -> bool {
    matches!(
        dotted(ext).as_str(),
        ".mp4" | ".m4v" | ".mov" | ".mkv" | ".webm" | ".mka" | ".avi"
    )
}

pub fn syncsafe(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < 4 {
        return None;
    }
    Some(
        ((bytes[0] as u32 & 0x7F) << 21)
            | ((bytes[1] as u32 & 0x7F) << 14)
            | ((bytes[2] as u32 & 0x7F) << 7)
            | (bytes[3] as u32 & 0x7F),
    )
}

pub fn syncsafe_bytes(value: u32) -> [u8; 4] {
    [
        (value >> 21) as u8 & 0x7F,
        (value >> 14) as u8 & 0x7F,
        (value >> 7) as u8 & 0x7F,
        value as u8 & 0x7F,
    ]
}

pub fn decode_id3_text(payload: &[u8]) -> Option<String> {
    if payload.is_empty() {
        return None;
    }
    let text = match payload[0] {
        0 => payload[1..].iter().map(|b| *b as char).collect::<String>(),
        1 => {
            let units: Vec<u16> = payload[1..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        2 => {
            let units: Vec<u16> = payload[1..]
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(&payload[1..]).into_owned(),
    };
    let cleaned = text.trim_end_matches('\0').trim().to_owned();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

pub fn decode_latin1_fixed(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| *b as char)
        .collect::<String>()
        .trim_end_matches('\0')
        .trim()
        .to_owned()
}

/// ID3v2 frame boundaries: (frame start including header, frame end, frame id).
pub fn id3v2_frames(
    bytes: &[u8],
    start: usize,
    end: usize,
    ver: u8,
) -> Vec<(usize, usize, [u8; 4])> {
    let mut frames = vec![];
    let mut pos = start;
    while pos + 10 <= end {
        let id: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap_or([0; 4]);
        if id[0] == 0 {
            break;
        }
        let size_bytes: [u8; 4] = bytes[pos + 4..pos + 8]
            .try_into()
            .unwrap_or([0; 4]);
        let size = if ver >= 4 {
            syncsafe(&size_bytes).unwrap_or(0) as usize
        } else {
            u32::from_be_bytes(size_bytes) as usize
        };
        let frame_end = pos + 10 + size;
        if size == 0 || frame_end > end {
            break;
        }
        frames.push((pos, frame_end, id));
        pos = frame_end;
    }
    frames
}

pub fn id3_v1_tail(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 128 {
        return None;
    }
    let at = bytes.len() - 128;
    (&bytes[at..at + 3] == b"TAG").then_some(at)
}

/// MP4 atom content range (the eight-byte header is excluded).
pub type AtomRange = (usize, usize);

pub fn atom_range(bytes: &[u8], start: usize, limit: usize) -> Option<AtomRange> {
    if start + 8 > limit {
        return None;
    }
    let size = u32::from_be_bytes(bytes[start..start + 4].try_into().ok()?) as usize;
    if size == 1 {
        let big = u64::from_be_bytes(bytes[start + 8..start + 16].try_into().ok()?) as usize;
        Some((start + 16, (start + big).min(limit)))
    } else if size == 0 {
        Some((start + 8, limit))
    } else if size >= 8 {
        Some((start + 8, (start + size).min(limit)))
    } else {
        None
    }
}

pub fn find_atom(
    bytes: &[u8],
    start: usize,
    limit: usize,
    kind: &[u8],
) -> Option<AtomRange> {
    let mut cursor = start;
    while cursor + 8 <= limit {
        if &bytes[cursor + 4..cursor + 8] == kind {
            return atom_range(bytes, cursor, limit);
        }
        let (_s, e) = atom_range(bytes, cursor, limit)?;
        cursor = e.max(cursor + 8);
    }
    None
}

/// FLAC Vorbis comment block payload and its offset in the file.
pub fn flac_vorbis_block(bytes: &[u8]) -> Option<(Vec<u8>, usize)> {
    if bytes.len() < 8 || &bytes[0..4] != b"fLaC" {
        return None;
    }
    let mut pos = 4usize;
    while pos + 4 <= bytes.len() {
        let header = bytes[pos];
        let len = ((bytes[pos + 1] as usize) << 16)
            | ((bytes[pos + 2] as usize) << 8)
            | bytes[pos + 3] as usize;
        pos += 4;
        if (header & 0x7F) == 4 {
            return Some((
                bytes[pos..(pos + len).min(bytes.len())].to_vec(),
                pos,
            ));
        }
        if header & 0x80 != 0 {
            return None;
        }
        pos += len;
    }
    None
}
