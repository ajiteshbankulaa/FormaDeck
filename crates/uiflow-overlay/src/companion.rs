//! Companion controller: renderer dispatch, escalation interaction, and
//! zero-idle frame scheduling.

use std::path::Path;
use std::time::{Duration, Instant};

use uiflow_core::{
    AvatarFormat, AvatarManifest, AvatarRenderer, AvatarState, CompanionConfig, CoreError,
    CoreResult, EscalationRequest,
};
use winit::event_loop::ControlFlow;

use crate::escalation::{
    EscalationAction, EscalationCard, EscalationCardLayout, EscalationResolution, HitTarget,
    InteractionMode,
};
use crate::power::{CodingWindowTracker, PowerManager};
use crate::renderers::image_io::RgbaImage;
use crate::renderers::{RendererDispatch, RendererKind};

/// Composited RGBA frame returned by [`CompanionController`].
#[derive(Debug, Clone)]
pub struct OverlayFrame {
    pub width: u32,
    pub height: u32,
    pub rgba_pixels: Vec<u8>,
    pub duration_ms: u32,
    pub active_card: Option<EscalationCardLayout>,
}

impl OverlayFrame {
    pub fn into_avatar_frame(self) -> uiflow_core::AvatarFrame {
        uiflow_core::AvatarFrame {
            width: self.width,
            height: self.height,
            rgba_pixels: self.rgba_pixels,
            duration_ms: self.duration_ms,
        }
    }
}

/// Headless overlay controller shared by the winit runtime, Wave 2 app/CLI,
/// and unit tests.
#[derive(Debug)]
pub struct CompanionController {
    pub config: Option<CompanionConfig>,
    pub state: AvatarState,
    renderer: RendererDispatch,
    power: PowerManager,
    escalation: Option<EscalationCard>,
    viewport: (u32, u32),
    avatar_size: (u32, u32),
}

impl Default for CompanionController {
    fn default() -> Self {
        Self::new()
    }
}

impl CompanionController {
    pub fn new() -> Self {
        Self {
            config: None,
            state: AvatarState::Idle,
            renderer: RendererDispatch::new(),
            power: PowerManager::new(16),
            escalation: None,
            viewport: (160, 160),
            avatar_size: (0, 0),
        }
    }

    pub fn with_config(mut self, config: CompanionConfig) -> Self {
        self.config = Some(config);
        self
    }

    pub fn with_viewport(mut self, width: u32, height: u32) -> Self {
        self.set_viewport(width, height);
        self
    }

    pub fn set_config(&mut self, config: CompanionConfig) {
        self.config = Some(config);
    }

    pub fn config(&self) -> Option<&CompanionConfig> {
        self.config.as_ref()
    }

    pub fn set_viewport(&mut self, width: u32, height: u32) {
        self.viewport = (width.max(1), height.max(1));
        if let Some(card) = self.escalation.as_mut() {
            card.relayout(self.viewport.0, self.viewport.1);
        }
    }

    pub fn viewport(&self) -> (u32, u32) {
        self.viewport
    }

    pub fn renderer_kind(&self) -> Option<RendererKind> {
        self.renderer.kind()
    }

    /// Load an avatar manifest through the modular renderer dispatch.
    pub fn load_avatar(
        &mut self,
        manifest: &AvatarManifest,
        asset_root: &Path,
    ) -> CoreResult<RendererKind> {
        let kind = self.renderer.load_manifest(manifest, asset_root)?;
        self.avatar_size = (
            manifest.hit_box.width.max(1),
            manifest.hit_box.height.max(1),
        );
        if self.state != AvatarState::Idle {
            // Apply the current state to the freshly loaded renderer.
            self.renderer.set_state(self.state)?;
        }
        Ok(kind)
    }

    /// Convenience loader that parses a serialized `AvatarManifest`.
    pub fn load_avatar_json(
        &mut self,
        manifest_json: &str,
        asset_root: &Path,
    ) -> CoreResult<RendererKind> {
        let manifest: AvatarManifest = parse_avatar_manifest_json(manifest_json)?;
        self.load_avatar(&manifest, asset_root)
    }

    pub fn set_state(&mut self, state: AvatarState) -> CoreResult<()> {
        self.state = state;
        self.power.request_immediate_frame();
        if self.renderer.is_loaded() {
            self.renderer.set_state(state)?;
        }
        Ok(())
    }

    pub fn state(&self) -> AvatarState {
        self.state
    }

    /// Manifest format name currently rendered ("dispatch" before load).
    pub fn active_format(&self) -> &str {
        self.renderer.supported_format()
    }

