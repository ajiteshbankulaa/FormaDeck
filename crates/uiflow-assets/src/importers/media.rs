//! Strict media validation: magic-byte verification, decoded-surface limits, and pack budgets.

use serde_json::Value;

use crate::error::{AssetsError, AssetsResult};

/// Hard upper bound for a single pack (archive plus extracted payload): 15 MiB.
pub const MAX_PACK_BYTES: u64 = 15 * 1024 * 1024;
/// Upper bound for JSON manifests (`theme.v1.json`, `pet.json`, `theme.json`, ...).
pub const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
/// Maximum decoded width or height of any raster or vector canvas.
pub const MAX_DECODED_DIMENSION: u32 = 4096;
/// Maximum decoded surface area (width * height) in pixels.
pub const MAX_DECODED_SURFACE_PIXELS: u64 = 4096 * 4096;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// Hard limits applied while importing or validating media assets and packs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaLimits {
    /// Total pack budget in bytes (default 15 MiB).
    pub max_pack_bytes: u64,
    /// Maximum decoded width and height in pixels (default 4096).
    pub max_dimension: u32,
    /// Maximum decoded surface area in pixels (default 4096 x 4096).
    pub max_surface_pixels: u64,
}

impl Default for MediaLimits {
    fn default() -> Self {
        Self {
            max_pack_bytes: MAX_PACK_BYTES,
            max_dimension: MAX_DECODED_DIMENSION,
            max_surface_pixels: MAX_DECODED_SURFACE_PIXELS,
        }
    }
}

impl MediaLimits {
    /// Standard FormaDeck limits (15 MiB pack, 4096 x 4096 decoded surface).
    pub fn standard() -> Self {
        Self::default()
    }

    /// Reject zero, oversized, or over-surface decoded dimensions.
    pub fn check_dimensions(&self, path: &str, width: u32, height: u32) -> AssetsResult<()> {
        if width == 0 || height == 0 {
            return Err(AssetsError::InvalidMedia {
                path: path.to_string(),
                reason: format!("decoded dimensions must be positive, got {width}x{height}"),
            });
        }
        if width > self.max_dimension || height > self.max_dimension {
            return Err(AssetsError::LimitExceeded(format!(
                "'{path}' decoded dimensions {width}x{height} exceed the {}px per-axis limit",
                self.max_dimension
            )));
        }
        let surface = u64::from(width) * u64::from(height);
        if surface > self.max_surface_pixels {
            return Err(AssetsError::LimitExceeded(format!(
                "'{path}' decoded surface {width}x{height} ({surface} px) exceeds the {} px limit",
                self.max_surface_pixels
            )));
        }
        Ok(())
    }
}

/// Media kinds recognized by the strict validator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Png,
    Apng,
    Webp,
    Gif,
    Jpeg,
    Svg,
    LottieJson,
    Gltf,
    Vrm3d,
    Wav,
    Ogg,
}

impl MediaKind {
    /// Stable lowercase name used in diagnostics and manifests.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Apng => "apng",
            Self::Webp => "webp",
            Self::Gif => "gif",
            Self::Jpeg => "jpeg",
            Self::Svg => "svg",
            Self::LottieJson => "lottie_json",
            Self::Gltf => "gltf",
            Self::Vrm3d => "vrm",
            Self::Wav => "wav",
            Self::Ogg => "ogg",
        }
    }

    /// True for image-like kinds that may appear in Clawd assets.
    pub fn is_image(&self) -> bool {
        matches!(
            self,
            Self::Png | Self::Apng | Self::Webp | Self::Gif | Self::Jpeg | Self::Svg
        )
    }

    /// True for audio kinds.
    pub fn is_audio(&self) -> bool {
        matches!(self, Self::Wav | Self::Ogg)
    }
}

/// Facts extracted by the validator for a single media asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaInfo {
    pub kind: MediaKind,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub byte_len: u64,
    pub animated: bool,
}

/// Running byte budget that enforces the 15 MiB pack limit.
#[derive(Debug, Clone)]
pub struct PackBudget {
    limits: MediaLimits,
    used_bytes: u64,
}

impl PackBudget {
    pub fn new(limits: MediaLimits) -> Self {
        Self {
            limits,
            used_bytes: 0,
        }
    }

    pub fn standard() -> Self {
        Self::new(MediaLimits::default())
    }

