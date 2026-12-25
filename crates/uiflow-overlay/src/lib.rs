//! FormaDeck Overlay (`uiflow-overlay`) — owned by Agent F in Wave 1.
//!
//! Renders desktop companion avatars via `winit` + `softbuffer` with
//! cross-OS transparent click-through windowing, an interactive HOOTL
//! escalation card, and zero-idle power management.

pub mod app;
pub mod companion;
pub mod escalation;
pub mod platform;
pub mod power;
pub mod renderer;
pub mod renderers;
pub mod window;

#[cfg(test)]
mod tests;

pub use app::{
    format_unix_rfc3339, rgba_to_softbuffer, run_overlay, utc_now_rfc3339, OverlayCommand,
    OverlayHandle, OverlayRuntime,
};
pub use companion::{parse_avatar_manifest_json, CompanionController, OverlayFrame};
pub use escalation::{
    EscalationAction, EscalationCard, EscalationCardLayout, EscalationOutcome,
    EscalationResolution, HitTarget, InteractionMode, WidgetRect,
};
pub use platform::{
    anchor_window, apply_initial_attributes, apply_interaction_mode, compute_anchor_position,
    set_click_through, set_interactive_region, PhysicalRect,
};
pub use power::{CodingWindowTracker, PowerManager, WindowActivity};
pub use renderer::SoftwareAvatarRenderer;
pub use renderers::animated_frames::{AnimatedFramesRenderer, WebpFrameDecoder};
pub use renderers::live2d_slot::{Live2dBackend, Live2dSlotRenderer, SoftwareLive2dBackend};
pub use renderers::sprite_2d::{ClawdRenderer, PetdexSpriteRenderer};
pub use renderers::vector_lottie::VectorLottieRenderer;
pub use renderers::vrm_wgpu::{SoftwareVrmBackend, VrmFrameBackend, VrmScene, VrmWgpuRenderer};
pub use renderers::{renderer_kind_for_format, RendererDispatch, RendererKind};
pub use window::OverlayWindowConfig;
