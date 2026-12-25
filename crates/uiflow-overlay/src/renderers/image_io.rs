//! Dependency-free image plumbing for the overlay renderers.
//!
//! Includes a small RGBA canvas type, a PNG/APNG decoder (zlib + DEFLATE),
//! and a RIFF/WebP animation container parser. WebP pixel codecs are exposed
//! through [`crate::renderers::animated_frames::WebpFrameDecoder`] so the
//! overlay never silently shells out to external tools.

use uiflow_core::{CoreError, CoreResult};

/// Tightly packed RGBA8 image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        Self {
            width,
            height,
            pixels: vec![0u8; len],
        }
    }

    pub fn from_pixels(width: u32, height: u32, pixels: Vec<u8>) -> CoreResult<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|v| v.checked_mul(4))
            .ok_or_else(|| CoreError::Validation("image dimensions overflow".into()))?;
        if pixels.len() != expected {
            return Err(CoreError::Validation(format!(
                "rgba buffer length mismatch: expected {expected}, got {}",
                pixels.len()
            )));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn fill(&mut self, color: [u8; 4]) {
        for chunk in self.pixels.as_chunks_mut::<4>().0 {
            chunk.copy_from_slice(&color);
        }
    }

    pub fn get_pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0, 0, 0, 0];
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        match self.pixels.get(idx..idx + 4) {
            Some(slice) => [slice[0], slice[1], slice[2], slice[3]],
            None => [0, 0, 0, 0],
        }
    }

    pub fn set_pixel(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        if let Some(slice) = self.pixels.get_mut(idx..idx + 4) {
            slice.copy_from_slice(&color);
        }
    }

    /// Source-over alpha composite a single pixel.
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let sa = color[3] as u32;
        if sa == 0 {
            return;
        }
        if sa == 255 {
            self.set_pixel(x, y, color);
            return;
        }
        let dst = self.get_pixel(x as u32, y as u32);
        let da = dst[3] as u32;
        let out_a = sa + da * (255 - sa) / 255;
        if out_a == 0 {
            self.set_pixel(x, y, [0, 0, 0, 0]);
            return;
        }
        let mut out = [0u8; 4];
        for channel in 0..3 {
            let src_c = color[channel] as u32;
            let dst_c = dst[channel] as u32;
            let blended = (src_c * sa + dst_c * da * (255 - sa) / 255) / out_a;
            out[channel] = blended.min(255) as u8;
        }
        out[3] = out_a.min(255) as u8;
        self.set_pixel(x, y, out);
    }

    /// Alpha-blit `src` at `(dx, dy)` clipped to this image's bounds.
    pub fn blit(&mut self, src: &RgbaImage, dx: i32, dy: i32) {
        for sy in 0..src.height as i32 {
            for sx in 0..src.width as i32 {
                let px = src.get_pixel(sx as u32, sy as u32);
                self.blend_pixel(dx + sx, dy + sy, px);
            }
        }
    }

    /// Extract a sub-rectangle; out-of-bounds pixels are transparent.
    pub fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> RgbaImage {
        let mut out = RgbaImage::new(width, height);
        for row in 0..height {
            for col in 0..width {
                let src_x = x.saturating_add(col);
                let src_y = y.saturating_add(row);
                if src_x < self.width && src_y < self.height {
                    out.set_pixel(col as i32, row as i32, self.get_pixel(src_x, src_y));
                }
            }
        }
        out
    }

    /// Nearest-neighbour scale to `(width, height)`.
    pub fn scaled(&self, width: u32, height: u32) -> RgbaImage {
        if width == self.width && height == self.height {
            return self.clone();
        }
        if width == 0 || height == 0 || self.width == 0 || self.height == 0 {
            return RgbaImage::new(width, height);
        }
        let mut out = RgbaImage::new(width, height);
        for y in 0..height {
            let src_y = ((y as u64 * self.height as u64) / height as u64) as u32;
            for x in 0..width {
                let src_x = ((x as u64 * self.width as u64) / width as u64) as u32;
                out.set_pixel(x as i32, y as i32, self.get_pixel(src_x, src_y));
            }
        }
        out
    }

    pub fn clear_rect(&mut self, x: i32, y: i32, width: u32, height: u32) {
        for py in y..y.saturating_add(height as i32) {
            for px in x..x.saturating_add(width as i32) {
                self.set_pixel(px, py, [0, 0, 0, 0]);
            }
        }
    }
}

/// Decoded still PNG.
pub fn decode_png(bytes: &[u8]) -> CoreResult<RgbaImage> {
    let mut animation = decode_apng(bytes)?;
    if animation.frames.is_empty() {
        return Err(CoreError::Validation("png contains no frames".into()));
    }
    Ok(animation.frames.remove(0).image)
}

#[derive(Debug, Clone)]
pub struct ApngFrame {
    pub image: RgbaImage,
    /// `0` means "use the manifest fps".
    pub delay_ms: u32,
}

#[derive(Debug, Clone)]
pub struct ApngAnimation {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<ApngFrame>,
    pub num_plays: u32,
}