    /// Account for `bytes` more payload, failing when the pack limit is crossed.
    pub fn consume(&mut self, bytes: u64) -> AssetsResult<()> {
        let next = self
            .used_bytes
            .checked_add(bytes)
            .ok_or_else(|| AssetsError::LimitExceeded("pack size overflow".to_string()))?;
        if next > self.limits.max_pack_bytes {
            return Err(AssetsError::LimitExceeded(format!(
                "pack payload of {next} bytes exceeds the {} byte (15 MB) limit",
                self.limits.max_pack_bytes
            )));
        }
        self.used_bytes = next;
        Ok(())
    }

    pub fn used_bytes(&self) -> u64 {
        self.used_bytes
    }

    pub fn remaining_bytes(&self) -> u64 {
        self.limits.max_pack_bytes.saturating_sub(self.used_bytes)
    }

    pub fn limits(&self) -> &MediaLimits {
        &self.limits
    }
}

/// Validate `bytes` as one of the `allowed` media kinds under `limits`.
pub fn validate_media(
    bytes: &[u8],
    path: &str,
    allowed: &[MediaKind],
    limits: &MediaLimits,
) -> AssetsResult<MediaInfo> {
    if bytes.is_empty() {
        return Err(AssetsError::InvalidMedia {
            path: path.to_string(),
            reason: "file is empty".to_string(),
        });
    }
    if bytes.len() as u64 > limits.max_pack_bytes {
        return Err(AssetsError::LimitExceeded(format!(
            "'{path}' is {} bytes, above the {} byte (15 MB) pack limit",
            bytes.len(),
            limits.max_pack_bytes
        )));
    }
    let info = inspect_media(bytes, path, limits)?;
    if !allowed.contains(&info.kind) {
        let expected = allowed
            .iter()
            .map(|k| k.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(AssetsError::InvalidMedia {
            path: path.to_string(),
            reason: format!(
                "file content is {} but only [{expected}] is allowed",
                info.kind.as_str()
            ),
        });
    }
    Ok(info)
}

/// Validate any supported media kind without an allowlist.
pub fn validate_media_auto(bytes: &[u8], path: &str, limits: &MediaLimits) -> AssetsResult<MediaInfo> {
    if bytes.is_empty() {
        return Err(AssetsError::InvalidMedia {
            path: path.to_string(),
            reason: "file is empty".to_string(),
        });
    }
    if bytes.len() as u64 > limits.max_pack_bytes {
        return Err(AssetsError::LimitExceeded(format!(
            "'{path}' is {} bytes, above the {} byte (15 MB) pack limit",
            bytes.len(),
            limits.max_pack_bytes
        )));
    }
    inspect_media(bytes, path, limits)
}

/// Identify a media kind from magic bytes and lightweight structure checks.
/// Returns `None` when the bytes do not match any supported media kind.
pub fn detect_media_kind(bytes: &[u8]) -> Option<MediaKind> {
    if bytes.starts_with(&PNG_SIGNATURE) {
        return Some(if png_has_animated_chunks(bytes) {
            MediaKind::Apng
        } else {
            MediaKind::Png
        });
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some(MediaKind::Webp);
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WAVE" {
        return Some(MediaKind::Wav);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(MediaKind::Gif);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(MediaKind::Jpeg);
    }
    if bytes.starts_with(b"OggS") {
        return Some(MediaKind::Ogg);
    }
    if bytes.starts_with(b"glTF") {
        return glb_json_value(bytes).ok().map(|v| {
            if json_is_vrm(&v) {
                MediaKind::Vrm3d
            } else {
                MediaKind::Gltf
            }
        });
    }
    if let Some(text) = trimmed_utf8(bytes) {
        if text.starts_with('<') {
            if text.to_ascii_lowercase().contains("<svg") {
                return Some(MediaKind::Svg);
            }
            return None;
        }
        if text.starts_with('{') {
            let value: Value = serde_json::from_str(text).ok()?;
            let obj = value.as_object()?;
            if obj.get("asset").and_then(|a| a.get("version")).is_some() {
                return Some(if json_is_vrm(&value) {
                    MediaKind::Vrm3d
                } else {
                    MediaKind::Gltf
                });
            }
            if json_is_lottie_like(obj) {
                return Some(MediaKind::LottieJson);
            }
        }
    }
    None
}

fn inspect_media(bytes: &[u8], path: &str, limits: &MediaLimits) -> AssetsResult<MediaInfo> {
    if bytes.starts_with(&PNG_SIGNATURE) {
        return inspect_png(bytes, path, limits);
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return inspect_webp(bytes, path, limits);
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WAVE" {
        return inspect_wav(bytes, path);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return inspect_gif(bytes, path, limits);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return inspect_jpeg(bytes, path, limits);
    }
    if bytes.starts_with(b"OggS") {
        return inspect_ogg(bytes, path);
    }
    if bytes.starts_with(b"glTF") {
        return inspect_glb(bytes, path);
    }
    if let Some(text) = trimmed_utf8(bytes) {
        if text.starts_with('<') {
            return inspect_svg(text, path, bytes.len());
        }
        if text.starts_with('{') {
            let value: Value = serde_json::from_str(text).map_err(|e| AssetsError::InvalidMedia {
                path: path.to_string(),
                reason: format!("invalid JSON document: {e}"),
            })?;
            return inspect_json_media(&value, bytes.len(), path, limits);
        }
    }
    Err(AssetsError::InvalidMedia {
        path: path.to_string(),
        reason: "unrecognized media signature".to_string(),
    })
}

fn trimmed_utf8(bytes: &[u8]) -> Option<&str> {
    let rest = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    std::str::from_utf8(rest).ok().map(str::trim_start)
}

fn json_is_lottie_like(obj: &serde_json::Map<String, Value>) -> bool {
    ["v", "fr", "ip", "op", "layers"]
        .iter()
        .any(|key| obj.contains_key(*key))
}

fn json_is_vrm(value: &Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    if let Some(exts) = obj.get("extensions").and_then(Value::as_object) {
        if exts.contains_key("VRM") || exts.contains_key("VRMC_vrm") {
            return true;
        }
    }
    obj.get("extensionsUsed")
        .and_then(Value::as_array)
        .is_some_and(|used| {
            used.iter()
                .filter_map(Value::as_str)
                .any(|name| name == "VRM" || name == "VRMC_vrm")
        })
}

fn inspect_json_media(
    value: &Value,
    byte_len: usize,
    path: &str,
    limits: &MediaLimits,
) -> AssetsResult<MediaInfo> {
    let obj = value.as_object().ok_or_else(|| AssetsError::InvalidMedia {
        path: path.to_string(),
        reason: "JSON media must be an object".to_string(),
    })?;
    if obj.get("asset").and_then(|a| a.get("version")).is_some() {
        return finish_gltf(value, byte_len, path);
    }
    if json_is_lottie_like(obj) {
        return inspect_lottie_value(value, byte_len, path, limits);
    }
    Err(AssetsError::InvalidMedia {
        path: path.to_string(),
        reason: "JSON document is neither Lottie animation nor glTF".to_string(),
    })
}

const fn make_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static CRC32_TABLE: [u32; 256] = make_crc32_table();

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        let idx = ((crc ^ u32::from(b)) & 0xFF) as usize;
        crc = CRC32_TABLE[idx] ^ (crc >> 8);
    }
    !crc
}

