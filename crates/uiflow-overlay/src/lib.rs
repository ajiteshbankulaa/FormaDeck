//! FormaDeck Overlay (`uiflow-overlay`) — owned by Agent F in Wave 1.
//!
//! Renders desktop companion avatars via `winit` + `softbuffer` with
//! click-through hit-testing and event-reactive animation states.

pub mod companion;
pub mod renderer;
pub mod window;

pub use companion::CompanionController;
pub use renderer::SoftwareAvatarRenderer;
pub use window::OverlayWindowConfig;