#[derive(Debug, Clone, Copy)]
struct PngHeader {
    width: u32,
    height: u32,
    color_type: u8,
}

#[derive(Debug, Clone, Copy)]
struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
}

fn read_u32_be(data: &[u8], offset: usize) -> CoreResult<u32> {
    let slice = data
        .get(offset..offset + 4)
        .ok_or_else(|| CoreError::Validation("unexpected end of png".into()))?;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn parse_chunks(bytes: &[u8]) -> CoreResult<Vec<Chunk<'_>>> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.get(..8) != Some(&SIGNATURE) {
        return Err(CoreError::Validation("invalid png signature".into()));
    }
    let mut chunks = Vec::new();
    let mut offset = 8usize;
    while offset + 12 <= bytes.len() {
        let length = read_u32_be(bytes, offset)? as usize;
        let data_start = offset + 8;
        let data_end = data_start
            .checked_add(length)
            .ok_or_else(|| CoreError::Validation("png chunk length overflow".into()))?;
        if data_end + 4 > bytes.len() {
            return Err(CoreError::Validation("truncated png chunk".into()));
        }
        let kind_slice = &bytes[offset + 4..offset + 8];
        let kind = [kind_slice[0], kind_slice[1], kind_slice[2], kind_slice[3]];
        let stored_crc = read_u32_be(bytes, data_end)?;
        let mut crc_input = Vec::with_capacity(4 + length);
        crc_input.extend_from_slice(kind_slice);
        crc_input.extend_from_slice(&bytes[data_start..data_end]);
        let actual_crc = crc32(&crc_input);
        if actual_crc != stored_crc {
            return Err(CoreError::Validation(format!(
                "png chunk {:?} crc mismatch",
                std::str::from_utf8(kind_slice).unwrap_or("????")
            )));
        }
        chunks.push(Chunk {
            kind,
            data: &bytes[data_start..data_end],
        });
        offset = data_end + 4;
        if &kind == b"IEND" {
            break;
        }
    }
    Ok(chunks)
}