fn be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn le_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn le_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn png_has_animated_chunks(bytes: &[u8]) -> bool {
    let mut offset = 8usize;
    let mut saw_actl = false;
    while offset + 12 <= bytes.len() {
        let Some(len) = be_u32(bytes, offset) else {
            return false;
        };
        let Some(ctype) = bytes.get(offset + 4..offset + 8) else {
            return false;
        };
        let Some(end) = (offset + 8).checked_add(len as usize) else {
            return false;
        };
        if end + 4 > bytes.len() {
            return false;
        }
        match ctype {
            b"acTL" => saw_actl = true,
            b"IDAT" => return saw_actl,
            b"IEND" => return false,
            _ => {}
        }
        offset = end + 4;
    }
    false
}

fn media_error(path: &str, reason: impl Into<String>) -> AssetsError {
    AssetsError::InvalidMedia {
        path: path.to_string(),
        reason: reason.into(),
    }
}

fn inspect_png(bytes: &[u8], path: &str, limits: &MediaLimits) -> AssetsResult<MediaInfo> {
    if bytes.len() < 8 || bytes[..8] != PNG_SIGNATURE {
        return Err(media_error(path, "missing PNG signature"));
    }
    let mut offset = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut chunk_index = 0usize;
    let mut seen_ihdr = false;
    let mut seen_idat = false;
    let mut seen_iend = false;
    let mut saw_actl = false;
    let mut saw_fctl = false;
    while offset < bytes.len() {
        if offset + 12 > bytes.len() {
            return Err(media_error(path, "truncated PNG chunk header"));
        }
        let Some(len) = be_u32(bytes, offset) else {
            return Err(media_error(path, "truncated PNG chunk length"));
        };
        let len = len as usize;
        let ctype = &bytes[offset + 4..offset + 8];
        if !ctype.iter().all(u8::is_ascii_alphabetic) {
            return Err(media_error(path, "invalid PNG chunk type"));
        }
        let data_start = offset + 8;
        let Some(data_end) = data_start.checked_add(len) else {
            return Err(media_error(path, "PNG chunk length overflow"));
        };
        let Some(crc_end) = data_end.checked_add(4) else {
            return Err(media_error(path, "PNG chunk length overflow"));
        };
        if crc_end > bytes.len() {
            return Err(media_error(path, "truncated PNG chunk"));
        }
        let expected = be_u32(bytes, data_end).unwrap_or(0);
        let actual = crc32(&bytes[offset + 4..data_end]);
        if expected != actual {
            return Err(media_error(
                path,
                format!("PNG chunk '{}' failed its CRC32 check", String::from_utf8_lossy(ctype)),
            ));
        }
        match ctype {
            b"IHDR" => {
                if chunk_index != 0 || len != 13 || seen_ihdr {
                    return Err(media_error(path, "invalid PNG IHDR chunk"));
                }
                width = be_u32(bytes, data_start).unwrap_or(0);
                height = be_u32(bytes, data_start + 4).unwrap_or(0);
                let bit_depth = bytes[data_start + 8];
                let color_type = bytes[data_start + 9];
                let depth_ok = matches!(
                    (color_type, bit_depth),
                    (0, 1 | 2 | 4 | 8 | 16)
                        | (2, 8 | 16)
                        | (3, 1 | 2 | 4 | 8)
                        | (4, 8 | 16)
                        | (6, 8 | 16)
                );
                if !depth_ok {
                    return Err(media_error(path, "invalid PNG color type / bit depth pair"));
                }
                if bytes[data_start + 10] != 0
                    || bytes[data_start + 11] != 0
                    || bytes[data_start + 12] > 1
                {
                    return Err(media_error(path, "invalid PNG IHDR compression/filter/interlace flags"));
                }
                limits.check_dimensions(path, width, height)?;
                seen_ihdr = true;
            }
            b"acTL" => {
                if len != 8 {
                    return Err(media_error(path, "invalid APNG acTL chunk length"));
                }
                if seen_idat {
                    return Err(media_error(path, "APNG acTL chunk must precede IDAT"));
                }
                saw_actl = true;
            }
            b"fcTL" => {
                if len != 26 {
                    return Err(media_error(path, "invalid APNG fcTL chunk length"));
                }
                saw_fctl = true;
            }
            b"IDAT" => {
                if !seen_ihdr {
                    return Err(media_error(path, "PNG IDAT chunk precedes IHDR"));
                }
                seen_idat = true;
            }
            b"IEND" => {
                if len != 0 {
                    return Err(media_error(path, "invalid PNG IEND chunk length"));
                }
                seen_iend = true;
                offset = crc_end;
                break;
            }
            _ => {}
        }
        offset = crc_end;
        chunk_index += 1;
    }
    if !seen_ihdr || !seen_idat || !seen_iend {
        return Err(media_error(path, "incomplete PNG structure (need IHDR, IDAT, IEND)"));
    }
    if offset != bytes.len() {
        return Err(media_error(path, "unexpected trailing data after PNG IEND chunk"));
    }
    let animated = saw_actl && saw_fctl;
    let kind = if saw_actl {
        MediaKind::Apng
    } else {
        MediaKind::Png
    };
    Ok(MediaInfo {
        kind,
        width: Some(width),
        height: Some(height),
        byte_len: bytes.len() as u64,
        animated,
    })
}

