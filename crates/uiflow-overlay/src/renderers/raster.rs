//! Small software rasterizer used by procedural avatars and the escalation card.

use super::image_io::RgbaImage;

pub(crate) const FONT_WIDTH: u32 = 5;
const FONT_ADVANCE: u32 = 6;

pub(crate) fn clamp_u8(value: f64) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

pub(crate) fn parse_hex_color(input: &str, fallback: [u8; 4]) -> [u8; 4] {
    let hex = input.trim().trim_start_matches('#');
    let parse_pair = |range: std::ops::Range<usize>| -> Option<u8> {
        let slice = hex.get(range)?;
        u8::from_str_radix(slice, 16).ok()
    };
    match hex.len() {
        6 => match (parse_pair(0..2), parse_pair(2..4), parse_pair(4..6)) {
            (Some(r), Some(g), Some(b)) => [r, g, b, 255],
            _ => fallback,
        },
        8 => match (
            parse_pair(0..2),
            parse_pair(2..4),
            parse_pair(4..6),
            parse_pair(6..8),
        ) {
            (Some(r), Some(g), Some(b), Some(a)) => [r, g, b, a],
            _ => fallback,
        },
        _ => fallback,
    }
}

pub(crate) fn fill_rect(
    canvas: &mut RgbaImage,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    color: [u8; 4],
) {
    for py in y..y.saturating_add(height as i32) {
        for px in x..x.saturating_add(width as i32) {
            canvas.set_pixel(px, py, color);
        }
    }
}

pub(crate) fn stroke_rect(
    canvas: &mut RgbaImage,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    color: [u8; 4],
) {
    if width == 0 || height == 0 {
        return;
    }
    let right = x + width as i32 - 1;
    let bottom = y + height as i32 - 1;
    for px in x..=right {
        canvas.set_pixel(px, y, color);
        canvas.set_pixel(px, bottom, color);
    }
    for py in y..=bottom {
        canvas.set_pixel(x, py, color);
        canvas.set_pixel(right, py, color);
    }
}

pub(crate) fn fill_ellipse(
    canvas: &mut RgbaImage,
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    color: [u8; 4],
) {
    if rx <= 0.0 || ry <= 0.0 {
        return;
    }
    let min_x = ((cx - rx).floor() as i32).max(0);
    let max_x = ((cx + rx).ceil() as i32).min(canvas.width as i32 - 1);
    let min_y = ((cy - ry).floor() as i32).max(0);
    let max_y = ((cy + ry).ceil() as i32).min(canvas.height as i32 - 1);
    if min_x > max_x || min_y > max_y {
        return;
    }
    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let dx = (px as f64 + 0.5 - cx) / rx;
            let dy = (py as f64 + 0.5 - cy) / ry;
            if dx * dx + dy * dy <= 1.0 {
                canvas.blend_pixel(px, py, color);
            }
        }
    }
}

/// Even-odd scanline polygon fill for vector fallback shapes.
pub(crate) fn fill_polygon(canvas: &mut RgbaImage, points: &[(f64, f64)], color: [u8; 4]) {
    if points.len() < 3 {
        return;
    }
    let mut min_y = f64::MAX;
    let mut max_y = f64::MIN;
    for &(_, y) in points {
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let start_y = (min_y.floor() as i32).max(0);
    let end_y = (max_y.ceil() as i32).min(canvas.height as i32 - 1);
    if start_y > end_y {
        return;
    }
    let mut intersections = Vec::new();
    for py in start_y..=end_y {
        intersections.clear();
        let scan_y = py as f64 + 0.5;
        for i in 0..points.len() {
            let (x0, y0) = points[i];
            let (x1, y1) = points[(i + 1) % points.len()];
            let crosses = (y0 <= scan_y && y1 > scan_y) || (y1 <= scan_y && y0 > scan_y);
            if crosses {
                let t = (scan_y - y0) / (y1 - y0);
                intersections.push(x0 + t * (x1 - x0));
            }
        }
        intersections.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut idx = 0usize;
        while idx + 1 < intersections.len() {
            let x_start = intersections[idx].ceil() as i32;
            let x_end = intersections[idx + 1].floor() as i32;
            for px in x_start.max(0)..=x_end.min(canvas.width as i32 - 1) {
                canvas.blend_pixel(px, py, color);
            }
            idx += 2;
        }
    }
}

pub(crate) fn glyph_rows(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b11111,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        '-' => [0, 0, 0, 0b11111, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 0b11111],
        '.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        ':' => [0, 0b01100, 0b01100, 0, 0b01100, 0b01100, 0],
        '/' => [0b00001, 0b00010, 0b00100, 0b00100, 0b01000, 0b10000, 0],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0, 0b00100],
        '?' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0, 0b00100],
        '(' => [
            0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
        ],
        ')' => [
            0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
        ],
        _ => [0; 7],
    }
}

pub(crate) fn text_width(text: &str, scale: u32) -> u32 {
    let count = text.chars().count() as u32;
    if count == 0 {
        return 0;
    }
    (count * FONT_ADVANCE).saturating_sub(1) * scale.max(1)
}

pub(crate) fn draw_text(
    canvas: &mut RgbaImage,
    text: &str,
    x: i32,
    y: i32,
    scale: u32,
    color: [u8; 4],
) {
    let scale = scale.max(1);
    let mut cursor_x = x;
    for ch in text.chars() {
        let rows = glyph_rows(ch);
        for (row_idx, bits) in rows.iter().enumerate() {
            for col in 0..FONT_WIDTH {
                if (bits >> (4 - col)) & 1 != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            canvas.blend_pixel(
                                cursor_x + (col * scale) as i32 + sx as i32,
                                y + (row_idx as u32 * scale) as i32 + sy as i32,
                                color,
                            );
                        }
                    }
                }
            }
        }
        cursor_x += (FONT_ADVANCE * scale) as i32;
    }
}

pub(crate) fn truncate_text(text: &str, max_chars: usize) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                ' '
            }
        })
        .collect();
    if cleaned.chars().count() <= max_chars {
        return cleaned;
    }
    if max_chars <= 1 {
        return cleaned.chars().take(max_chars).collect();
    }
    let mut out: String = cleaned.chars().take(max_chars - 1).collect();
    out.push('.');
    out
}

/// Deterministic pseudo-random-ish hue rotation helper for procedural fallbacks.
pub(crate) fn hsv_to_rgb(h: f64, s: f64, v: f64) -> [u8; 4] {
    let h = h.rem_euclid(360.0) / 60.0;
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        clamp_u8((r + m) * 255.0),
        clamp_u8((g + m) * 255.0),
        clamp_u8((b + m) * 255.0),
        255,
    ]
}