fn parse_header(chunks: &[Chunk<'_>]) -> CoreResult<PngHeader> {
    let ihdr = chunks
        .iter()
        .find(|c| &c.kind == b"IHDR")
        .ok_or_else(|| CoreError::Validation("png missing IHDR".into()))?;
    if ihdr.data.len() < 13 {
        return Err(CoreError::Validation("png IHDR truncated".into()));
    }
    let width = u32::from_be_bytes([ihdr.data[0], ihdr.data[1], ihdr.data[2], ihdr.data[3]]);
    let height = u32::from_be_bytes([ihdr.data[4], ihdr.data[5], ihdr.data[6], ihdr.data[7]]);
    let bit_depth = ihdr.data[8];
    let color_type = ihdr.data[9];
    let compression = ihdr.data[10];
    let filter = ihdr.data[11];
    let interlace = ihdr.data[12];
    if width == 0 || height == 0 {
        return Err(CoreError::Validation("png dimensions must be > 0".into()));
    }
    if width > 8192 || height > 8192 {
        return Err(CoreError::Validation("png dimensions exceed 8192".into()));
    }
    if bit_depth != 8 {
        return Err(CoreError::Unsupported(format!(
            "png bit depth {bit_depth} is unsupported; only 8-bit is supported"
        )));
    }
    if !matches!(color_type, 0 | 2 | 3 | 4 | 6) {
        return Err(CoreError::Validation(format!(
            "invalid png color type {color_type}"
        )));
    }
    if compression != 0 || filter != 0 {
        return Err(CoreError::Unsupported(
            "non-standard png compression/filter method".into(),
        ));
    }
    if interlace != 0 {
        return Err(CoreError::Unsupported(
            "interlaced png is not supported".into(),
        ));
    }
    Ok(PngHeader {
        width,
        height,
        color_type,
    })
}

struct RawApngFrame {
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    delay_num: u16,
    delay_den: u16,
    dispose_op: u8,
    blend_op: u8,
    data: Vec<u8>,
}

/// Decode an APNG (or plain PNG) into an animation.
pub fn decode_apng(bytes: &[u8]) -> CoreResult<ApngAnimation> {
    let chunks = parse_chunks(bytes)?;
    let header = parse_header(&chunks)?;
    let mut palette: Option<Vec<[u8; 3]>> = None;
    let mut trns: Option<Vec<u8>> = None;
    let mut num_plays: u32 = 0;
    let mut declared_frames: u32 = 0;
    let mut frames: Vec<RawApngFrame> = Vec::new();
    let mut current: Option<RawApngFrame> = None;

    for chunk in &chunks {
        match &chunk.kind {
            b"PLTE" => {
                let mut colors = Vec::new();
                for entry in chunk.data.as_chunks::<3>().0 {
                    colors.push([entry[0], entry[1], entry[2]]);
                }
                palette = Some(colors);
            }
            b"tRNS" => {
                trns = Some(chunk.data.to_vec());
            }
            b"acTL" => {
                if chunk.data.len() < 8 {
                    return Err(CoreError::Validation("apng acTL truncated".into()));
                }
                declared_frames = u32::from_be_bytes([
                    chunk.data[0],
                    chunk.data[1],
                    chunk.data[2],
                    chunk.data[3],
                ]);
                num_plays = u32::from_be_bytes([
                    chunk.data[4],
                    chunk.data[5],
                    chunk.data[6],
                    chunk.data[7],
                ]);
            }
            b"fcTL" => {
                if chunk.data.len() < 26 {
                    return Err(CoreError::Validation("apng fcTL truncated".into()));
                }
                if let Some(prev) = current.take() {
                    frames.push(prev);
                }
                let read_u32 = |off: usize| -> u32 {
                    u32::from_be_bytes([
                        chunk.data[off],
                        chunk.data[off + 1],
                        chunk.data[off + 2],
                        chunk.data[off + 3],
                    ])
                };
                let width = read_u32(4);
                let height = read_u32(8);
                let x = read_u32(12);
                let y = read_u32(16);
                let delay_num = u16::from_be_bytes([chunk.data[20], chunk.data[21]]);
                let delay_den = u16::from_be_bytes([chunk.data[22], chunk.data[23]]);
                let dispose_op = chunk.data[24];
                let blend_op = chunk.data[25];
                if width == 0 || height == 0 {
                    return Err(CoreError::Validation("apng frame has zero size".into()));
                }
                current = Some(RawApngFrame {
                    width,
                    height,
                    x,
                    y,
                    delay_num,
                    delay_den,
                    dispose_op,
                    blend_op,
                    data: Vec::new(),
                });
            }
            b"IDAT" => {
                let frame = current.get_or_insert_with(|| RawApngFrame {
                    width: header.width,
                    height: header.height,
                    x: 0,
                    y: 0,
                    delay_num: 0,
                    delay_den: 0,
                    dispose_op: 0,
                    blend_op: 0,
                    data: Vec::new(),
                });
                frame.data.extend_from_slice(chunk.data);
            }
            b"fdAT" => {
                if chunk.data.len() < 4 {
                    return Err(CoreError::Validation("apng fdAT truncated".into()));
                }
                let frame = current
                    .as_mut()
                    .ok_or_else(|| CoreError::Validation("apng fdAT before fcTL".into()))?;
                frame.data.extend_from_slice(&chunk.data[4..]);
            }
            _ => {}
        }
    }
    if let Some(last) = current.take() {
        frames.push(last);
    }
    if frames.is_empty() {
        return Err(CoreError::Validation("png has no image data".into()));
    }
    if declared_frames > 0 && declared_frames as usize != frames.len() {
        return Err(CoreError::Validation(format!(
            "apng frame count mismatch: acTL declares {declared_frames}, parsed {}",
            frames.len()
        )));
    }

    let palette_ref = palette.as_deref();
    let trns_ref = trns.as_deref();
    let mut canvas = RgbaImage::new(header.width, header.height);
    let mut decoded_frames = Vec::with_capacity(frames.len());
    for raw in &frames {
        let sub = decode_scanlines(
            raw.width,
            raw.height,
            header.color_type,
            palette_ref,
            trns_ref,
            &raw.data,
        )?;
        if raw.x.saturating_add(raw.width) > header.width
            || raw.y.saturating_add(raw.height) > header.height
        {
            return Err(CoreError::Validation(
                "apng frame rectangle exceeds canvas".into(),
            ));
        }
        let previous = if raw.dispose_op == 2 {
            Some(canvas.clone())
        } else {
            None
        };
        if raw.blend_op == 0 {
            // Source blend: overwrite including alpha.
            for sy in 0..raw.height {
                for sx in 0..raw.width {
                    let px = sub.get_pixel(sx, sy);
                    canvas.set_pixel((raw.x + sx) as i32, (raw.y + sy) as i32, px);
                }
            }
        } else {
            canvas.blit(&sub, raw.x as i32, raw.y as i32);
        }
        let delay_ms = if raw.delay_num == 0 {
            0
        } else {
            let den = if raw.delay_den == 0 {
                100u32
            } else {
                raw.delay_den as u32
            };
            ((raw.delay_num as u32) * 1000 / den).max(1)
        };
        decoded_frames.push(ApngFrame {
            image: canvas.clone(),
            delay_ms,
        });
        match raw.dispose_op {
            1 => canvas.clear_rect(raw.x as i32, raw.y as i32, raw.width, raw.height),
            2 => {
                if let Some(prev) = previous {
                    canvas = prev;
                }
            }
            _ => {}
        }
    }

    Ok(ApngAnimation {
        width: header.width,
        height: header.height,
        frames: decoded_frames,
        num_plays,
    })
}

fn decode_scanlines(
    width: u32,
    height: u32,
    color_type: u8,
    palette: Option<&[[u8; 3]]>,
    trns: Option<&[u8]>,
    zlib_data: &[u8],
) -> CoreResult<RgbaImage> {
    let channels = match color_type {
        0 => 1usize,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return Err(CoreError::Validation("invalid png color type".into())),
    };
    let w = width as usize;
    let h = height as usize;
    let stride = w
        .checked_mul(channels)
        .ok_or_else(|| CoreError::Validation("png row stride overflow".into()))?;
    let expected = h
        .checked_mul(stride + 1)
        .ok_or_else(|| CoreError::Validation("png raw size overflow".into()))?;
    let raw = inflate_zlib(zlib_data, expected + 16)?;
    if raw.len() < expected {
        return Err(CoreError::Validation(format!(
            "png decompressed data too short: expected {expected}, got {}",
            raw.len()
        )));
    }
    let bpp = channels;
    let mut recon = vec![0u8; h * stride];
    for row in 0..h {
        let filter = raw[row * (stride + 1)];
        let src = &raw[row * (stride + 1) + 1..row * (stride + 1) + 1 + stride];
        let dst_start = row * stride;
        let prev_start = row.checked_sub(1).map(|p| p * stride);
        for i in 0..stride {
            let left = if i >= bpp {
                recon[dst_start + i - bpp] as i32
            } else {
                0
            };
            let up = match prev_start {
                Some(p) => recon[p + i] as i32,
                None => 0,
            };
            let up_left = match prev_start {
                Some(p) if i >= bpp => recon[p + i - bpp] as i32,
                _ => 0,
            };
            let predictor = match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => (left + up) / 2,
                4 => paeth(left, up, up_left),
                other => {
                    return Err(CoreError::Validation(format!(
                        "unsupported png filter type {other}"
                    )))
                }
            };
            recon[dst_start + i] = (src[i] as i32 + predictor).rem_euclid(256) as u8;
        }
    }

    let mut out = RgbaImage::new(width, height);
    for y in 0..h {
        for x in 0..w {
            let base = y * stride + x * channels;
            let pixel = match color_type {
                0 => [recon[base], recon[base], recon[base], 255],
                2 => [recon[base], recon[base + 1], recon[base + 2], 255],
                3 => {
                    let idx = recon[base] as usize;
                    let colors = palette.ok_or_else(|| {
                        CoreError::Validation("indexed png missing PLTE chunk".into())
                    })?;
                    let rgb = *colors.get(idx).ok_or_else(|| {
                        CoreError::Validation(format!("png palette index {idx} out of range"))
                    })?;
                    let alpha = trns.and_then(|t| t.get(idx).copied()).unwrap_or(255);
                    [rgb[0], rgb[1], rgb[2], alpha]
                }
                4 => [recon[base], recon[base], recon[base], recon[base + 1]],
                6 => [
                    recon[base],
                    recon[base + 1],
                    recon[base + 2],
                    recon[base + 3],
                ],
                _ => [0, 0, 0, 0],
            };
            out.set_pixel(x as i32, y as i32, pixel);
        }
    }
    Ok(out)
}

