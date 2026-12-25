//! Live2D Cubism slot: trait adapter with a software fallback backend.

use std::path::Path;

use uiflow_core::{
    AvatarFormat, AvatarFrame, AvatarManifest, AvatarRenderer, AvatarState, CoreError, CoreResult,
};

use super::image_io::RgbaImage;
use super::raster::{fill_ellipse, fill_rect, hsv_to_rgb, stroke_rect};
use super::sprite_2d::{resolve_asset_path, validate_manifest_for};

/// Backend slot that a Cubism/native Live2D runtime can implement.
pub trait Live2dBackend: Send + Sync {
    fn backend_name(&self) -> &str;
    fn load(
        &mut self,
        model_json_path: &Path,
        cubism_version: u8,
        physics_enabled: bool,
    ) -> CoreResult<()>;
    fn render(
        &mut self,
        state: AvatarState,
        elapsed_ms: u64,
        width: u32,
        height: u32,
    ) -> CoreResult<RgbaImage>;
}

/// Built-in software fallback that draws a stylized Live2D portrait.
#[derive(Debug, Clone)]
pub struct SoftwareLive2dBackend {
    cubism_version: u8,
    physics_enabled: bool,
    model_path: Option<String>,
}

impl Default for SoftwareLive2dBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftwareLive2dBackend {
    pub fn new() -> Self {
        Self {
            cubism_version: 4,
            physics_enabled: false,
            model_path: None,
        }
    }

    pub fn cubism_version(&self) -> u8 {
        self.cubism_version
    }

    pub fn physics_enabled(&self) -> bool {
        self.physics_enabled
    }
}

impl Live2dBackend for SoftwareLive2dBackend {
    fn backend_name(&self) -> &str {
        "software-live2d"
    }

    fn load(
        &mut self,
        model_json_path: &Path,
        cubism_version: u8,
        physics_enabled: bool,
    ) -> CoreResult<()> {
        if !(3..=5).contains(&cubism_version) {
            return Err(CoreError::Validation(format!(
                "unsupported live2d cubism version {cubism_version}"
            )));
        }
        self.cubism_version = cubism_version;
        self.physics_enabled = physics_enabled;
        self.model_path = Some(model_json_path.display().to_string());
        Ok(())
    }

    fn render(
        &mut self,
        state: AvatarState,
        elapsed_ms: u64,
        width: u32,
        height: u32,
    ) -> CoreResult<RgbaImage> {
        let width = width.max(1);
        let height = height.max(1);
        let mut canvas = RgbaImage::new(width, height);
        let t = elapsed_ms as f64 / 1000.0;
        let sway =
            (t * 2.0).sin() * width as f64 * 0.015 * if self.physics_enabled { 1.0 } else { 0.35 };
        let cx = width as f64 / 2.0 + sway;
        let head_cy = height as f64 * 0.42;
        let head_r = width.min(height) as f64 * 0.26;

        let hair_hue = match state {
            AvatarState::Error => 350.0,
            AvatarState::Warning | AvatarState::WaitingApproval => 42.0,
            AvatarState::Success => 140.0,
            AvatarState::Thinking => 275.0,
            _ => 215.0,
        };
        let hair = hsv_to_rgb(hair_hue, 0.55, 0.85);
        let skin = [247, 220, 202, 255];
        let outfit = hsv_to_rgb((hair_hue + 30.0) % 360.0, 0.45, 0.65);

        // Shoulders/outfit.
        fill_ellipse(
            &mut canvas,
            cx,
            height as f64 * 0.92,
            width as f64 * 0.3,
            height as f64 * 0.2,
            outfit,
        );
        // Back hair.
        fill_ellipse(
            &mut canvas,
            cx,
            head_cy + head_r * 0.25,
            head_r * 1.18,
            head_r * 1.35,
            hair,
        );
        // Face.
        fill_ellipse(&mut canvas, cx, head_cy, head_r, head_r * 1.08, skin);
        // Fringe.
        fill_ellipse(
            &mut canvas,
            cx,
            head_cy - head_r * 0.72,
            head_r * 1.05,
            head_r * 0.5,
            hair,
        );
        // Eyes.
        let eye_dx = head_r * 0.4;
        let eye_y = head_cy + head_r * 0.08;
        let eye_r = (head_r * 0.14).max(1.0);
        if state == AvatarState::Sleeping {
            fill_rect(
                &mut canvas,
                (cx - eye_dx - eye_r) as i32,
                eye_y as i32,
                (eye_r * 2.0) as u32,
                (eye_r * 0.4).max(1.0) as u32,
                [45, 55, 72, 255],
            );
            fill_rect(
                &mut canvas,
                (cx + eye_dx - eye_r) as i32,
                eye_y as i32,
                (eye_r * 2.0) as u32,
                (eye_r * 0.4).max(1.0) as u32,
                [45, 55, 72, 255],
            );
        } else {
            fill_ellipse(
                &mut canvas,
                cx - eye_dx,
                eye_y,
                eye_r,
                eye_r * 1.25,
                [255, 255, 255, 255],
            );
            fill_ellipse(
                &mut canvas,
                cx + eye_dx,
                eye_y,
                eye_r,
                eye_r * 1.25,
                [255, 255, 255, 255],
            );
            let gaze = match state {
                AvatarState::Thinking => -eye_r * 0.25,
                AvatarState::Working => eye_r * 0.2,
                _ => 0.0,
            };
            fill_ellipse(
                &mut canvas,
                cx - eye_dx + gaze,
                eye_y,
                eye_r * 0.6,
                eye_r * 0.85,
                [40, 62, 108, 255],
            );
            fill_ellipse(
                &mut canvas,
                cx + eye_dx + gaze,
                eye_y,
                eye_r * 0.6,
                eye_r * 0.85,
                [40, 62, 108, 255],
            );
        }
        if state == AvatarState::Error {
            stroke_rect(
                &mut canvas,
                1,
                1,
                width.saturating_sub(2),
                height.saturating_sub(2),
                [248, 81, 73, 190],
            );
        }
        Ok(canvas)
    }
}