    /// Suspend or resume all frame timers. While suspended, [`Self::render_next`]
    /// produces no frames and [`Self::control_flow`] returns `ControlFlow::Wait`.
    pub fn set_suspended(&mut self, suspended: bool) -> bool {
        self.power.set_suspended(suspended)
    }

    pub fn is_suspended(&self) -> bool {
        self.power.is_suspended()
    }

    pub fn apply_workspace_tracker(&mut self, tracker: &CodingWindowTracker) -> bool {
        self.power.apply_workspace_tracker(tracker)
    }

    pub fn power(&self) -> &PowerManager {
        &self.power
    }

    pub fn power_mut(&mut self) -> &mut PowerManager {
        &mut self.power
    }

    pub fn control_flow(&self, now: Instant) -> ControlFlow {
        self.power.control_flow(now)
    }

    pub fn should_render(&self, now: Instant) -> bool {
        self.power.should_render(now)
    }

    /// Record that a frame with `frame_duration_ms` was just presented.
    pub fn record_frame(&mut self, now: Instant, frame_duration_ms: u32) {
        self.power
            .record_frame(now, Duration::from_millis(frame_duration_ms.max(1) as u64));
    }

    /// Show a HOOTL escalation card and immediately enable card-only hit-testing.
    pub fn show_escalation(&mut self, request: EscalationRequest) -> EscalationCardLayout {
        let card = EscalationCard::new(request, self.viewport.0, self.viewport.1);
        let layout = card.layout();
        self.escalation = Some(card);
        layout
    }

    pub fn active_escalation(&self) -> Option<&EscalationCard> {
        self.escalation.as_ref()
    }

    pub fn active_escalation_layout(&self) -> Option<EscalationCardLayout> {
        self.escalation.as_ref().map(EscalationCard::layout)
    }

    /// Current window interaction mode. Full click-through unless a card is active.
    pub fn interaction_mode(&self) -> InteractionMode {
        match self.escalation.as_ref() {
            Some(card) if card.is_active() => card.interaction_mode(),
            _ => InteractionMode::ClickThrough,
        }
    }

    pub fn is_click_through(&self) -> bool {
        matches!(self.interaction_mode(), InteractionMode::ClickThrough)
    }

    /// Hit-test a pointer against the active escalation card. Always `None`
    /// when no card is active or outside the card rect.
    pub fn hit_test(&self, x: i32, y: i32) -> Option<HitTarget> {
        self.escalation
            .as_ref()
            .and_then(|card| card.hit_test(x, y))
    }

    /// Resolve the active escalation card and immediately drop it so the
    /// overlay returns to full click-through.
    pub fn resolve_escalation(
        &mut self,
        action: EscalationAction,
        responder: impl Into<String>,
        note: Option<String>,
        responded_at_rfc3339: impl Into<String>,
    ) -> Option<EscalationResolution> {
        let resolution = self
            .escalation
            .as_mut()
            .and_then(|card| card.resolve(action, responder, note, responded_at_rfc3339));
        if resolution.is_some() {
            self.escalation = None;
        }
        resolution
    }

    /// Handle a mouse click at client coordinates. Only Approve/Reject button
    /// hits resolve the card; clicks anywhere else are ignored/pass-through.
    pub fn resolve_click(
        &mut self,
        x: i32,
        y: i32,
        responded_at_rfc3339: impl Into<String>,
    ) -> Option<EscalationResolution> {
        let action = match self.hit_test(x, y)? {
            HitTarget::Approve => EscalationAction::Approve,
            HitTarget::Reject => EscalationAction::Reject,
            HitTarget::CardBody => return None,
        };
        self.resolve_escalation(action, "formadeck-overlay-user", None, responded_at_rfc3339)
    }

    pub fn dismiss_escalation(
        &mut self,
        responded_at_rfc3339: impl Into<String>,
    ) -> Option<EscalationResolution> {
        let resolution = self
            .escalation
            .as_mut()
            .and_then(|card| card.dismiss(responded_at_rfc3339));
        if resolution.is_some() {
            self.escalation = None;
        }
        resolution
    }

    /// Advance escalation timeout handling. On timeout the card auto-rejects
    /// and the overlay returns to full click-through.
    pub fn tick_escalation(
        &mut self,
        delta_ms: u32,
        now_rfc3339: &str,
    ) -> Option<EscalationResolution> {
        let resolution = self
            .escalation
            .as_mut()
            .and_then(|card| card.tick(delta_ms, now_rfc3339));
        if resolution.is_some() {
            self.escalation = None;
        }
        resolution
    }