fn paeth(a: i32, b: i32, c: i32) -> i32 {
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u32,
    bit_count: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    fn read_bit(&mut self) -> CoreResult<u32> {
        if self.bit_count == 0 {
            let byte = *self
                .data
                .get(self.byte_pos)
                .ok_or_else(|| CoreError::Validation("unexpected end of deflate stream".into()))?;
            self.byte_pos += 1;
            self.bit_buf = byte as u32;
            self.bit_count = 8;
        }
        let bit = self.bit_buf & 1;
        self.bit_buf >>= 1;
        self.bit_count -= 1;
        Ok(bit)
    }

    fn read_bits(&mut self, count: u32) -> CoreResult<u32> {
        let mut out = 0u32;
        for shift in 0..count {
            out |= self.read_bit()? << shift;
        }
        Ok(out)
    }

    fn align_to_byte(&mut self) {
        self.bit_buf = 0;
        self.bit_count = 0;
    }
}

struct Huffman {
    counts: [u16; 16],
    first_code: [u32; 16],
    first_index: [u32; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn build(lengths: &[u8]) -> CoreResult<Self> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                return Err(CoreError::Validation(
                    "deflate huffman code length exceeds 15".into(),
                ));
            }
            if len > 0 {
                counts[len as usize] += 1;
            }
        }
        let mut first_code = [0u32; 16];
        let mut code = 0u32;
        for bits in 1..=15 {
            code = (code + counts[bits - 1] as u32) << 1;
            first_code[bits] = code;
        }
        let mut first_index = [0u32; 16];
        let mut idx = 0u32;
        for bits in 1..=15 {
            first_index[bits] = idx;
            idx += counts[bits] as u32;
        }
        let total = idx as usize;
        let mut symbols = vec![0u16; total];
        let mut offsets = first_index;
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let slot = offsets[len as usize] as usize;
                if slot < symbols.len() {
                    symbols[slot] = sym as u16;
                }
                offsets[len as usize] += 1;
            }
        }
        Ok(Self {
            counts,
            first_code,
            first_index,
            symbols,
        })
    }

    fn decode(&self, reader: &mut BitReader) -> CoreResult<u16> {
        let mut code = 0u32;
        for len in 1..=15usize {
            code = (code << 1) | reader.read_bit()?;
            let count = self.counts[len] as u32;
            if count > 0 {
                let first = self.first_code[len];
                if code >= first && code - first < count {
                    let index = self.first_index[len] + (code - first);
                    return self
                        .symbols
                        .get(index as usize)
                        .copied()
                        .ok_or_else(|| CoreError::Validation("deflate huffman index".into()));
                }
            }
        }
        Err(CoreError::Validation("invalid deflate huffman code".into()))
    }
}

