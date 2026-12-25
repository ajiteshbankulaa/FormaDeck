#![allow(dead_code)]

pub mod schema;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn temp_dir(label: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "uiflow-assets-test-{}-{id}-{label}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

pub fn copy_dir_all(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).expect("create destination dir");
    for entry in std::fs::read_dir(src).expect("read source dir") {
        let entry = entry.expect("dir entry");
        let target = dst.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_dir_all(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy file");
        }
    }
}

pub fn schemas_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas")
}

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

pub fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    out
}

fn zlib_zero_rows(width: u32, height: u32) -> Vec<u8> {
    let row_bytes = width as usize * 4 + 1;
    let mut raw = vec![0u8; row_bytes * height as usize];
    let mut encoder =
        flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&raw).unwrap();
    raw.clear();
    encoder.finish().unwrap()
}

fn png_ihdr(width: u32, height: u32) -> Vec<u8> {
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    ihdr
}

pub fn make_png(width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    out.extend_from_slice(&png_chunk(b"IHDR", &png_ihdr(width, height)));
    out.extend_from_slice(&png_chunk(b"IDAT", &zlib_zero_rows(width, height)));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}

fn fctl(sequence: u32, width: u32, height: u32) -> Vec<u8> {
    let mut data = Vec::with_capacity(26);
    data.extend_from_slice(&sequence.to_be_bytes());
    data.extend_from_slice(&width.to_be_bytes());
    data.extend_from_slice(&height.to_be_bytes());
    data.extend_from_slice(&0u32.to_be_bytes());
    data.extend_from_slice(&0u32.to_be_bytes());
    data.extend_from_slice(&1u16.to_be_bytes());
    data.extend_from_slice(&10u16.to_be_bytes());
    data.push(0);
    data.push(0);
    data
}

pub fn make_apng(width: u32, height: u32) -> Vec<u8> {
    let frame = zlib_zero_rows(width, height);
    let mut actl = Vec::new();
    actl.extend_from_slice(&2u32.to_be_bytes());
    actl.extend_from_slice(&0u32.to_be_bytes());
    let mut fdat = Vec::new();
    fdat.extend_from_slice(&2u32.to_be_bytes());
    fdat.extend_from_slice(&frame);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    out.extend_from_slice(&png_chunk(b"IHDR", &png_ihdr(width, height)));
    out.extend_from_slice(&png_chunk(b"acTL", &actl));
    out.extend_from_slice(&png_chunk(b"fcTL", &fctl(0, width, height)));
    out.extend_from_slice(&png_chunk(b"IDAT", &frame));
    out.extend_from_slice(&png_chunk(b"fcTL", &fctl(1, width, height)));
    out.extend_from_slice(&png_chunk(b"fdAT", &fdat));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}

fn riff_webp(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(b"WEBP");
    for (fourcc, data) in chunks {
        body.extend_from_slice(*fourcc);
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(data);
        if data.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

pub fn make_webp_vp8x(width: u32, height: u32, animated: bool) -> Vec<u8> {
    let w = width - 1;
    let h = height - 1;
    let mut data = vec![0u8; 10];
    if animated {
        data[0] |= 0x02;
    }
    data[4] = (w & 0xff) as u8;
    data[5] = ((w >> 8) & 0xff) as u8;
    data[6] = ((w >> 16) & 0xff) as u8;
    data[7] = (h & 0xff) as u8;
    data[8] = ((h >> 8) & 0xff) as u8;
    data[9] = ((h >> 16) & 0xff) as u8;
    riff_webp(&[(b"VP8X", data)])
}

pub fn make_webp_vp8(width: u32, height: u32) -> Vec<u8> {
    let mut data = vec![0x10, 0x00, 0x00, 0x9d, 0x01, 0x2a];
    data.extend_from_slice(&((width & 0x3fff) as u16).to_le_bytes());
    data.extend_from_slice(&((height & 0x3fff) as u16).to_le_bytes());
    riff_webp(&[(b"VP8 ", data)])
}

pub fn make_webp_vp8l(width: u32, height: u32) -> Vec<u8> {
    let bits = u64::from(width - 1) | (u64::from(height - 1) << 14);
    let data = vec![
        0x2f,
        (bits & 0xff) as u8,
        ((bits >> 8) & 0xff) as u8,
        ((bits >> 16) & 0xff) as u8,
        ((bits >> 24) & 0xff) as u8,
    ];
    riff_webp(&[(b"VP8L", data)])
}

pub fn make_gif(width: u16, height: u16) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&[0x00, 0x00, 0x00, 0x3B]);
    out
}

pub fn make_jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08];
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&[0x03, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xFF, 0xD9]);
    out
}

pub fn make_wav() -> Vec<u8> {
    let samples: Vec<i16> = (0..64)
        .map(|i| ((i as f32 * 0.3).sin() * 8000.0) as i16)
        .collect();
    let mut data = Vec::new();
    for sample in &samples {
        data.extend_from_slice(&sample.to_le_bytes());
    }
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&8000u32.to_le_bytes());
    fmt.extend_from_slice(&16000u32.to_le_bytes());
    fmt.extend_from_slice(&2u16.to_le_bytes());
    fmt.extend_from_slice(&16u16.to_le_bytes());
    let mut body = b"WAVE".to_vec();
    body.extend_from_slice(b"fmt ");
    body.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
    body.extend_from_slice(&fmt);
    body.extend_from_slice(b"data");
    body.extend_from_slice(&(data.len() as u32).to_le_bytes());
    body.extend_from_slice(&data);
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

pub fn make_ogg() -> Vec<u8> {
    let mut out = b"OggS".to_vec();
    out.push(0); // version
    out.push(2); // header type: beginning of stream
    out.extend_from_slice(&0u64.to_le_bytes()); // granule position
    out.extend_from_slice(&1u32.to_le_bytes()); // serial
    out.extend_from_slice(&0u32.to_le_bytes()); // sequence
    out.extend_from_slice(&0u32.to_le_bytes()); // crc (not checked by validator)
    out.push(1); // one segment
    out.push(30); // segment length
    out.extend_from_slice(b"\x01vorbis");
    out.extend_from_slice(&[0u8; 23]);
    out
}

pub fn make_glb(json: &serde_json::Value) -> Vec<u8> {
    let mut chunk = serde_json::to_vec(json).unwrap();
    while chunk.len() % 4 != 0 {
        chunk.push(b' ');
    }
    let total = 12 + 8 + chunk.len();
    let mut out = Vec::new();
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&chunk);
    out
}

pub fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create parent dirs");
    }
    std::fs::write(path, bytes).expect("write fixture file");
}
