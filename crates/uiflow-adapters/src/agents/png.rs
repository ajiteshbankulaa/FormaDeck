//! Dependency-free Petdex-compatible placeholder spritesheet renderer.
//!
//! Codex pets require an 8x9 grid of 192x208 frames (1536x1872 pixels). This
//! module encodes a small 4-bit indexed PNG (with a stored-block zlib stream)
//! using the active theme's accent and status colors.

use uiflow_core::{hex_decode, ThemeManifest};

pub(crate) const PET_FRAME_WIDTH: u32 = 192;
pub(crate) const PET_FRAME_HEIGHT: u32 = 208;
pub(crate) const PET_COLUMNS: u32 = 8;
pub(crate) const PET_ROWS: u32 = 9;
pub(crate) const PET_SHEET_WIDTH: u32 = PET_FRAME_WIDTH * PET_COLUMNS;
pub(crate) const PET_SHEET_HEIGHT: u32 = PET_FRAME_HEIGHT * PET_ROWS;

/// Read PNG dimensions from the IHDR chunk, if `bytes` starts with a PNG signature.
pub(crate) fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != SIGNATURE {
        return None;
    }
    if &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((width, height))
}

fn parse_hex(hex: &str, fallback: [u8; 3]) -> [u8; 3] {
    let digits = hex.strip_prefix('#').unwrap_or(hex);
    match hex_decode(digits) {
        Ok(bytes) if bytes.len() >= 3 => [bytes[0], bytes[1], bytes[2]],
        _ => fallback,
    }
}

fn palette(theme: &ThemeManifest) -> [[u8; 3]; 16] {
    let tokens = &theme.tokens;
    let fallback_ansi = |index: usize| -> [u8; 3] {
        match index {
            0 => [11, 15, 20],
            1..=6 => [(index as u8) * 40, 160, 160],
            _ => [160, 160, 160],
        }
    };
    let mut palette = [[0u8; 3]; 16];
    palette[0] = [0, 0, 0]; // transparent via tRNS
    palette[1] = parse_hex(&tokens.accent, [88, 166, 255]);
    palette[2] = parse_hex(&tokens.foreground, [230, 237, 243]);
    palette[3] = parse_hex(&tokens.success, [63, 185, 80]);
    palette[4] = parse_hex(&tokens.warning, [210, 153, 34]);
    palette[5] = parse_hex(&tokens.danger, [248, 81, 73]);
    palette[6] = parse_hex(&tokens.info, [88, 166, 255]);
    palette[7] = parse_hex(&tokens.background, [11, 15, 20]);
    palette[8] = parse_hex(&tokens.surface, [18, 24, 33]);
    palette[9] = parse_hex(&tokens.surface_elevated, [26, 34, 46]);
    for index in 0..6 {
        palette[10 + index] =
            parse_hex(&tokens.ansi[1 + index], fallback_ansi(1 + index));
    }
    palette
}

fn set_pixel(raw: &mut [u8], stride: usize, x: i32, y: i32, index: u8) {
    if x < 0 || y < 0 || x >= PET_SHEET_WIDTH as i32 || y >= PET_SHEET_HEIGHT as i32 {
        return;
    }
    let offset = y as usize * stride + 1 + (x as usize) / 2;
    if x % 2 == 0 {
        raw[offset] = (raw[offset] & 0x0f) | ((index & 0x0f) << 4);
    } else {
        raw[offset] = (raw[offset] & 0xf0) | (index & 0x0f);
    }
}

fn draw_ellipse(raw: &mut [u8], stride: usize, cx: i32, cy: i32, rx: i32, ry: i32, index: u8) {
    for dy in -ry..=ry {
        for dx in -rx..=rx {
            let nx = dx as f64 / rx as f64;
            let ny = dy as f64 / ry as f64;
            if nx * nx + ny * ny <= 1.0 {
                set_pixel(raw, stride, cx + dx, cy + dy, index);
            }
        }
    }
}

fn draw_rect(raw: &mut [u8], stride: usize, x: i32, y: i32, width: i32, height: i32, index: u8) {
    for dy in 0..height {
        for dx in 0..width {
            set_pixel(raw, stride, x + dx, y + dy, index);
        }
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (index, slot) in table.iter_mut().enumerate() {
        let mut value = index as u32;
        for _ in 0..8 {
            value = if value & 1 != 0 {
                0xEDB8_8320 ^ (value >> 1)
            } else {
                value >> 1
            };
        }
        *slot = value;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc = table[((crc ^ byte as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MODULUS: u32 = 65_521;
    let mut a = 1u32;
    let mut b = 0u32;
    for chunk in bytes.chunks(5_552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= MODULUS;
        b %= MODULUS;
    }
    (b << 16) | a
}

fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + raw.len() / 65_535 * 5 + 16);
    out.push(0x78);
    out.push(0x01);
    if raw.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
    }
    let mut offset = 0usize;
    while offset < raw.len() {
        let chunk_len = (raw.len() - offset).min(65_535);
        let is_final = offset + chunk_len == raw.len();
        out.push(if is_final { 0x01 } else { 0x00 });
        let len = chunk_len as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(&raw[offset..offset + chunk_len]);
        offset += chunk_len;
    }
    out.extend_from_slice(&adler32(raw).to_be_bytes());
    out
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Render a valid 1536x1872 Petdex 8x9 placeholder spritesheet for `theme`.
pub(crate) fn render_petdex_spritesheet(theme: &ThemeManifest) -> Vec<u8> {
    let width = PET_SHEET_WIDTH;
    let height = PET_SHEET_HEIGHT;
    let stride = 1 + (width as usize) / 2;
    let mut raw = vec![0u8; stride * height as usize];

    let badge_by_row = [3u8, 6, 6, 1, 3, 5, 4, 3, 6];
    for row in 0..PET_ROWS {
        let frame_y = (row * PET_FRAME_HEIGHT) as i32;
        let badge = badge_by_row[row as usize];
        for col in 0..PET_COLUMNS {
            let frame_x = (col * PET_FRAME_WIDTH) as i32;
            let bob = if row == 0 || row == 7 {
                ((col % 4) as i32 - 1) * 3
            } else {
                0
            };
            let blink = (col + row) % 4 == 2;

            let cx = frame_x + 96;
            let cy = frame_y + 136 + bob;
            draw_ellipse(&mut raw, stride, cx, cy, 52, 48, 1);
            draw_ellipse(&mut raw, stride, cx, cy + 14, 28, 24, 9);

            let eye_height = if blink { 4 } else { 14 };
            draw_rect(&mut raw, stride, frame_x + 74, frame_y + 122 + bob, 10, eye_height, 2);
            draw_rect(&mut raw, stride, frame_x + 108, frame_y + 122 + bob, 10, eye_height, 2);
            draw_rect(&mut raw, stride, frame_x + 88, frame_y + 150 + bob, 16, 16, badge);
        }
    }

    let mut png = Vec::new();
    png.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[4, 3, 0, 0, 0]);
    push_chunk(&mut png, b"IHDR", &ihdr);

    let mut plte = Vec::with_capacity(16 * 3);
    for color in palette(theme) {
        plte.extend_from_slice(&color);
    }
    push_chunk(&mut png, b"PLTE", &plte);
    push_chunk(&mut png, b"tRNS", &[0x00]);

    let idat = zlib_stored(&raw);
    push_chunk(&mut png, b"IDAT", &idat);
    push_chunk(&mut png, b"IEND", &[]);
    png
}