fn fixed_literal_lengths() -> Vec<u8> {
    let mut lengths = vec![0u8; 288];
    for (sym, slot) in lengths.iter_mut().enumerate() {
        *slot = match sym {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    lengths
}

fn inflate_zlib(data: &[u8], max_output: usize) -> CoreResult<Vec<u8>> {
    if data.len() < 2 {
        return Err(CoreError::Validation("zlib stream too short".into()));
    }
    let cmf = data[0];
    let flg = data[1];
    if cmf & 0x0F != 8 {
        return Err(CoreError::Validation(
            "zlib compression method not deflate".into(),
        ));
    }
    if cmf >> 4 > 7 {
        return Err(CoreError::Validation("zlib window size invalid".into()));
    }
    if ((cmf as u16) * 256 + flg as u16) % 31 != 0 {
        return Err(CoreError::Validation("zlib header checksum invalid".into()));
    }
    if flg & 0x20 != 0 {
        return Err(CoreError::Unsupported(
            "zlib preset dictionaries are not supported".into(),
        ));
    }
    let mut reader = BitReader::new(&data[2..]);
    let mut out = Vec::new();
    loop {
        let bfinal = reader.read_bit()?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                reader.align_to_byte();
                let len = reader.read_bits(16)? as usize;
                let nlen = reader.read_bits(16)? as usize;
                if len != (!nlen & 0xFFFF) {
                    return Err(CoreError::Validation(
                        "deflate stored block length mismatch".into(),
                    ));
                }
                if out.len() + len > max_output {
                    return Err(CoreError::Validation("deflate output exceeds limit".into()));
                }
                for _ in 0..len {
                    out.push(reader.read_bits(8)? as u8);
                }
            }
            1 | 2 => {
                let (lit_table, dist_table) = if btype == 1 {
                    let lit = Huffman::build(&fixed_literal_lengths())?;
                    let dist = Huffman::build(&[5u8; 32])?;
                    (lit, dist)
                } else {
                    let hlit = reader.read_bits(5)? as usize + 257;
                    let hdist = reader.read_bits(5)? as usize + 1;
                    let hclen = reader.read_bits(4)? as usize + 4;
                    const ORDER: [usize; 19] = [
                        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                    ];
                    let mut cl_lengths = [0u8; 19];
                    for &slot in ORDER.iter().take(hclen) {
                        cl_lengths[slot] = reader.read_bits(3)? as u8;
                    }
                    let cl_table = Huffman::build(&cl_lengths)?;
                    let total = hlit + hdist;
                    let mut lengths = Vec::with_capacity(total);
                    while lengths.len() < total {
                        let sym = cl_table.decode(&mut reader)?;
                        match sym {
                            0..=15 => lengths.push(sym as u8),
                            16 => {
                                let prev = *lengths.last().ok_or_else(|| {
                                    CoreError::Validation("deflate repeat with no previous".into())
                                })?;
                                let repeat = reader.read_bits(2)? as usize + 3;
                                for _ in 0..repeat {
                                    lengths.push(prev);
                                }
                            }
                            17 => {
                                let repeat = reader.read_bits(3)? as usize + 3;
                                lengths.extend(std::iter::repeat_n(0u8, repeat));
                            }
                            18 => {
                                let repeat = reader.read_bits(7)? as usize + 11;
                                lengths.extend(std::iter::repeat_n(0u8, repeat));
                            }
                            other => {
                                return Err(CoreError::Validation(format!(
                                    "invalid deflate code length symbol {other}"
                                )))
                            }
                        }
                    }
                    if lengths.len() != total {
                        return Err(CoreError::Validation("deflate code lengths overrun".into()));
                    }
                    let lit = Huffman::build(&lengths[..hlit])?;
                    let dist = Huffman::build(&lengths[hlit..])?;
                    (lit, dist)
                };
                const LEN_BASE: [u16; 29] = [
                    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67,
                    83, 99, 115, 131, 163, 195, 227, 258,
                ];
                const LEN_EXTRA: [u32; 29] = [
                    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5,
                    5, 5, 0,
                ];
                const DIST_BASE: [u16; 30] = [
                    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769,
                    1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
                ];
                const DIST_EXTRA: [u32; 30] = [
                    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11,
                    11, 12, 12, 13, 13,
                ];
                loop {
                    let sym = lit_table.decode(&mut reader)?;
                    if sym < 256 {
                        if out.len() >= max_output {
                            return Err(CoreError::Validation(
                                "deflate output exceeds limit".into(),
                            ));
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let len_idx = (sym - 257) as usize;
                        let base = *LEN_BASE.get(len_idx).ok_or_else(|| {
                            CoreError::Validation("invalid deflate length symbol".into())
                        })?;
                        let extra_bits = LEN_EXTRA[len_idx];
                        let length = base as usize + reader.read_bits(extra_bits)? as usize;
                        let dist_sym = dist_table.decode(&mut reader)? as usize;
                        let dist_base = *DIST_BASE.get(dist_sym).ok_or_else(|| {
                            CoreError::Validation("invalid deflate distance symbol".into())
                        })?;
                        let dist_extra = DIST_EXTRA[dist_sym];
                        let distance = dist_base as usize + reader.read_bits(dist_extra)? as usize;
                        if distance == 0 || distance > out.len() {
                            return Err(CoreError::Validation(
                                "deflate back-reference out of range".into(),
                            ));
                        }
                        if out.len() + length > max_output {
                            return Err(CoreError::Validation(
                                "deflate output exceeds limit".into(),
                            ));
                        }
                        for _ in 0..length {
                            let src = out.len() - distance;
                            let byte = out[src];
                            out.push(byte);
                        }
                    }
                }
            }
            _ => return Err(CoreError::Validation("invalid deflate block type".into())),
        }
        if out.len() > max_output {
            return Err(CoreError::Validation("deflate output exceeds limit".into()));
        }
        if bfinal == 1 {
            break;
        }
    }
    reader.align_to_byte();
    let checksum_start = reader.byte_pos;
    let checksum_bytes = reader
        .data
        .get(checksum_start..checksum_start + 4)
        .ok_or_else(|| CoreError::Validation("zlib stream missing adler32 checksum".into()))?;
    let stored_adler = u32::from_be_bytes([
        checksum_bytes[0],
        checksum_bytes[1],
        checksum_bytes[2],
        checksum_bytes[3],
    ]);
    let expected_adler = adler32(&out);
    if stored_adler != expected_adler {
        return Err(CoreError::Validation(format!(
            "zlib adler32 mismatch: expected {expected_adler:08x}, got {stored_adler:08x}"
        )));
    }
    Ok(out)
}

/// Decoded frame metadata from a WebP animation container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebpFrame {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u32,
    pub dispose_to_background: bool,
    pub blend: bool,
    /// Raw VP8/VP8L bitstream for this frame.
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebpAnimation {
    pub width: u32,
    pub height: u32,
    pub loop_count: u16,
    pub frames: Vec<WebpFrame>,
}

fn le_u24(data: &[u8]) -> CoreResult<u32> {
    if data.len() < 3 {
        return Err(CoreError::Validation("truncated 24-bit field".into()));
    }
    Ok(data[0] as u32 | ((data[1] as u32) << 8) | ((data[2] as u32) << 16))
}

/// Parse a RIFF/WebP container into animation frame metadata.
pub fn parse_webp(bytes: &[u8]) -> CoreResult<WebpAnimation> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return Err(CoreError::Validation("invalid webp RIFF header".into()));
    }
    let riff_size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let container_end = (riff_size + 8).min(bytes.len());
    let mut width = 0u32;
    let mut height = 0u32;
    let mut loop_count = 0u16;
    let mut frames: Vec<WebpFrame> = Vec::new();
    let mut fallback_still: Option<(u32, u32, Vec<u8>)> = None;

    let mut offset = 12usize;
    while offset + 8 <= container_end {
        let fourcc = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        let data_start = offset + 8;
        let data_end = data_start
            .checked_add(size)
            .ok_or_else(|| CoreError::Validation("webp chunk size overflow".into()))?;
        if data_end > bytes.len() {
            return Err(CoreError::Validation("truncated webp chunk".into()));
        }
        let data = &bytes[data_start..data_end];
        match fourcc {
            b"VP8X" => {
                if data.len() < 10 {
                    return Err(CoreError::Validation("webp VP8X chunk truncated".into()));
                }
                width = le_u24(&data[4..7])? + 1;
                height = le_u24(&data[7..10])? + 1;
            }
            b"ANIM" => {
                if data.len() < 6 {
                    return Err(CoreError::Validation("webp ANIM chunk truncated".into()));
                }
                loop_count = u16::from_le_bytes([data[4], data[5]]);
            }
            b"ANMF" => {
                if data.len() < 16 {
                    return Err(CoreError::Validation("webp ANMF chunk truncated".into()));
                }
                let x = le_u24(&data[0..3])? * 2;
                let y = le_u24(&data[3..6])? * 2;
                let frame_width = le_u24(&data[6..9])? + 1;
                let frame_height = le_u24(&data[9..12])? + 1;
                let duration_ms = le_u24(&data[12..15])?;
                let flags = data[15];
                frames.push(WebpFrame {
                    x,
                    y,
                    width: frame_width,
                    height: frame_height,
                    duration_ms,
                    dispose_to_background: flags & 0x01 != 0,
                    blend: flags & 0x02 == 0,
                    data: data[16..].to_vec(),
                });
            }
            b"VP8 " => {
                if data.len() >= 10 && data[3] == 0x9D && data[4] == 0x01 && data[5] == 0x2A {
                    let w = u16::from_le_bytes([data[6], data[7]]) & 0x3FFF;
                    let h = u16::from_le_bytes([data[8], data[9]]) & 0x3FFF;
                    if width == 0 || height == 0 {
                        width = w as u32;
                        height = h as u32;
                    }
                }
                if fallback_still.is_none() {
                    fallback_still = Some((width, height, data.to_vec()));
                }
            }
            b"VP8L" => {
                if data.len() >= 5 && data[0] == 0x2F {
                    let bits = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
                    let w = (bits & 0x3FFF) + 1;
                    let h = ((bits >> 14) & 0x3FFF) + 1;
                    if width == 0 || height == 0 {
                        width = w;
                        height = h;
                    }
                }
                if fallback_still.is_none() {
                    fallback_still = Some((width, height, data.to_vec()));
                }
            }
            _ => {}
        }
        offset = data_end + (size & 1);
    }

    if frames.is_empty() {
        if let Some((w, h, data)) = fallback_still {
            if w > 0 && h > 0 {
                width = w;
                height = h;
                frames.push(WebpFrame {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                    duration_ms: 0,
                    dispose_to_background: false,
                    blend: true,
                    data,
                });
            }
        }
    }
    if width == 0 || height == 0 || frames.is_empty() {
        return Err(CoreError::Validation(
            "webp container has no decodable image frames".into(),
        ));
    }
    if width > 8192 || height > 8192 {
        return Err(CoreError::Validation("webp dimensions exceed 8192".into()));
    }
    Ok(WebpAnimation {
        width,
        height,
        loop_count,
        frames,
    })
}

