//! 3D VRM/glTF renderer module.
//!
//! The overlay crate renders through [`VrmFrameBackend`] so a real `wgpu`
//! pipeline (enabled via the `vrm-wgpu` feature) can replace the built-in
//! software projection without changing the `AvatarRenderer` surface.

use std::path::Path;

use uiflow_core::{
    AvatarFormat, AvatarFrame, AvatarManifest, AvatarRenderer, AvatarState, CoreError, CoreResult,
    VrmSpecVersion,
};

use super::image_io::RgbaImage;
use super::json::parse_json;
use super::raster::{fill_ellipse, fill_rect, hsv_to_rgb, stroke_rect};
use super::sprite_2d::{resolve_asset_path, validate_manifest_for};

/// Parsed metadata for a VRM/glTF asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VrmScene {
    pub source_path: String,
    pub spec_version: String,
    pub spring_bones: bool,
    pub has_glb_header: bool,
    pub mesh_count: usize,
}

/// Pluggable frame backend for 3D avatars.
pub trait VrmFrameBackend: Send + Sync {
    fn backend_name(&self) -> &str;
    fn render(
        &mut self,
        scene: &VrmScene,
        state: AvatarState,
        time_ms: u64,
        width: u32,
        height: u32,
    ) -> CoreResult<RgbaImage>;
}

/// Built-in CPU projection backend used when no GPU backend is attached.
#[derive(Debug, Clone, Copy, Default)]
pub struct SoftwareVrmBackend;

impl SoftwareVrmBackend {
    pub fn new() -> Self {
        Self
    }
}

impl VrmFrameBackend for SoftwareVrmBackend {
    fn backend_name(&self) -> &str {
        "software-vrm"
    }

    fn render(
        &mut self,
        scene: &VrmScene,
        state: AvatarState,
        time_ms: u64,
        width: u32,
        height: u32,
    ) -> CoreResult<RgbaImage> {
        let width = width.max(1);
        let height = height.max(1);
        let mut canvas = RgbaImage::new(width, height);
        let phase = (time_ms as f64 / 1000.0) * std::f64::consts::TAU;
        let bob = phase.sin() * height as f64 * 0.015;
        let center_x = width as f64 / 2.0;
        let head_cy = height as f64 * 0.38 + bob;
        let head_r = width.min(height) as f64 * 0.22;

        let base_hue = match state {
            AvatarState::Idle | AvatarState::Sleeping => 205.0,
            AvatarState::Thinking => 270.0,
            AvatarState::Working => 185.0,
            AvatarState::Success => 135.0,
            AvatarState::Warning | AvatarState::WaitingApproval => 40.0,
            AvatarState::Error => 2.0,
        };
        let body_color = hsv_to_rgb(base_hue, 0.55, 0.9);
        let trim_color = hsv_to_rgb((base_hue + 35.0) % 360.0, 0.45, 1.0);
        let skin = [236, 204, 184, 255];
        let hair = hsv_to_rgb((base_hue + 180.0) % 360.0, 0.25, 0.28);

        // Simple projected torso and shoulders.
        fill_ellipse(
            &mut canvas,
            center_x,
            height as f64 * 0.82 + bob * 0.4,
            width as f64 * 0.24,
            height as f64 * 0.22,
            body_color,
        );
        fill_ellipse(
            &mut canvas,
            center_x,
            height as f64 * 0.72 + bob * 0.5,
            width as f64 * 0.12,
            height as f64 * 0.08,
            trim_color,
        );
        // Head + hair cap.
        fill_ellipse(&mut canvas, center_x, head_cy, head_r, head_r * 1.05, skin);
        fill_ellipse(
            &mut canvas,
            center_x,
            head_cy - head_r * 0.55,
            head_r * 1.05,
            head_r * 0.55,
            hair,
        );
        // Eyes.
        let eye_offset = head_r * 0.38;
        let eye_y = head_cy + head_r * 0.05;
        let eye_radius = (head_r * 0.12).max(1.0);
        match state {
            AvatarState::Sleeping => {
                let line_w = (head_r * 0.4).max(2.0) as u32;
                let line_h = (head_r * 0.08).max(1.0) as u32;
                fill_rect(
                    &mut canvas,
                    (center_x - eye_offset - line_w as f64 / 2.0) as i32,
                    eye_y as i32,
                    line_w,
                    line_h,
                    [30, 34, 44, 255],
                );
                fill_rect(
                    &mut canvas,
                    (center_x + eye_offset - line_w as f64 / 2.0) as i32,
                    eye_y as i32,
                    line_w,
                    line_h,
                    [30, 34, 44, 255],
                );
            }
            AvatarState::Error => {
                let arm = (eye_radius * 2.0).max(2.0) as u32;
                let arm_i = arm as i32;
                fill_rect(
                    &mut canvas,
                    (center_x - eye_offset) as i32 - arm_i,
                    eye_y as i32 - arm_i,
                    arm * 2,
                    arm,
                    [248, 81, 73, 255],
                );
                fill_rect(
                    &mut canvas,
                    (center_x + eye_offset) as i32 - arm_i,
                    eye_y as i32 - arm_i,
                    arm * 2,
                    arm,
                    [248, 81, 73, 255],
                );
            }
            _ => {
                fill_ellipse(
                    &mut canvas,
                    center_x - eye_offset,
                    eye_y,
                    eye_radius,
                    eye_radius * 1.2,
                    [255, 255, 255, 255],
                );
                fill_ellipse(
                    &mut canvas,
                    center_x + eye_offset,
                    eye_y,
                    eye_radius,
                    eye_radius * 1.2,
                    [255, 255, 255, 255],
                );
                fill_ellipse(
                    &mut canvas,
                    center_x - eye_offset,
                    eye_y + eye_radius * 0.2,
                    eye_radius * 0.55,
                    eye_radius * 0.75,
                    [28, 36, 54, 255],
                );
                fill_ellipse(
                    &mut canvas,
                    center_x + eye_offset,
                    eye_y + eye_radius * 0.2,
                    eye_radius * 0.55,
                    eye_radius * 0.75,
                    [28, 36, 54, 255],
                );
            }
        }
        // State accent ring / spring-bone hint.
        if matches!(
            state,
            AvatarState::Working | AvatarState::Thinking | AvatarState::WaitingApproval
        ) {
            let pulse = ((phase * 2.0).sin() * 0.5 + 0.5) * 0.15 + 0.15;
            stroke_rect(
                &mut canvas,
                1,
                1,
                width.saturating_sub(2),
                height.saturating_sub(2),
                [
                    trim_color[0],
                    trim_color[1],
                    trim_color[2],
                    (pulse * 255.0) as u8,
                ],
            );
        }
        if scene.spring_bones && matches!(state, AvatarState::Success) {
            let spark_size = (width / 16).max(2);
            fill_rect(
                &mut canvas,
                (width - spark_size * 2) as i32,
                spark_size as i32,
                spark_size,
                spark_size,
                [63, 185, 80, 255],
            );
        }
        Ok(canvas)
    }
}

