//! Generate assets/directoryfile.png and assets/directoryfile.ico with pure
//! Rust (standard library only). No PowerShell, no System.Drawing, no external
//! crates, no locale-dependent encoding issues.
//!
//!   rustc --edition 2021 -O tools/make_icon.rs -o make_icon.exe
//!   ./make_icon.exe                 # writes into ./assets relative to CWD
//!   ./make_icon.exe <project-root>  # writes into <project-root>/assets

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const SS: usize = 2; // 2x supersampling for smooth edges
const N: usize = 256 * SS;

type Rgba = [u8; 4];

struct Canvas {
    buf: Vec<Rgba>,
}

impl Canvas {
    fn new() -> Self {
        Self { buf: vec![[0, 0, 0, 0]; N * N] }
    }

    fn blend(&mut self, x: usize, y: usize, color: Rgba) {
        if x >= N || y >= N || color[3] == 0 {
            return;
        }
        let dst = &mut self.buf[y * N + x];
        let a = color[3] as f32 / 255.0;
        let da = dst[3] as f32 / 255.0;
        let oa = a + da * (1.0 - a);
        if oa <= 0.0 {
            return;
        }
        for i in 0..3 {
            let c = color[i] as f32 * a + dst[i] as f32 * da * (1.0 - a);
            dst[i] = (c / oa).round().clamp(0.0, 255.0) as u8;
        }
        dst[3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    /// Signed distance to a rounded rectangle in 256-unit design space.
    fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: Grad, stroke: Option<(Rgba, f32)>) {
        let x0 = x * SS as f32;
        let y0 = y * SS as f32;
        let ww = w * SS as f32;
        let hh = h * SS as f32;
        let rr = r * SS as f32;
        let min_x = (x0 - 2.0).max(0.0) as usize;
        let max_x = (x0 + ww + 2.0).min(N as f32) as usize;
        let min_y = (y0 - 2.0).max(0.0) as usize;
        let max_y = (y0 + hh + 2.0).min(N as f32) as usize;

        for py in min_y..max_y {
            for px in min_x..max_x {
                let cx = px as f32 + 0.5;
                let cy = py as f32 + 0.5;
                let qx = (cx - (x0 + ww * 0.5)).abs() - (ww * 0.5 - rr);
                let qy = (cy - (y0 + hh * 0.5)).abs() - (hh * 0.5 - rr);
                let dist = qx.max(qy).min(0.0)
                    + ((qx.max(0.0)).powi(2) + (qy.max(0.0)).powi(2)).sqrt()
                    - rr;
                let t = ((cy - y0) / hh).clamp(0.0, 1.0);
                if let Some((sc, sw)) = stroke {
                    if dist <= 0.0 {
                        self.blend(px, py, fill.at(t));
                    }
                    let half = sw * SS as f32 * 0.5;
                    if dist > -half && dist <= half {
                        self.blend(px, py, sc);
                    }
                } else if dist <= 0.0 {
                    self.blend(px, py, fill.at(t));
                }
            }
        }
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Rgba) {
        let x0 = (x * SS as f32) as usize;
        let y0 = (y * SS as f32) as usize;
        let x1 = ((x + w) * SS as f32).min(N as f32) as usize;
        let y1 = ((y + h) * SS as f32).min(N as f32) as usize;
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend(px, py, color);
            }
        }
    }

    fn downsample(&self, size: usize) -> Vec<Rgba> {
        let scale = N / size;
        let mut out = vec![[0, 0, 0, 0]; size * size];
        for y in 0..size {
            for x in 0..size {
                let mut acc = [0u32; 4];
                let mut count = 0u32;
                for sy in 0..scale {
                    for sx in 0..scale {
                        let p = self.buf[(y * scale + sy) * N + (x * scale + sx)];
                        for i in 0..4 {
                            acc[i] += p[i] as u32;
                        }
                        count += 1;
                    }
                }
                out[y * size + x] = [
                    (acc[0] / count) as u8,
                    (acc[1] / count) as u8,
                    (acc[2] / count) as u8,
                    (acc[3] / count) as u8,
                ];
            }
        }
        out
    }
}

#[derive(Clone, Copy)]
struct Grad {
    top: Rgba,
    bottom: Rgba,
}