fn inspect_webp(bytes: &[u8], path: &str, limits: &MediaLimits) -> AssetsResult<MediaInfo> {
    let invalid = |reason: &str| media_error(path, reason);
    if bytes.len() < 20 {
        return Err(invalid("truncated WebP header"));
    }
    let riff_size = le_u32(bytes, 4).unwrap_or(0) as usize;
    if riff_size.checked_add(8) != Some(bytes.len()) {
        return Err(invalid("WebP RIFF size field does not match file length"));
    }
    let mut offset = 12usize;
    let mut dims: Option<(u32, u32)> = None;
    let mut animated = false;
    while offset < bytes.len() {
        if offset + 8 > bytes.len() {
            return Err(invalid("truncated WebP chunk header"));
        }
        let fourcc = &bytes[offset..offset + 4];
        let size = le_u32(bytes, offset + 4).unwrap_or(0) as usize;
        let start = offset + 8;
        let Some(end) = start.checked_add(size) else {
            return Err(invalid("WebP chunk size overflow"));
        };
        if end > bytes.len() {
            return Err(invalid("WebP chunk exceeds file bounds"));
        }
        let data = &bytes[start..end];
        match fourcc {
            b"VP8X" => {
                if data.len() < 10 {
                    return Err(invalid("truncated WebP VP8X chunk"));
                }
                animated = data[0] & 0x02 != 0;
                let w = 1 + (u32::from(data[4]) | u32::from(data[5]) << 8 | u32::from(data[6]) << 16);
                let h = 1 + (u32::from(data[7]) | u32::from(data[8]) << 8 | u32::from(data[9]) << 16);
                dims.get_or_insert((w, h));
            }
            b"VP8 " if dims.is_none() => {
                if data.len() < 10 || data[3] != 0x9d || data[4] != 0x01 || data[5] != 0x2a {
                    return Err(invalid("invalid WebP VP8 frame header"));
                }
                let w = u32::from(u16::from_le_bytes([data[6], data[7]]) & 0x3fff);
                let h = u32::from(u16::from_le_bytes([data[8], data[9]]) & 0x3fff);
                dims = Some((w, h));
            }
            b"VP8L" if dims.is_none() => {
                if data.len() < 5 || data[0] != 0x2f {
                    return Err(invalid("invalid WebP VP8L signature"));
                }
                let b1 = u32::from(data[1]);
                let b2 = u32::from(data[2]);
                let b3 = u32::from(data[3]);
                let b4 = u32::from(data[4]);
                let w = 1 + (b1 | ((b2 & 0x3f) << 8));
                let h = 1 + (((b2 & 0xc0) >> 6) | (b3 << 2) | ((b4 & 0x0f) << 10));
                dims = Some((w, h));
            }
            _ => {}
        }
        let padded = size + (size & 1);
        offset = start.checked_add(padded).ok_or_else(|| invalid("WebP chunk size overflow"))?;
        if offset > bytes.len() {
            if end == bytes.len() {
                break;
            }
            return Err(invalid("WebP chunk padding exceeds file bounds"));
        }
    }
    let (width, height) = dims.ok_or_else(|| invalid("WebP file has no VP8, VP8L, or VP8X image chunk"))?;
    limits.check_dimensions(path, width, height)?;
    Ok(MediaInfo {
        kind: MediaKind::Webp,
        width: Some(width),
        height: Some(height),
        byte_len: bytes.len() as u64,
        animated,
    })
}