/// CRC-32 used by PNG chunks and test fixtures.
pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

/// Adler-32 checksum used by zlib streams.
pub(crate) fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

#[cfg(test)]
pub(crate) mod test_png {
    use super::{adler32, crc32, RgbaImage};

    /// Encode a zlib stream using stored (uncompressed) DEFLATE blocks.
    pub fn zlib_stored(raw: &[u8]) -> Vec<u8> {
        let mut out = vec![0x78, 0x01];
        let mut offset = 0usize;
        while offset < raw.len() || offset == 0 {
            let remaining = raw.len() - offset;
            let chunk_len = remaining.min(65_535);
            let is_final = offset + chunk_len >= raw.len();
            out.push(if is_final { 1 } else { 0 });
            let len = chunk_len as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(&raw[offset..offset + chunk_len]);
            offset += chunk_len;
            if raw.is_empty() {
                break;
            }
        }
        out.extend_from_slice(&adler32(raw).to_be_bytes());
        out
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

    pub fn encode_png_rgba(image: &RgbaImage) -> Vec<u8> {
        let mut raw = Vec::with_capacity((image.width as usize * 4 + 1) * image.height as usize);
        for y in 0..image.height {
            raw.push(0);
            for x in 0..image.width {
                raw.extend_from_slice(&image.get_pixel(x, y));
            }
        }
        let compressed = zlib_stored(&raw);
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&image.width.to_be_bytes());
        ihdr.extend_from_slice(&image.height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
        out.extend_from_slice(&png_chunk(b"IDAT", &compressed));
        out.extend_from_slice(&png_chunk(b"IEND", &[]));
        out
    }

    /// Encode an APNG with the given frame images, all full-canvas.
    pub fn encode_apng_rgba(frames: &[RgbaImage], delay_num: u16, delay_den: u16) -> Vec<u8> {
        let first = match frames.first() {
            Some(f) => f,
            None => return Vec::new(),
        };
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&first.width.to_be_bytes());
        ihdr.extend_from_slice(&first.height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
        let mut actl = Vec::new();
        actl.extend_from_slice(&(frames.len() as u32).to_be_bytes());
        actl.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&png_chunk(b"acTL", &actl));
        let mut sequence = 0u32;
        for (idx, frame) in frames.iter().enumerate() {
            let mut fctl = Vec::new();
            fctl.extend_from_slice(&sequence.to_be_bytes());
            sequence += 1;
            fctl.extend_from_slice(&frame.width.to_be_bytes());
            fctl.extend_from_slice(&frame.height.to_be_bytes());
            fctl.extend_from_slice(&0u32.to_be_bytes());
            fctl.extend_from_slice(&0u32.to_be_bytes());
            fctl.extend_from_slice(&delay_num.to_be_bytes());
            fctl.extend_from_slice(&delay_den.to_be_bytes());
            fctl.push(0);
            fctl.push(0);
            out.extend_from_slice(&png_chunk(b"fcTL", &fctl));
            let mut raw = Vec::new();
            for y in 0..frame.height {
                raw.push(0);
                for x in 0..frame.width {
                    raw.extend_from_slice(&frame.get_pixel(x, y));
                }
            }
            let compressed = zlib_stored(&raw);
            if idx == 0 {
                out.extend_from_slice(&png_chunk(b"IDAT", &compressed));
            } else {
                let mut fdat = Vec::new();
                fdat.extend_from_slice(&sequence.to_be_bytes());
                sequence += 1;
                fdat.extend_from_slice(&compressed);
                out.extend_from_slice(&png_chunk(b"fdAT", &fdat));
            }
        }
        out.extend_from_slice(&png_chunk(b"IEND", &[]));
        out
    }

