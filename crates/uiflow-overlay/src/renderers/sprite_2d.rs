//! 2D sprite renderers: Petdex 8x9 sprite sheets and procedural Clawd states.

use std::path::{Component, Path, PathBuf};

use uiflow_core::{
    AvatarFormat, AvatarFrame, AvatarManifest, AvatarRenderer, AvatarState, CoreError, CoreResult,
};

use super::image_io::{decode_png, RgbaImage};
use super::raster::{draw_text, fill_ellipse, fill_rect, hsv_to_rgb, parse_hex_color, stroke_rect};

pub(crate) fn resolve_asset_path(asset_root: &Path, relative: &str) -> CoreResult<PathBuf> {
    let candidate = Path::new(relative);
    if candidate.is_absolute() {
        return Err(CoreError::Validation(format!(
            "asset path must be relative to the package root: {relative}"
        )));
    }
    if candidate.components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(CoreError::Validation(format!(
            "asset path must not escape the package root: {relative}"
        )));
    }
    Ok(asset_root.join(candidate))
}

pub(crate) fn validate_manifest_for(
    manifest: &AvatarManifest,
    expected_name: &str,
) -> CoreResult<()> {
    manifest.validate()?;
    if manifest.id.trim().is_empty() {
        return Err(CoreError::Validation("avatar id must be non-empty".into()));
    }
    let actual = match &manifest.format {
        AvatarFormat::SpriteSheet8x9 { .. } => "sprite_sheet_8x9",
        AvatarFormat::ClawdTheme { .. } => "clawd_theme",
        AvatarFormat::AnimatedFrames { .. } => "animated_frames",
        AvatarFormat::VectorLottie { .. } => "vector_lottie",
        AvatarFormat::Vrm3d { .. } => "vrm_3d",
        AvatarFormat::Live2d { .. } => "live2d",
    };
    if actual != expected_name {
        return Err(CoreError::Validation(format!(
            "renderer for {expected_name} cannot load avatar format {actual}"
        )));
    }
    Ok(())
}

/// Row mapping for the 8x9 Petdex grid. Rows 0..=7 map the 8 avatar states;
/// row 8 is reserved as the Petdex spare/frame row.
pub fn petdex_state_row(state: AvatarState) -> u32 {
    match state {
        AvatarState::Idle => 0,
        AvatarState::Thinking => 1,
        AvatarState::Working => 2,
        AvatarState::Success => 3,
        AvatarState::Warning => 4,
        AvatarState::Error => 5,
        AvatarState::WaitingApproval => 6,
        AvatarState::Sleeping => 7,
    }
}

pub const PETDEX_COLUMNS: u32 = 8;
pub const PETDEX_ROWS: u32 = 9;
pub const PETDEX_SPARE_ROW: u32 = 8;

/// Petdex 8x9 PNG sprite-sheet renderer.
#[derive(Debug)]
pub struct PetdexSpriteRenderer {
    sheet: Option<RgbaImage>,
    columns: u32,
    rows: u32,
    frame_width: u32,
    frame_height: u32,
    fps: u32,
    target_width: u32,
    target_height: u32,
    state: AvatarState,
    elapsed_ms: u64,
}

impl Default for PetdexSpriteRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl PetdexSpriteRenderer {
    pub fn new() -> Self {
        Self {
            sheet: None,
            columns: PETDEX_COLUMNS,
            rows: PETDEX_ROWS,
            frame_width: 64,
            frame_height: 64,
            fps: 12,
            target_width: 64,
            target_height: 64,
            state: AvatarState::Idle,
            elapsed_ms: 0,
        }
    }

    pub fn state(&self) -> AvatarState {
        self.state
    }

    pub fn frame_count(&self) -> u32 {
        self.columns
    }

    fn frame_interval_ms(&self) -> u32 {
        (1000 / self.fps.max(1)).max(1)
    }

    fn sample(&self, frame_col: u32, row: u32) -> CoreResult<RgbaImage> {
        let sheet = self
            .sheet
            .as_ref()
            .ok_or_else(|| CoreError::Internal("sprite sheet renderer is not loaded".into()))?;
        let sx = frame_col.saturating_mul(self.frame_width);
        let sy = row.saturating_mul(self.frame_height);
        let cell = sheet.crop(sx, sy, self.frame_width, self.frame_height);
        Ok(cell.scaled(self.target_width, self.target_height))
    }
}

impl AvatarRenderer for PetdexSpriteRenderer {
    fn supported_format(&self) -> &str {
        "sprite_sheet_8x9"
    }

