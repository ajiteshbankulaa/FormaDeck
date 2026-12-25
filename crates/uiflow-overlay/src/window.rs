//! Configuration for the transparent `winit` companion window.

use uiflow_core::{CompanionAnchor, CoreError, CoreResult};
use winit::dpi::LogicalSize;
use winit::window::WindowLevel;

/// Configuration for the transparent `winit` companion window.
#[derive(Debug, Clone)]
pub struct OverlayWindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub always_on_top: bool,
    pub click_through: bool,
    /// Screen anchoring used for DPI-aware placement.
    pub anchor: CompanionAnchor,
    /// Logical margin from the screen/work-area edge.
    pub margin_logical: i32,
    /// Window opacity in `[0.0, 1.0]` applied via native layered-window alpha.
    pub opacity: f64,
    /// Companion scale from the theme config (0.25..=4.0).
    pub scale: f64,
}

impl Default for OverlayWindowConfig {
    fn default() -> Self {
        Self {
            title: "FormaDeck Companion".into(),
            width: 160,
            height: 160,
            always_on_top: true,
            click_through: true,
            anchor: CompanionAnchor::BottomRight,
            margin_logical: 16,
            opacity: 0.95,
            scale: 1.0,
        }
    }
}

impl OverlayWindowConfig {
    pub fn with_size(mut self, width: u32, height: u32) -> Self {
        self.width = width.max(1);
        self.height = height.max(1);
        self
    }

    pub fn with_anchor(mut self, anchor: CompanionAnchor, margin_logical: i32) -> Self {
        self.anchor = anchor;
        self.margin_logical = margin_logical.max(0);
        self
    }

    pub fn with_click_through(mut self, click_through: bool) -> Self {
        self.click_through = click_through;
        self
    }

    pub fn with_always_on_top(mut self, always_on_top: bool) -> Self {
        self.always_on_top = always_on_top;
        self
    }

    pub fn with_opacity(mut self, opacity: f64) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    pub fn logical_size(&self) -> LogicalSize<u32> {
        LogicalSize::new(self.width.max(1), self.height.max(1))
    }

    pub fn window_level(&self) -> WindowLevel {
        if self.always_on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        }
    }

    pub fn validate(&self) -> CoreResult<()> {
        if self.width == 0 || self.height == 0 {
            return Err(CoreError::Validation(
                "overlay window dimensions must be > 0".into(),
            ));
        }
        if self.width > 4096 || self.height > 4096 {
            return Err(CoreError::Validation(
                "overlay window dimensions exceed 4096".into(),
            ));
        }
        if !(0.0..=1.0).contains(&self.opacity) {
            return Err(CoreError::Validation(
                "overlay opacity must be in [0.0, 1.0]".into(),
            ));
        }
        if !(0.25..=4.0).contains(&self.scale) {
            return Err(CoreError::Validation(
                "overlay scale must be in [0.25, 4.0]".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_click_through_overlay() {
        let config = OverlayWindowConfig::default();
        assert!(config.click_through);
        assert!(config.always_on_top);
        assert!(config.validate().is_ok());
        assert_eq!(config.logical_size().width, 160);
    }

    #[test]
    fn invalid_configs_are_rejected() {
        let zero_width = OverlayWindowConfig {
            width: 0,
            ..Default::default()
        };
        assert!(zero_width.validate().is_err());
        let bad_opacity = OverlayWindowConfig {
            opacity: 1.5,
            ..Default::default()
        };
        assert!(bad_opacity.validate().is_err());
        let bad_scale = OverlayWindowConfig {
            scale: 0.1,
            ..Default::default()
        };
        assert!(bad_scale.validate().is_err());
    }
}