    /// Build a minimal animated WebP RIFF container (metadata only).
    pub fn encode_webp_animation(width: u32, height: u32, frame_count: u32) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(b"WEBP");
        let mut vp8x = vec![0u8; 10];
        vp8x[0] = 0x02; // animation flag
        let w = (width.saturating_sub(1)).to_le_bytes();
        let h = (height.saturating_sub(1)).to_le_bytes();
        vp8x[4] = w[0];
        vp8x[5] = w[1];
        vp8x[6] = w[2];
        vp8x[7] = h[0];
        vp8x[8] = h[1];
        vp8x[9] = h[2];
        push_riff_chunk(&mut body, b"VP8X", &vp8x);
        let anim = [0u8, 0, 0, 0, 0, 0];
        push_riff_chunk(&mut body, b"ANIM", &anim);
        for idx in 0..frame_count {
            let mut anmf = Vec::new();
            let w = (width.saturating_sub(1)).to_le_bytes();
            let h = (height.saturating_sub(1)).to_le_bytes();
            let dur = 100u32.to_le_bytes();
            anmf.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // x, y
            anmf.extend_from_slice(&w[..3]);
            anmf.extend_from_slice(&h[..3]);
            anmf.extend_from_slice(&dur[..3]);
            anmf.push(0); // flags
            anmf.extend_from_slice(&[0xAA, idx as u8, 0xBB]);
            push_riff_chunk(&mut body, b"ANMF", &anmf);
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    fn push_riff_chunk(out: &mut Vec<u8>, fourcc: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(fourcc);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inflate_decodes_fixed_huffman_zlib_stream() {
        let zlib = [
            0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15,
        ];
        let out = inflate_zlib(&zlib, 64).expect("fixed huffman stream decodes");
        assert_eq!(out, b"hello");
    }

    #[test]
    fn png_roundtrip_and_crc_validation() {
        let image = RgbaImage::from_pixels(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128,
            ],
        )
        .expect("valid pixels");
        let encoded = test_png::encode_png_rgba(&image);
        let decoded = decode_png(&encoded).expect("png decodes");
        assert_eq!(decoded, image);

        let mut corrupt = encoded.clone();
        let last = corrupt.len() - 1;
        corrupt[last] ^= 0xFF;
        assert!(decode_png(&corrupt).is_err(), "bad crc must be rejected");
    }

    #[test]
    fn apng_roundtrip_preserves_frames_and_delays() {
        let mut a = RgbaImage::new(2, 2);
        a.fill([255, 0, 0, 255]);
        let mut b = RgbaImage::new(2, 2);
        b.fill([0, 0, 255, 255]);
        let bytes = test_png::encode_apng_rgba(&[a.clone(), b.clone()], 1, 10);
        let animation = decode_apng(&bytes).expect("apng decodes");
        assert_eq!(animation.width, 2);
        assert_eq!(animation.height, 2);
        assert_eq!(animation.frames.len(), 2);
        assert_eq!(animation.frames[0].image, a);
        assert_eq!(animation.frames[1].image, b);
        assert_eq!(animation.frames[0].delay_ms, 100);
    }

    #[test]
    fn webp_container_metadata_is_parsed() {
        let bytes = test_png::encode_webp_animation(24, 16, 2);
        let animation = parse_webp(&bytes).expect("webp parses");
        assert_eq!(animation.width, 24);
        assert_eq!(animation.height, 16);
        assert_eq!(animation.frames.len(), 2);
        assert_eq!(animation.frames[0].duration_ms, 100);
        assert_eq!(animation.frames[0].width, 24);
        assert_eq!(animation.frames[0].height, 16);
        assert!(!animation.frames[0].data.is_empty());
        assert!(parse_webp(b"not a webp").is_err());
    }

    #[test]
    fn rgba_blend_and_scale_behaviour() {
        let mut canvas = RgbaImage::new(2, 1);
        canvas.set_pixel(0, 0, [0, 0, 0, 255]);
        canvas.blend_pixel(0, 0, [255, 255, 255, 128]);
        let blended = canvas.get_pixel(0, 0);
        assert!(blended[0] > 100 && blended[0] < 200);
        assert_eq!(blended[3], 255);
        let scaled = canvas.scaled(4, 2);
        assert_eq!(scaled.width, 4);
        assert_eq!(scaled.height, 2);
        assert_eq!(scaled.get_pixel(1, 0), blended);
        assert_eq!(scaled.get_pixel(3, 1), [0, 0, 0, 0]);
    }
}