    fn load(&mut self, manifest: &AvatarManifest, asset_root: &Path) -> CoreResult<()> {
        validate_manifest_for(manifest, self.supported_format())?;
        let (sheet_path, columns, rows, frame_width, frame_height, fps) = match &manifest.format {
            AvatarFormat::SpriteSheet8x9 {
                sheet_path,
                columns,
                rows,
                frame_width,
                frame_height,
                fps,
            } => (
                sheet_path,
                *columns as u32,
                *rows as u32,
                *frame_width,
                *frame_height,
                *fps as u32,
            ),
            _ => {
                return Err(CoreError::Validation(
                    "PetdexSpriteRenderer requires sprite_sheet_8x9 format".into(),
                ))
            }
        };
        if columns != PETDEX_COLUMNS || rows != PETDEX_ROWS {
            return Err(CoreError::Validation(
                "Petdex sprite grid must be exactly 8x9".into(),
            ));
        }
        if frame_width == 0 || frame_height == 0 {
            return Err(CoreError::Validation(
                "sprite frame dimensions must be > 0".into(),
            ));
        }
        let path = resolve_asset_path(asset_root, sheet_path)?;
        let bytes = std::fs::read(&path).map_err(|err| {
            CoreError::Io(std::io::Error::new(
                err.kind(),
                format!("failed to read sprite sheet {}: {err}", path.display()),
            ))
        })?;
        let sheet = decode_png(&bytes)?;
        let needed_width = frame_width
            .checked_mul(columns)
            .ok_or_else(|| CoreError::Validation("sprite sheet width overflow".into()))?;
        let needed_height = frame_height
            .checked_mul(rows)
            .ok_or_else(|| CoreError::Validation("sprite sheet height overflow".into()))?;
        if sheet.width < needed_width || sheet.height < needed_height {
            return Err(CoreError::Validation(format!(
                "sprite sheet {} is {}x{}, expected at least {needed_width}x{needed_height}",
                path.display(),
                sheet.width,
                sheet.height
            )));
        }
        self.sheet = Some(sheet);
        self.columns = columns;
        self.rows = rows;
        self.frame_width = frame_width;
        self.frame_height = frame_height;
        self.fps = fps.max(1);
        self.target_width = manifest.hit_box.width.max(1);
        self.target_height = manifest.hit_box.height.max(1);
        self.state = AvatarState::Idle;
        self.elapsed_ms = 0;
        Ok(())
    }

    fn set_state(&mut self, state: AvatarState) -> CoreResult<()> {
        self.state = state;
        self.elapsed_ms = 0;
        Ok(())
    }

    fn next_frame(&mut self, delta_ms: u32) -> CoreResult<AvatarFrame> {
        let interval = self.frame_interval_ms();
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms as u64);
        let frame_col = ((self.elapsed_ms / interval as u64) % self.columns as u64) as u32;
        let row = petdex_state_row(self.state);
        let image = self.sample(frame_col, row)?;
        Ok(AvatarFrame {
            width: image.width,
            height: image.height,
            rgba_pixels: image.pixels,
            duration_ms: interval,
        })
    }
}

/// Clawd procedural mascot renderer (`clawd_theme`).
#[derive(Debug)]
pub struct ClawdRenderer {
    palette_variant: String,
    body_color: [u8; 4],
    accent_color: [u8; 4],
    state: AvatarState,
    elapsed_ms: u64,
    target_width: u32,
    target_height: u32,
    manifest_path: Option<String>,
}

pub const CLAWD_FRAME_MS: u32 = 125;
pub const CLAWD_FRAME_COUNT: u32 = 4;

impl Default for ClawdRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl ClawdRenderer {
    pub fn new() -> Self {
        Self {
            palette_variant: "clawd".into(),
            body_color: [217, 119, 87, 255],
            accent_color: [240, 246, 252, 255],
            state: AvatarState::Idle,
            elapsed_ms: 0,
            target_width: 64,
            target_height: 64,
            manifest_path: None,
        }
    }

    pub fn state(&self) -> AvatarState {
        self.state
    }

    pub fn palette_variant(&self) -> &str {
        &self.palette_variant
    }

    pub fn body_color(&self) -> [u8; 4] {
        self.body_color
    }

    pub fn accent_color(&self) -> [u8; 4] {
        self.accent_color
    }