fn inspect_gif(bytes: &[u8], path: &str, limits: &MediaLimits) -> AssetsResult<MediaInfo> {
    if bytes.len() < 13 {
        return Err(media_error(path, "truncated GIF header"));
    }
    let width = u32::from(le_u16(bytes, 6).unwrap_or(0));
    let height = u32::from(le_u16(bytes, 8).unwrap_or(0));
    limits.check_dimensions(path, width, height)?;
    let animated = bytes
        .windows(11)
        .any(|w| w == b"NETSCAPE2.0");
    Ok(MediaInfo {
        kind: MediaKind::Gif,
        width: Some(width),
        height: Some(height),
        byte_len: bytes.len() as u64,
        animated,
    })
}

fn inspect_jpeg(bytes: &[u8], path: &str, limits: &MediaLimits) -> AssetsResult<MediaInfo> {
    let invalid = |reason: &str| media_error(path, reason);
    let mut i = 2usize;
    let mut dims: Option<(u32, u32)> = None;
    while i + 1 < bytes.len() {
        if bytes[i] != 0xFF {
            return Err(invalid("invalid JPEG marker prefix"));
        }
        let mut marker_i = i + 1;
        while marker_i < bytes.len() && bytes[marker_i] == 0xFF {
            marker_i += 1;
        }
        if marker_i >= bytes.len() {
            break;
        }
        let marker = bytes[marker_i];
        i = marker_i + 1;
        match marker {
            0xD8 | 0x01 | 0xD0..=0xD7 => continue,
            0xD9 => break,
            _ => {}
        }
        if i + 2 > bytes.len() {
            return Err(invalid("truncated JPEG segment"));
        }
        let seg_len = usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
        if seg_len < 2 || i + seg_len > bytes.len() {
            return Err(invalid("invalid JPEG segment length"));
        }
        let is_sof = matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        );
        if is_sof {
            if seg_len < 7 {
                return Err(invalid("truncated JPEG SOF segment"));
            }
            let h = u32::from(u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]));
            let w = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
            dims = Some((w, h));
            break;
        }
        if marker == 0xDA {
            return Err(invalid("JPEG scan data appears before a frame header"));
        }
        i += seg_len;
    }
    let (width, height) = dims.ok_or_else(|| invalid("JPEG has no SOF frame header"))?;
    limits.check_dimensions(path, width, height)?;
    Ok(MediaInfo {
        kind: MediaKind::Jpeg,
        width: Some(width),
        height: Some(height),
        byte_len: bytes.len() as u64,
        animated: false,
    })
}