/// Avatar renderer that delegates to a pluggable Live2D backend slot.
pub struct Live2dSlotRenderer {
    backend: Box<dyn Live2dBackend>,
    state: AvatarState,
    elapsed_ms: u64,
    target_width: u32,
    target_height: u32,
    cubism_version: u8,
    physics_enabled: bool,
}

impl std::fmt::Debug for Live2dSlotRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live2dSlotRenderer")
            .field("backend", &self.backend.backend_name())
            .field("state", &self.state)
            .field("cubism_version", &self.cubism_version)
            .field("physics_enabled", &self.physics_enabled)
            .finish()
    }
}

impl Default for Live2dSlotRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Live2dSlotRenderer {
    pub fn new() -> Self {
        Self::with_backend(Box::new(SoftwareLive2dBackend::new()))
    }

    pub fn with_backend(backend: Box<dyn Live2dBackend>) -> Self {
        Self {
            backend,
            state: AvatarState::Idle,
            elapsed_ms: 0,
            target_width: 128,
            target_height: 128,
            cubism_version: 4,
            physics_enabled: false,
        }
    }

    pub fn set_backend(&mut self, backend: Box<dyn Live2dBackend>) {
        self.backend = backend;
    }

    pub fn backend_name(&self) -> &str {
        self.backend.backend_name()
    }

    pub fn state(&self) -> AvatarState {
        self.state
    }

    pub fn cubism_version(&self) -> u8 {
        self.cubism_version
    }

    pub fn physics_enabled(&self) -> bool {
        self.physics_enabled
    }
}

impl AvatarRenderer for Live2dSlotRenderer {
    fn supported_format(&self) -> &str {
        "live2d"
    }

    fn load(&mut self, manifest: &AvatarManifest, asset_root: &Path) -> CoreResult<()> {
        validate_manifest_for(manifest, self.supported_format())?;
        let (model_json_path, cubism_version, physics_enabled) = match &manifest.format {
            AvatarFormat::Live2d {
                model_json_path,
                cubism_version,
                physics_enabled,
            } => (model_json_path, *cubism_version, *physics_enabled),
            _ => {
                return Err(CoreError::Validation(
                    "Live2dSlotRenderer requires live2d format".into(),
                ))
            }
        };
        let path = resolve_asset_path(asset_root, model_json_path)?;
        if !path.is_file() {
            return Err(CoreError::NotFound(format!(
                "live2d model descriptor not found: {}",
                path.display()
            )));
        }
        self.backend.load(&path, cubism_version, physics_enabled)?;
        self.cubism_version = cubism_version;
        self.physics_enabled = physics_enabled;
        self.state = AvatarState::Idle;
        self.elapsed_ms = 0;
        self.target_width = manifest.hit_box.width.max(1);
        self.target_height = manifest.hit_box.height.max(1);
        Ok(())
    }

    fn set_state(&mut self, state: AvatarState) -> CoreResult<()> {
        self.state = state;
        self.elapsed_ms = 0;
        Ok(())
    }

    fn next_frame(&mut self, delta_ms: u32) -> CoreResult<AvatarFrame> {
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms as u64);
        let image = self.backend.render(
            self.state,
            self.elapsed_ms,
            self.target_width,
            self.target_height,
        )?;
        Ok(AvatarFrame {
            width: image.width,
            height: image.height,
            rgba_pixels: image.pixels,
            duration_ms: 83,
        })
    }
}