    fn resolve_palette(variant: &str, manifest_bytes: Option<&[u8]>) -> ([u8; 4], [u8; 4]) {
        let lower = variant.to_ascii_lowercase();
        let (mut body, mut accent) = match lower.as_str() {
            "midnight" => ([88, 166, 255, 255], [210, 168, 255, 255]),
            "sunset" => ([248, 81, 73, 255], [227, 179, 65, 255]),
            "mint" => ([63, 185, 80, 255], [86, 212, 221, 255]),
            "amber" => ([210, 153, 34, 255], [248, 81, 73, 255]),
            "clawd" | "default" => ([217, 119, 87, 255], [240, 246, 252, 255]),
            other => {
                let mut hash: u32 = 2166136261;
                for byte in other.bytes() {
                    hash ^= byte as u32;
                    hash = hash.wrapping_mul(16777619);
                }
                let hue = (hash % 360) as f64;
                (
                    hsv_to_rgb(hue, 0.55, 0.95),
                    hsv_to_rgb((hue + 180.0) % 360.0, 0.35, 1.0),
                )
            }
        };
        if let Some(bytes) = manifest_bytes {
            if let Ok(text) = std::str::from_utf8(bytes) {
                if let Ok(value) = super::json::parse_json(text) {
                    if let Some(hex) = value.get("body_color").and_then(|v| v.as_str()) {
                        body = parse_hex_color(hex, body);
                    }
                    if let Some(hex) = value.get("accent_color").and_then(|v| v.as_str()) {
                        accent = parse_hex_color(hex, accent);
                    }
                }
            }
        }
        (body, accent)
    }