/// Feature-gated wgpu pipeline descriptor slot.
#[cfg(feature = "vrm-wgpu")]
pub mod wgpu_slot {
    use super::*;

    pub const BACKEND_NAME: &str = "wgpu-slot";

    /// Describes the GPU pipeline a `wgpu` host should bind for VRM rendering.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct WgpuPipelineDescriptor {
        pub label: &'static str,
        pub srgb_format: &'static str,
        pub depth_format: &'static str,
        pub supports_spring_bones: bool,
    }

    impl Default for WgpuPipelineDescriptor {
        fn default() -> Self {
            Self {
                label: "formadeck-vrm-overlay",
                srgb_format: "bgra8unorm-srgb",
                depth_format: "depth24plus",
                supports_spring_bones: true,
            }
        }
    }

    /// GPU slot backend; uses the software projection until a wgpu device is bound.
    #[derive(Debug, Clone, Default)]
    pub struct WgpuSlotBackend {
        software: SoftwareVrmBackend,
        pub descriptor: WgpuPipelineDescriptor,
    }

    impl WgpuSlotBackend {
        pub fn new() -> Self {
            Self::default()
        }
    }

    impl VrmFrameBackend for WgpuSlotBackend {
        fn backend_name(&self) -> &str {
            BACKEND_NAME
        }

        fn render(
            &mut self,
            scene: &VrmScene,
            state: AvatarState,
            time_ms: u64,
            width: u32,
            height: u32,
        ) -> CoreResult<RgbaImage> {
            self.software.render(scene, state, time_ms, width, height)
        }
    }
}

/// Name of the default VRM backend for the active feature set.
pub fn default_vrm_backend_name() -> &'static str {
    #[cfg(feature = "vrm-wgpu")]
    {
        wgpu_slot::BACKEND_NAME
    }
    #[cfg(not(feature = "vrm-wgpu"))]
    {
        "software-vrm"
    }
}