    /// Produce the next composited frame. Returns `Ok(None)` with zero work
    /// while suspended (Zero-Idle Power Mode).
    pub fn render_next(&mut self, delta_ms: u32) -> CoreResult<Option<OverlayFrame>> {
        if self.power.is_suspended() {
            return Ok(None);
        }
        self.compose_frame(delta_ms).map(Some)
    }

    /// Render one event-driven frame even while suspended (no timer scheduled).
    pub fn render_once(&mut self, delta_ms: u32) -> CoreResult<OverlayFrame> {
        self.compose_frame(delta_ms)
    }

    fn compose_frame(&mut self, delta_ms: u32) -> CoreResult<OverlayFrame> {
        let avatar = if self.renderer.is_loaded() {
            self.renderer.next_frame(delta_ms)?
        } else {
            let blank = RgbaImage::new(self.viewport.0, self.viewport.1);
            uiflow_core::AvatarFrame {
                width: blank.width,
                height: blank.height,
                rgba_pixels: blank.pixels,
                duration_ms: 100,
            }
        };

        let opacity = self
            .config
            .as_ref()
            .map(|cfg| cfg.opacity.clamp(0.0, 1.0))
            .unwrap_or(1.0);
        let mut avatar_image = RgbaImage::from_pixels(
            avatar.width.max(1),
            avatar.height.max(1),
            avatar.rgba_pixels,
        )?;
        if opacity < 1.0 {
            for pixel in avatar_image.pixels.as_chunks_mut::<4>().0 {
                pixel[3] = (pixel[3] as f64 * opacity).round() as u8;
            }
        }

        let (vw, vh) = self.viewport;
        let mut canvas = RgbaImage::new(vw, vh);
        let dx = ((vw as i64 - avatar_image.width as i64) / 2) as i32;
        let dy = (vh as i64 - avatar_image.height as i64) as i32;
        canvas.blit(&avatar_image, dx, dy);

        let active_card = self.escalation.as_ref().map(|card| {
            card.draw(&mut canvas);
            card.layout()
        });

        Ok(OverlayFrame {
            width: canvas.width,
            height: canvas.height,
            rgba_pixels: canvas.pixels,
            duration_ms: avatar.duration_ms.max(1),
            active_card,
        })
    }
}