    /// Render a 64x64 Clawd frame then scale it to the manifest hit box.
    pub fn render_clawd_frame(
        state: AvatarState,
        frame_index: u32,
        body: [u8; 4],
        accent: [u8; 4],
        width: u32,
        height: u32,
    ) -> RgbaImage {
        let frame = frame_index % CLAWD_FRAME_COUNT;
        let mut canvas = RgbaImage::new(64, 64);
        let bob = [0i32, -1, 0, 1][frame as usize];
        let body_cy = 34.0 + bob as f64;
        let eye_color = [17u8, 24, 39, 255];

        // Feet / claws.
        fill_ellipse(&mut canvas, 17.0, 54.0 + bob as f64, 7.0, 4.0, body);
        fill_ellipse(&mut canvas, 47.0, 54.0 + bob as f64, 7.0, 4.0, body);
        // Body.
        fill_ellipse(&mut canvas, 32.0, body_cy, 21.0, 19.0, body);
        // Belly highlight.
        fill_ellipse(
            &mut canvas,
            32.0,
            body_cy + 5.0,
            11.0,
            9.0,
            [
                body[0].saturating_add(24),
                body[1].saturating_add(24),
                body[2].saturating_add(24),
                255,
            ],
        );
        // Antennae.
        fill_rect(&mut canvas, 22, 10 + bob, 2, 10, body);
        fill_rect(&mut canvas, 40, 10 + bob, 2, 10, body);
        fill_ellipse(&mut canvas, 23.0, 9.0 + bob as f64, 3.0, 3.0, accent);
        fill_ellipse(&mut canvas, 41.0, 9.0 + bob as f64, 3.0, 3.0, accent);

        match state {
            AvatarState::Sleeping => {
                fill_rect(&mut canvas, 22, 31 + bob, 7, 2, eye_color);
                fill_rect(&mut canvas, 36, 31 + bob, 7, 2, eye_color);
                let z_shift = (frame as i32) * 3;
                draw_text(&mut canvas, "Z", 46 + z_shift, 8 - z_shift, 1, accent);
            }
            AvatarState::Error => {
                // X eyes.
                for d in 0..2 {
                    for part in 0..2 {
                        fill_rect(
                            &mut canvas,
                            22 + d + part,
                            25 + d + bob,
                            2,
                            2,
                            [248, 81, 73, 255],
                        );
                        fill_rect(
                            &mut canvas,
                            27 - d + part,
                            25 + d + bob,
                            2,
                            2,
                            [248, 81, 73, 255],
                        );
                        fill_rect(
                            &mut canvas,
                            38 + d + part,
                            25 + d + bob,
                            2,
                            2,
                            [248, 81, 73, 255],
                        );
                        fill_rect(
                            &mut canvas,
                            43 - d + part,
                            25 + d + bob,
                            2,
                            2,
                            [248, 81, 73, 255],
                        );
                    }
                }
                let shake = if frame % 2 == 0 { 1 } else { -1 };
                stroke_rect(&mut canvas, 8 + shake, 16, 48, 42, [248, 81, 73, 160]);
            }
            AvatarState::Thinking => {
                fill_ellipse(
                    &mut canvas,
                    25.0,
                    24.0 + bob as f64,
                    4.0,
                    4.0,
                    [255, 255, 255, 255],
                );
                fill_ellipse(
                    &mut canvas,
                    39.0,
                    24.0 + bob as f64,
                    4.0,
                    4.0,
                    [255, 255, 255, 255],
                );
                let look_up = -1i32;
                fill_ellipse(
                    &mut canvas,
                    25.0,
                    23.0 + bob as f64 + look_up as f64,
                    2.0,
                    2.0,
                    eye_color,
                );
                fill_ellipse(
                    &mut canvas,
                    39.0,
                    23.0 + bob as f64 + look_up as f64,
                    2.0,
                    2.0,
                    eye_color,
                );
                for dot in 0..3u32 {
                    let active = (frame % 3) == dot;
                    let color = if active { accent } else { [139, 148, 158, 120] };
                    fill_ellipse(&mut canvas, 48.0 + dot as f64 * 5.0, 12.0, 1.8, 1.8, color);
                }
            }
            AvatarState::Working => {
                fill_ellipse(
                    &mut canvas,
                    25.0,
                    23.0 + bob as f64,
                    4.0,
                    4.0,
                    [255, 255, 255, 255],
                );
                fill_ellipse(
                    &mut canvas,
                    39.0,
                    23.0 + bob as f64,
                    4.0,
                    4.0,
                    [255, 255, 255, 255],
                );
                let pupil_dx = if frame % 2 == 0 { 1.0 } else { -1.0 };
                fill_ellipse(
                    &mut canvas,
                    25.0 + pupil_dx,
                    23.0 + bob as f64,
                    2.0,
                    2.0,
                    eye_color,
                );
                fill_ellipse(
                    &mut canvas,
                    39.0 + pupil_dx,
                    23.0 + bob as f64,
                    2.0,
                    2.0,
                    eye_color,
                );
                // Animated progress bar under the belly.
                fill_rect(&mut canvas, 18, 47, 28, 4, [26, 34, 46, 220]);
                let progress = 7 + frame * 6;
                fill_rect(&mut canvas, 19, 48, progress, 2, [63, 185, 80, 255]);
                for line in 0..2u32 {
                    let x = 2 + line as i32 * 2;
                    let y = 20 + ((frame + line) % 2) as i32 * 8;
                    fill_rect(&mut canvas, x, y, 2, 8, accent);
                    fill_rect(&mut canvas, 60 - x, y, 2, 8, accent);
                }
            }
            AvatarState::Success => {
                fill_ellipse(
                    &mut canvas,
                    25.0,
                    23.0 + bob as f64,
                    4.0,
                    4.0,
                    [255, 255, 255, 255],
                );
                fill_ellipse(
                    &mut canvas,
                    39.0,
                    23.0 + bob as f64,
                    4.0,
                    4.0,
                    [255, 255, 255, 255],
                );
                fill_ellipse(&mut canvas, 25.0, 23.0 + bob as f64, 2.0, 2.0, eye_color);
                fill_ellipse(&mut canvas, 39.0, 23.0 + bob as f64, 2.0, 2.0, eye_color);
                // Smile arc.
                fill_rect(&mut canvas, 27, 35 + bob, 10, 2, [63, 185, 80, 255]);
                fill_rect(&mut canvas, 25, 33 + bob, 2, 2, [63, 185, 80, 255]);
                fill_rect(&mut canvas, 37, 33 + bob, 2, 2, [63, 185, 80, 255]);
                let spark: u32 = 2 + (frame % 2) * 2;
                fill_rect(&mut canvas, 54, 10, spark, 2, [63, 185, 80, 255]);
                fill_rect(
                    &mut canvas,
                    54 + (spark / 2) as i32,
                    10 - (spark / 2) as i32,
                    2,
                    spark,
                    [63, 185, 80, 255],
                );
                fill_rect(&mut canvas, 6, 40, 2, spark, [63, 185, 80, 255]);
            }
            AvatarState::Warning => {
                fill_ellipse(
                    &mut canvas,
                    25.0,
                    23.0 + bob as f64,
                    4.0,
                    4.0,
                    [255, 255, 255, 255],
                );
                fill_ellipse(
                    &mut canvas,
                    39.0,
                    23.0 + bob as f64,
                    4.0,
                    4.0,
                    [255, 255, 255, 255],
                );
                fill_ellipse(&mut canvas, 25.0, 24.0 + bob as f64, 2.0, 2.0, eye_color);
                fill_ellipse(&mut canvas, 39.0, 24.0 + bob as f64, 2.0, 2.0, eye_color);
                fill_rect(&mut canvas, 31, 17, 2, 7, [210, 153, 34, 255]);
                fill_rect(&mut canvas, 31, 26, 2, 2, [210, 153, 34, 255]);
                if frame % 2 == 0 {
                    stroke_rect(&mut canvas, 5, 5, 54, 54, [210, 153, 34, 180]);
                }
            }
            AvatarState::WaitingApproval => {
                fill_ellipse(
                    &mut canvas,
                    25.0,
                    23.0 + bob as f64,
                    4.0,
                    4.0,
                    [255, 255, 255, 255],
                );
                fill_ellipse(
                    &mut canvas,
                    39.0,
                    23.0 + bob as f64,
                    4.0,
                    4.0,
                    [255, 255, 255, 255],
                );
                fill_ellipse(&mut canvas, 25.0, 23.0 + bob as f64, 2.0, 2.0, eye_color);
                fill_ellipse(&mut canvas, 39.0, 23.0 + bob as f64, 2.0, 2.0, eye_color);
                // Pulsing approval ring.
                let pulse = 1 + (frame % 2) as i32;
                stroke_rect(
                    &mut canvas,
                    2 + pulse,
                    2 + pulse,
                    60 - pulse as u32 * 2,
                    60 - pulse as u32 * 2,
                    accent,
                );
                draw_text(&mut canvas, "!", 58, 8, 1, accent);
            }
            AvatarState::Idle => {
                let blink = frame == 3;
                if blink {
                    fill_rect(&mut canvas, 22, 24 + bob, 7, 2, eye_color);
                    fill_rect(&mut canvas, 36, 24 + bob, 7, 2, eye_color);
                } else {
                    fill_ellipse(
                        &mut canvas,
                        25.0,
                        23.0 + bob as f64,
                        4.0,
                        4.0,
                        [255, 255, 255, 255],
                    );
                    fill_ellipse(
                        &mut canvas,
                        39.0,
                        23.0 + bob as f64,
                        4.0,
                        4.0,
                        [255, 255, 255, 255],
                    );
                    fill_ellipse(&mut canvas, 25.0, 23.0 + bob as f64, 2.0, 2.0, eye_color);
                    fill_ellipse(&mut canvas, 39.0, 23.0 + bob as f64, 2.0, 2.0, eye_color);
                }
            }
        }
        canvas.scaled(width, height)
    }
}