fn inspect_svg(text: &str, path: &str, byte_len: usize) -> AssetsResult<MediaInfo> {
    let lower = text.to_ascii_lowercase();
    let invalid = |reason: &str| media_error(path, reason);
    if !lower.contains("<svg") {
        return Err(invalid("SVG document has no <svg> root element"));
    }
    if !lower.contains("</svg>") {
        return Err(invalid("SVG document is missing a closing </svg> tag"));
    }
    if lower.contains("<!entity") {
        return Err(invalid("SVG entity declarations are not allowed"));
    }
    for token in [
        "<script",
        "javascript:",
        "<foreignobject",
        "<iframe",
        "<embed",
        "<object",
        "<style",
        "@import",
        "expression(",
    ] {
        if lower.contains(token) {
            return Err(invalid(&format!("SVG contains forbidden construct '{token}'")));
        }
    }
    let bytes = lower.as_bytes();
    // Reject namespace-prefixed elements such as `<svg:script>`; plain `<svg>` and
    // closing tags have no colon in their names.
    for (idx, _) in lower.match_indices('<') {
        let mut j = idx + 1;
        if j < bytes.len() && bytes[j] == b'/' {
            j += 1;
        }
        let start = j;
        while j < bytes.len()
            && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b':' | b'-' | b'_' | b'.'))
        {
            j += 1;
        }
        if lower[start..j].contains(':') {
            return Err(invalid("namespaced SVG elements are not allowed"));
        }
    }
    // Inline event handler attributes, tolerating XML whitespace before `=`.
    let mut search_from = 0usize;
    while let Some(found) = lower[search_from..].find("on") {
        let idx = search_from + found;
        let prev_ok = idx == 0
            || !(bytes[idx - 1].is_ascii_alphanumeric()
                || matches!(bytes[idx - 1], b'-' | b'_' | b'.'));
        let mut j = idx + 2;
        while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
            j += 1;
        }
        let mut k = j;
        while k < bytes.len() && bytes[k].is_ascii_whitespace() {
            k += 1;
        }
        if prev_ok && j > idx + 2 && bytes.get(k) == Some(&b'=') {
            return Err(invalid("SVG contains inline event handler attributes"));
        }
        search_from = idx + 2;
    }
    for prefix in ["href", "src"] {
        let mut from = 0usize;
        while let Some(found) = lower[from..].find(prefix) {
            let idx = from + found;
            let after = lower[idx + prefix.len()..].trim_start();
            let Some(rest) = after.strip_prefix('=') else {
                from = idx + prefix.len();
                continue;
            };
            let rest = rest.trim_start();
            let value = rest
                .strip_prefix('"')
                .or_else(|| rest.strip_prefix('\''))
                .unwrap_or(rest);
            if value.starts_with("http://")
                || value.starts_with("https://")
                || value.starts_with("//")
                || value.starts_with("data:")
                || value.starts_with("javascript:")
            {
                return Err(invalid("SVG external or embedded resource references are not allowed"));
            }
            from = idx + prefix.len();
        }
    }
    // CSS `url(...)` values: local fragment/paint references are fine, anything that
    // points at a network or embedded resource is rejected (whitespace and quotes included).
    let mut url_from = 0usize;
    while let Some(found) = lower[url_from..].find("url(") {
        let idx = url_from + found;
        let rest = lower[idx + 4..]
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '"' || c == '\'');
        if rest.starts_with("http:")
            || rest.starts_with("https:")
            || rest.starts_with("//")
            || rest.starts_with("data:")
            || rest.starts_with("javascript:")
            || rest.starts_with('\\')
            || rest.starts_with("&#")
        {
            return Err(invalid("SVG network url() references are not allowed"));
        }
        url_from = idx + 4;
    }
    Ok(MediaInfo {
        kind: MediaKind::Svg,
        width: None,
        height: None,
        byte_len: byte_len as u64,
        animated: false,
    })
}