/// Parse a serialized `AvatarManifest` without adding a direct `serde_json`
/// dependency. Mirrors the frozen `avatar.v1.json` contract.
pub fn parse_avatar_manifest_json(manifest_json: &str) -> CoreResult<AvatarManifest> {
    use crate::renderers::json::{parse_json, JsonValue};

    let root = parse_json(manifest_json)?;
    let schema_version = root
        .get("schema_version")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| CoreError::Validation("manifest missing schema_version".into()))?
        .to_string();
    let id = root
        .get("id")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| CoreError::Validation("manifest missing id".into()))?
        .to_string();
    let name = root
        .get("name")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| CoreError::Validation("manifest missing name".into()))?
        .to_string();
    let author = root
        .get("author")
        .and_then(JsonValue::as_str)
        .unwrap_or("unknown")
        .to_string();
    let version = root
        .get("version")
        .and_then(JsonValue::as_str)
        .unwrap_or("1.0.0")
        .to_string();
    let license = root
        .get("license")
        .and_then(JsonValue::as_str)
        .unwrap_or("unknown")
        .to_string();
    let format_value = root
        .get("format")
        .ok_or_else(|| CoreError::Validation("manifest missing format".into()))?;
    let format_type = format_value
        .get("type")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| CoreError::Validation("manifest format missing type".into()))?;
    let str_field = |key: &str| -> CoreResult<String> {
        format_value
            .get(key)
            .and_then(JsonValue::as_str)
            .map(ToString::to_string)
            .ok_or_else(|| CoreError::Validation(format!("manifest format missing {key}")))
    };
    let num_field = |key: &str| -> CoreResult<f64> {
        format_value
            .get(key)
            .and_then(JsonValue::as_f64)
            .ok_or_else(|| CoreError::Validation(format!("manifest format missing {key}")))
    };
    let bool_field = |key: &str, default: bool| -> bool {
        format_value
            .get(key)
            .and_then(JsonValue::as_bool)
            .unwrap_or(default)
    };
    let format = match format_type {
        "sprite_sheet_8x9" => AvatarFormat::SpriteSheet8x9 {
            sheet_path: str_field("sheet_path")?,
            columns: num_field("columns")? as u8,
            rows: num_field("rows")? as u8,
            frame_width: num_field("frame_width")? as u32,
            frame_height: num_field("frame_height")? as u32,
            fps: num_field("fps")? as u8,
        },
        "clawd_theme" => AvatarFormat::ClawdTheme {
            manifest_path: str_field("manifest_path")?,
            palette_variant: str_field("palette_variant")?,
        },
        "animated_frames" => {
            let container = match str_field("container")?.as_str() {
                "webp" => uiflow_core::AnimatedContainer::Webp,
                "apng" => uiflow_core::AnimatedContainer::Apng,
                other => {
                    return Err(CoreError::Validation(format!(
                        "unknown animated container {other}"
                    )))
                }
            };
            let loop_mode = match str_field("loop_mode")?.as_str() {
                "loop" => uiflow_core::LoopMode::Loop,
                "once" => uiflow_core::LoopMode::Once,
                "ping_pong" => uiflow_core::LoopMode::PingPong,
                other => return Err(CoreError::Validation(format!("unknown loop_mode {other}"))),
            };
            AvatarFormat::AnimatedFrames {
                container,
                asset_path: str_field("asset_path")?,
                fps: num_field("fps")? as u8,
                loop_mode,
            }
        }
        "vector_lottie" => {
            let hint = match str_field("renderer_hint")?.as_str() {
                "svg" => uiflow_core::LottieRendererHint::Svg,
                "canvas" => uiflow_core::LottieRendererHint::Canvas,
                "skia" => uiflow_core::LottieRendererHint::Skia,
                other => {
                    return Err(CoreError::Validation(format!(
                        "unknown lottie renderer_hint {other}"
                    )))
                }
            };
            AvatarFormat::VectorLottie {
                lottie_path: str_field("lottie_path")?,
                renderer_hint: hint,
            }
        }
        "vrm_3d" => {
            let spec = match str_field("spec_version")?.as_str() {
                "0.x" => uiflow_core::VrmSpecVersion::V0x,
                "1.0" => uiflow_core::VrmSpecVersion::V1_0,
                other => {
                    return Err(CoreError::Validation(format!(
                        "unknown vrm spec_version {other}"
                    )))
                }
            };
            AvatarFormat::Vrm3d {
                vrm_path: str_field("vrm_path")?,
                spec_version: spec,
                spring_bones: bool_field("spring_bones", false),
            }
        }
        "live2d" => AvatarFormat::Live2d {
            model_json_path: str_field("model_json_path")?,
            cubism_version: num_field("cubism_version")? as u8,
            physics_enabled: bool_field("physics_enabled", false),
        },
        other => {
            return Err(CoreError::Validation(format!(
                "unknown avatar format type {other}"
            )))
        }
    };
    let states = root
        .get("states")
        .and_then(JsonValue::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(JsonValue::as_str)
                .filter_map(|name| match name {
                    "idle" => Some(AvatarState::Idle),
                    "thinking" => Some(AvatarState::Thinking),
                    "working" => Some(AvatarState::Working),
                    "success" => Some(AvatarState::Success),
                    "warning" => Some(AvatarState::Warning),
                    "error" => Some(AvatarState::Error),
                    "waiting_approval" => Some(AvatarState::WaitingApproval),
                    "sleeping" => Some(AvatarState::Sleeping),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let hit_box_value = root
        .get("hit_box")
        .ok_or_else(|| CoreError::Validation("manifest missing hit_box".into()))?;
    let hit_box = uiflow_core::HitBox {
        width: hit_box_value
            .get("width")
            .and_then(JsonValue::as_f64)
            .unwrap_or(0.0) as u32,
        height: hit_box_value
            .get("height")
            .and_then(JsonValue::as_f64)
            .unwrap_or(0.0) as u32,
        anchor_x: hit_box_value
            .get("anchor_x")
            .and_then(JsonValue::as_f64)
            .unwrap_or(0.0),
        anchor_y: hit_box_value
            .get("anchor_y")
            .and_then(JsonValue::as_f64)
            .unwrap_or(0.0),
    };
    let integrity_value = root
        .get("integrity")
        .ok_or_else(|| CoreError::Validation("manifest missing integrity".into()))?;
    let integrity = uiflow_core::AssetIntegrity {
        sha256: integrity_value
            .get("sha256")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .to_string(),
        signature_ed25519: integrity_value
            .get("signature_ed25519")
            .and_then(JsonValue::as_str)
            .map(ToString::to_string),
    };
    let manifest = AvatarManifest {
        schema_version,
        id,
        name,
        author,
        version,
        license,
        format,
        states,
        hit_box,
        integrity,
    };
    manifest.validate()?;
    Ok(manifest)
}