impl Grad {
    fn at(self, t: f32) -> Rgba {
        [
            (self.top[0] as f32 * (1.0 - t) + self.bottom[0] as f32 * t).round() as u8,
            (self.top[1] as f32 * (1.0 - t) + self.bottom[1] as f32 * t).round() as u8,
            (self.top[2] as f32 * (1.0 - t) + self.bottom[2] as f32 * t).round() as u8,
            (self.top[3] as f32 * (1.0 - t) + self.bottom[3] as f32 * t).round() as u8,
        ]
    }
}

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Rgba {
    [r, g, b, a]
}

/// Reproduces the current blue rounded-square icon with the white folder and
/// vertical divider, matching assets/directoryfile.png and .ico.
fn draw_icon() -> Canvas {
    let mut c = Canvas::new();
    let bg = Grad {
        top: rgba(89, 153, 253, 255),
        bottom: rgba(31, 80, 215, 255),
    };
    let white = Grad { top: rgba(255, 255, 255, 255), bottom: rgba(255, 255, 255, 255) };

    // Rounded blue square.
    c.round_rect(8.0, 8.0, 240.0, 240.0, 48.0, bg, None);

    // White folder tab and body.
    c.round_rect(60.0, 72.0, 70.0, 34.0, 12.0, white, None);
    c.rect(60.0, 92.0, 70.0, 16.0, rgba(255, 255, 255, 255));
    c.round_rect(58.0, 96.0, 140.0, 84.0, 16.0, white, None);

    // Vertical divider: restore the background gradient inside the folder.
    let y0 = (110.0 * SS as f32) as usize;
    let y1 = (173.0 * SS as f32) as usize;
    let x0 = (146.0 * SS as f32) as usize;
    let x1 = (154.0 * SS as f32) as usize;
    for py in y0..y1 {
        let t = (py as f32 / N as f32 * 256.0 - 8.0) / 240.0;
        let color = bg.at(t.clamp(0.0, 1.0));
        for px in x0..x1 {
            c.blend(px, py, color);
        }
    }
    c
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[tag.as_slice(), data].concat()).to_be_bytes());
}

struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    bits: u32,
}

impl BitWriter {
    fn new() -> Self {
        Self { out: Vec::new(), acc: 0, bits: 0 }
    }
    fn push(&mut self, bits: u32, value: u32) {
        self.acc |= value << self.bits;
        self.bits += bits;
        while self.bits >= 8 {
            self.out.push((self.acc & 0xff) as u8);
            self.acc >>= 8;
            self.bits -= 8;
        }
    }
    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push((self.acc & 0xff) as u8);
        }
        self.out
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31,
    35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
];
const LEN_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2,
    3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129,
    193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097,
    6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6,
    6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13,
];

fn rev_bits(v: u32, n: u32) -> u32 {
    let mut r = 0u32;
    for i in 0..n {
        r = (r << 1) | ((v >> i) & 1);
    }
    r
}

fn emit_lit(bw: &mut BitWriter, lit: u8) {
    if lit <= 143 {
        bw.push(8, rev_bits(0x30 + lit as u32, 8));
    } else {
        bw.push(9, rev_bits(0x190 + (lit - 144) as u32, 9));
    }
}

fn emit_len(bw: &mut BitWriter, len: usize) {
    let mut idx = 28;
    for i in 0..28 {
        if len < LEN_BASE[i + 1] as usize {
            idx = i;
            break;
        }
    }
    let code = 257 + idx;
    if code <= 279 {
        bw.push(7, rev_bits((code - 256) as u32, 7));
    } else {
        bw.push(8, rev_bits(0xC0 + (code - 280) as u32, 8));
    }
    let extra = len - LEN_BASE[idx] as usize;
    if LEN_EXTRA[idx] > 0 {
        bw.push(LEN_EXTRA[idx], extra as u32);
    }
}

fn emit_dist(bw: &mut BitWriter, dist: usize) {
    let mut idx = 29;
    for (i, &base) in DIST_BASE.iter().enumerate() {
        let next = if i < 29 { DIST_BASE[i + 1] as usize } else { 24578 };
        if dist < next && dist >= base as usize {
            idx = i;
            break;
        }
    }
    bw.push(5, rev_bits(idx as u32, 5));
    if DIST_EXTRA[idx] > 0 {
        bw.push(DIST_EXTRA[idx], (dist - DIST_BASE[idx] as usize) as u32);
    }
}