fn default_backend() -> Box<dyn VrmFrameBackend> {
    #[cfg(feature = "vrm-wgpu")]
    {
        Box::new(wgpu_slot::WgpuSlotBackend::new())
    }
    #[cfg(not(feature = "vrm-wgpu"))]
    {
        Box::new(SoftwareVrmBackend::new())
    }
}

fn parse_glb_scene(bytes: &[u8]) -> (bool, usize) {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return (false, 0);
    }
    let json_length = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    if &bytes[16..20] != b"JSON" || 20 + json_length > bytes.len() {
        return (true, 0);
    }
    let text = match std::str::from_utf8(&bytes[20..20 + json_length]) {
        Ok(text) => text.trim_end_matches(['\0', ' ']),
        Err(_) => return (true, 0),
    };
    let mesh_count = parse_json(text)
        .ok()
        .and_then(|root| {
            root.get("meshes")
                .and_then(|v| v.as_array())
                .map(|items| items.len())
        })
        .unwrap_or(0);
    (true, mesh_count)
}

#[derive(Debug)]
pub struct VrmWgpuRenderer {
    scene: Option<VrmScene>,
    backend: Box<dyn VrmFrameBackend>,
    state: AvatarState,
    elapsed_ms: u64,
    target_width: u32,
    target_height: u32,
}

impl Default for VrmWgpuRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl VrmWgpuRenderer {
    pub fn new() -> Self {
        Self {
            scene: None,
            backend: default_backend(),
            state: AvatarState::Idle,
            elapsed_ms: 0,
            target_width: 128,
            target_height: 128,
        }
    }

    pub fn with_backend(backend: Box<dyn VrmFrameBackend>) -> Self {
        Self {
            scene: None,
            backend,
            state: AvatarState::Idle,
            elapsed_ms: 0,
            target_width: 128,
            target_height: 128,
        }
    }

    pub fn backend_name(&self) -> &str {
        self.backend.backend_name()
    }

    pub fn scene(&self) -> Option<&VrmScene> {
        self.scene.as_ref()
    }

    pub fn state(&self) -> AvatarState {
        self.state
    }
}

impl std::fmt::Debug for Box<dyn VrmFrameBackend> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.backend_name())
    }
}

impl AvatarRenderer for VrmWgpuRenderer {
    fn supported_format(&self) -> &str {
        "vrm_3d"
    }

    fn load(&mut self, manifest: &AvatarManifest, asset_root: &Path) -> CoreResult<()> {
        validate_manifest_for(manifest, self.supported_format())?;
        let (vrm_path, spec_version, spring_bones) = match &manifest.format {
            AvatarFormat::Vrm3d {
                vrm_path,
                spec_version,
                spring_bones,
            } => (
                vrm_path,
                match spec_version {
                    VrmSpecVersion::V0x => "0.x",
                    VrmSpecVersion::V1_0 => "1.0",
                },
                *spring_bones,
            ),
            _ => {
                return Err(CoreError::Validation(
                    "VrmWgpuRenderer requires vrm_3d format".into(),
                ))
            }
        };
        let path = resolve_asset_path(asset_root, vrm_path)?;
        let bytes = std::fs::read(&path).map_err(|err| {
            CoreError::Io(std::io::Error::new(
                err.kind(),
                format!("failed to read vrm asset {}: {err}", path.display()),
            ))
        })?;
        let (has_glb_header, mesh_count) = parse_glb_scene(&bytes);
        self.scene = Some(VrmScene {
            source_path: vrm_path.clone(),
            spec_version: spec_version.to_string(),
            spring_bones,
            has_glb_header,
            mesh_count,
        });
        self.state = AvatarState::Idle;
        self.elapsed_ms = 0;
        self.target_width = manifest.hit_box.width.max(1);
        self.target_height = manifest.hit_box.height.max(1);
        Ok(())
    }

    fn set_state(&mut self, state: AvatarState) -> CoreResult<()> {
        self.state = state;
        Ok(())
    }

    fn next_frame(&mut self, delta_ms: u32) -> CoreResult<AvatarFrame> {
        let scene = self
            .scene
            .clone()
            .ok_or_else(|| CoreError::Internal("vrm renderer is not loaded".into()))?;
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms as u64);
        let image = self.backend.render(
            &scene,
            self.state,
            self.elapsed_ms,
            self.target_width,
            self.target_height,
        )?;
        Ok(AvatarFrame {
            width: image.width,
            height: image.height,
            rgba_pixels: image.pixels,
            duration_ms: 33,
        })
    }
}