fn inspect_lottie_value(
    value: &Value,
    byte_len: usize,
    path: &str,
    limits: &MediaLimits,
) -> AssetsResult<MediaInfo> {
    let invalid = |reason: String| AssetsError::InvalidMedia {
        path: path.to_string(),
        reason,
    };
    let obj = value
        .as_object()
        .ok_or_else(|| invalid("Lottie document must be a JSON object".to_string()))?;
    match obj.get("v").and_then(Value::as_str) {
        Some(v) if !v.trim().is_empty() => {}
        _ => return Err(invalid("Lottie document is missing string field 'v'".to_string())),
    }
    match obj.get("fr").and_then(Value::as_f64) {
        Some(fr) if fr.is_finite() && fr > 0.0 => {}
        _ => return Err(invalid("Lottie document is missing positive field 'fr'".to_string())),
    }
    let ip = obj.get("ip").and_then(Value::as_f64).ok_or_else(|| {
        invalid("Lottie document is missing numeric field 'ip'".to_string())
    })?;
    let op = obj.get("op").and_then(Value::as_f64).ok_or_else(|| {
        invalid("Lottie document is missing numeric field 'op'".to_string())
    })?;
    if !ip.is_finite() || !op.is_finite() || op < ip {
        return Err(invalid("Lottie frame range is invalid (need finite op >= ip)".to_string()));
    }
    if !obj.get("layers").is_some_and(Value::is_array) {
        return Err(invalid("Lottie document is missing array field 'layers'".to_string()));
    }
    let width = lottie_dimension(obj.get("w"), "w", &invalid)?;
    let height = lottie_dimension(obj.get("h"), "h", &invalid)?;
    if let (Some(w), Some(h)) = (width, height) {
        limits.check_dimensions(path, w, h)?;
    }
    Ok(MediaInfo {
        kind: MediaKind::LottieJson,
        width,
        height,
        byte_len: byte_len as u64,
        animated: op > ip,
    })
}

fn lottie_dimension<E>(
    value: Option<&Value>,
    field: &str,
    invalid: &impl Fn(String) -> E,
) -> Result<Option<u32>, E> {
    let Some(value) = value else {
        return Ok(None);
    };
    let number = value
        .as_f64()
        .filter(|n| n.is_finite() && *n > 0.0 && *n <= f64::from(u32::MAX))
        .ok_or_else(|| invalid(format!("Lottie field '{field}' must be a positive number")))?;
    Ok(Some(number.round() as u32))
}

fn glb_json_value(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() < 20 || !bytes.starts_with(b"glTF") {
        return Err("not a GLB container".to_string());
    }
    let version = le_u32(bytes, 4).unwrap_or(0);
    if version != 2 {
        return Err(format!(
            "unsupported GLB container version {version}; expected 2"
        ));
    }
    let declared = le_u32(bytes, 8).unwrap_or(0) as usize;
    if declared != bytes.len() {
        return Err("GLB length field does not match buffer length".to_string());
    }
    let mut offset = 12usize;
    let mut first_json: Option<&[u8]> = None;
    let mut chunk_index = 0usize;
    while offset < bytes.len() {
        if offset + 8 > bytes.len() {
            return Err("truncated GLB chunk header".to_string());
        }
        let len = le_u32(bytes, offset).unwrap_or(0) as usize;
        let ctype = le_u32(bytes, offset + 4).unwrap_or(0);
        let start = offset + 8;
        let end = start
            .checked_add(len)
            .ok_or_else(|| "GLB chunk length overflow".to_string())?;
        if end > bytes.len() {
            return Err("GLB chunk exceeds file bounds".to_string());
        }
        if chunk_index == 0 {
            if ctype != 0x4E4F_534A {
                return Err("first GLB chunk must be JSON".to_string());
            }
            first_json = Some(&bytes[start..end]);
        }
        offset = end;
        chunk_index += 1;
    }
    let json = first_json.ok_or_else(|| "GLB container has no JSON chunk".to_string())?;
    serde_json::from_slice(json).map_err(|e| format!("invalid GLB JSON chunk: {e}"))
}

fn inspect_glb(bytes: &[u8], path: &str) -> AssetsResult<MediaInfo> {
    let value = glb_json_value(bytes).map_err(|e| media_error(path, e))?;
    finish_gltf(&value, bytes.len(), path)
}