impl AvatarRenderer for ClawdRenderer {
    fn supported_format(&self) -> &str {
        "clawd_theme"
    }

    fn load(&mut self, manifest: &AvatarManifest, asset_root: &Path) -> CoreResult<()> {
        validate_manifest_for(manifest, self.supported_format())?;
        let (manifest_path, palette_variant) = match &manifest.format {
            AvatarFormat::ClawdTheme {
                manifest_path,
                palette_variant,
            } => (manifest_path, palette_variant),
            _ => {
                return Err(CoreError::Validation(
                    "ClawdRenderer requires clawd_theme format".into(),
                ))
            }
        };
        let path = resolve_asset_path(asset_root, manifest_path)?;
        let bytes = std::fs::read(&path).map_err(|err| {
            CoreError::Io(std::io::Error::new(
                err.kind(),
                format!("failed to read clawd manifest {}: {err}", path.display()),
            ))
        })?;
        let (body, accent) = Self::resolve_palette(palette_variant, Some(&bytes));
        self.palette_variant = palette_variant.clone();
        self.body_color = body;
        self.accent_color = accent;
        self.state = AvatarState::Idle;
        self.elapsed_ms = 0;
        self.target_width = manifest.hit_box.width.max(1);
        self.target_height = manifest.hit_box.height.max(1);
        self.manifest_path = Some(manifest_path.clone());
        Ok(())
    }

    fn set_state(&mut self, state: AvatarState) -> CoreResult<()> {
        self.state = state;
        self.elapsed_ms = 0;
        Ok(())
    }

    fn next_frame(&mut self, delta_ms: u32) -> CoreResult<AvatarFrame> {
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms as u64);
        let frame_index =
            ((self.elapsed_ms / CLAWD_FRAME_MS as u64) % CLAWD_FRAME_COUNT as u64) as u32;
        let image = ClawdRenderer::render_clawd_frame(
            self.state,
            frame_index,
            self.body_color,
            self.accent_color,
            self.target_width,
            self.target_height,
        );
        Ok(AvatarFrame {
            width: image.width,
            height: image.height,
            rgba_pixels: image.pixels,
            duration_ms: CLAWD_FRAME_MS,
        })
    }
}
