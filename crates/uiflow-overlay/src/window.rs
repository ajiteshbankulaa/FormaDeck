/// Configuration for the transparent `winit` companion window.
#[derive(Debug, Clone)]
pub struct OverlayWindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub always_on_top: bool,
    pub click_through: bool,
}

impl Default for OverlayWindowConfig {
    fn default() -> Self {
        Self {
            title: "FormaDeck Companion".into(),
            width: 160,
            height: 160,
            always_on_top: true,
            click_through: false,
        }
    }
}