fn finish_gltf(value: &Value, byte_len: usize, path: &str) -> AssetsResult<MediaInfo> {
    let invalid = |reason: &str| media_error(path, reason);
    let obj = value
        .as_object()
        .ok_or_else(|| invalid("glTF document must be a JSON object"))?;
    let version = obj
        .get("asset")
        .and_then(Value::as_object)
        .and_then(|asset| asset.get("version"))
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("glTF document is missing asset.version"))?;
    if !version.starts_with("2.") {
        return Err(invalid("only glTF 2.0 assets are supported"));
    }
    Ok(MediaInfo {
        kind: if json_is_vrm(value) {
            MediaKind::Vrm3d
        } else {
            MediaKind::Gltf
        },
        width: None,
        height: None,
        byte_len: byte_len as u64,
        animated: false,
    })
}

fn inspect_wav(bytes: &[u8], path: &str) -> AssetsResult<MediaInfo> {
    let invalid = |reason: &str| media_error(path, reason);
    if bytes.len() < 12 || !bytes.starts_with(b"RIFF") || &bytes[8..12] != b"WAVE" {
        return Err(invalid("missing RIFF/WAVE header"));
    }
    let riff_size = le_u32(bytes, 4).unwrap_or(0) as usize;
    if riff_size.checked_add(8) != Some(bytes.len()) {
        return Err(invalid("WAV RIFF size field does not match file length"));
    }
    let mut offset = 12usize;
    let mut seen_fmt = false;
    let mut seen_data = false;
    while offset < bytes.len() {
        if offset + 8 > bytes.len() {
            return Err(invalid("truncated WAV chunk header"));
        }
        let id = &bytes[offset..offset + 4];
        let size = le_u32(bytes, offset + 4).unwrap_or(0) as usize;
        let start = offset + 8;
        let Some(end) = start.checked_add(size) else {
            return Err(invalid("WAV chunk size overflow"));
        };
        if end > bytes.len() {
            return Err(invalid("WAV chunk exceeds file bounds"));
        }
        match id {
            b"fmt " => {
                if size < 16 {
                    return Err(invalid("WAV fmt chunk is too short"));
                }
                let format = le_u16(bytes, start).unwrap_or(0);
                let channels = le_u16(bytes, start + 2).unwrap_or(0);
                let sample_rate = le_u32(bytes, start + 4).unwrap_or(0);
                let block_align = le_u16(bytes, start + 12).unwrap_or(0);
                let bits = le_u16(bytes, start + 14).unwrap_or(0);
                if !matches!(format, 1 | 3 | 6 | 7 | 0xFFFE) {
                    return Err(invalid("unsupported WAV audio format tag"));
                }
                if channels == 0 || channels > 8 {
                    return Err(invalid("WAV channel count must be in 1..=8"));
                }
                if sample_rate == 0 || sample_rate > 384_000 {
                    return Err(invalid("WAV sample rate is out of range"));
                }
                if block_align == 0 {
                    return Err(invalid("WAV block alignment must be non-zero"));
                }
                if !matches!(bits, 8 | 16 | 24 | 32 | 64) {
                    return Err(invalid("unsupported WAV bit depth"));
                }
                seen_fmt = true;
            }
            b"data" => {
                if size == 0 {
                    return Err(invalid("WAV data chunk is empty"));
                }
                seen_data = true;
            }
            _ => {}
        }
        if end == bytes.len() {
            break;
        }
        offset = end + (size & 1);
        if offset > bytes.len() {
            return Err(invalid("WAV chunk padding exceeds file bounds"));
        }
    }
    if !seen_fmt || !seen_data {
        return Err(invalid("WAV file must contain both fmt and data chunks"));
    }
    Ok(MediaInfo {
        kind: MediaKind::Wav,
        width: None,
        height: None,
        byte_len: bytes.len() as u64,
        animated: false,
    })
}

fn inspect_ogg(bytes: &[u8], path: &str) -> AssetsResult<MediaInfo> {
    let invalid = |reason: &str| media_error(path, reason);
    if bytes.len() < 28 || !bytes.starts_with(b"OggS") {
        return Err(invalid("missing OggS capture pattern"));
    }
    if bytes[4] != 0 {
        return Err(invalid("unsupported Ogg stream structure version"));
    }
    let segments = usize::from(bytes[26]);
    let header_len = 27 + segments;
    if header_len > bytes.len() {
        return Err(invalid("truncated Ogg page segment table"));
    }
    let payload = &bytes[header_len..];
    if !(payload.starts_with(b"\x01vorbis") || payload.starts_with(b"OpusHead")) {
        return Err(invalid("Ogg stream is neither Vorbis nor Opus"));
    }
    Ok(MediaInfo {
        kind: MediaKind::Ogg,
        width: None,
        height: None,
        byte_len: bytes.len() as u64,
        animated: false,
    })
}