fn hash3(d: &[u8], i: usize) -> usize {
    (((d[i] as usize) << 10) ^ ((d[i + 1] as usize) << 5) ^ (d[i + 2] as usize)) & 0x7fff
}

/// A small LZ77 compressor with RFC 1951 fixed Huffman codes.
fn deflate_fixed(data: &[u8]) -> Vec<u8> {
    let mut bw = BitWriter::new();
    bw.push(1, 1); // BFINAL
    bw.push(2, 1); // BTYPE=01 (fixed Huffman)
    let mut table = vec![usize::MAX; 32768];
    let mut pos = 0;
    while pos < data.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        if pos + 3 <= data.len() {
            let key = hash3(data, pos);
            let mut cand = table[key];
            let mut steps = 0;
            while cand != usize::MAX && pos - cand <= 32768 && steps < 64 {
                let max_len = (data.len() - pos).min(258);
                let mut len = 0;
                while len < max_len && data[cand + len] == data[pos + len] {
                    len += 1;
                }
                if len >= 3 && len > best_len {
                    best_len = len;
                    best_dist = pos - cand;
                    if len >= 258 {
                        break;
                    }
                }
                cand = table[hash3(data, cand)];
                steps += 1;
            }
            table[key] = pos;
        }
        if best_len >= 3 {
            emit_len(&mut bw, best_len);
            emit_dist(&mut bw, best_dist);
            for k in 1..best_len {
                if pos + k + 3 <= data.len() {
                    let kk = hash3(data, pos + k);
                    table[kk] = pos + k;
                }
            }
            pos += best_len;
        } else {
            emit_lit(&mut bw, data[pos]);
            pos += 1;
        }
    }
    bw.push(7, 0); // end of block
    bw.finish()
}

/// Zlib stream with DEFLATE compression.
fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    out.extend_from_slice(&deflate_fixed(data));
    let adler = data.iter().fold((1u32, 0u32), |(a, b), &x| {
        ((a + x as u32) % 65521, (b + a + x as u32) % 65521)
    });
    out.extend_from_slice(&((adler.1 << 16) | adler.0).to_be_bytes());
    out
}

fn encode_png(pixels: &[Rgba], size: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity(size * (1 + size * 4));
    for row in pixels.chunks(size) {
        raw.push(0); // filter type None
        for &[r, g, b, a] in row {
            raw.extend_from_slice(&[r, g, b, a]);
        }
    }
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(size as u32).to_be_bytes());
    ihdr.extend_from_slice(&(size as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png_chunk(&mut png, b"IHDR", &ihdr);
    png_chunk(&mut png, b"IDAT", &zlib_compress(&raw));
    png_chunk(&mut png, b"IEND", &[]);
    png
}

fn write_ico(path: &Path, canvas: &Canvas, sizes: &[usize]) {
    // PNG-compressed icon entries, matching the shipped assets/directoryfile.ico
    // (much smaller than uncompressed 32-bit DIBs and accepted by rc.exe).
    let entries: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&s| encode_png(&canvas.downsample(s), s))
        .collect();
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len();
    for (i, &s) in sizes.iter().enumerate() {
        out.push(if s >= 256 { 0 } else { s as u8 });
        out.push(if s >= 256 { 0 } else { s as u8 });
        out.push(0); // colour count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(entries[i].len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += entries[i].len();
    }
    for entry in entries {
        out.extend_from_slice(&entry);
    }
    fs::write(path, out).expect("write ico");
}

fn main() {
    let root = env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let assets = root.join("assets");
    fs::create_dir_all(&assets).expect("create assets");
    let canvas = draw_icon();
    let png256 = encode_png(&canvas.downsample(256), 256);
    let png = assets.join("directoryfile.png");
    let ico = assets.join("directoryfile.ico");
    fs::write(&png, &png256).expect("write png");
    write_ico(&ico, &canvas, &[16, 20, 24, 32, 40, 48, 64, 96, 128, 256]);
    println!("Created {} and {}", png.display(), ico.display());
}
