use std::path::Path;

use uiflow_core::{AvatarFrame, AvatarManifest, AvatarRenderer, AvatarState, CoreResult};

/// Stub software RGBA renderer (`softbuffer`) to be expanded by Agent F (`wave1/agent-f-overlay`).
#[derive(Debug)]
pub struct SoftwareAvatarRenderer {
    state: AvatarState,
    width: u32,
    height: u32,
}

impl Default for SoftwareAvatarRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftwareAvatarRenderer {
    pub fn new() -> Self {
        Self {
            state: AvatarState::Idle,
            width: 1,
            height: 1,
        }
    }
}

impl AvatarRenderer for SoftwareAvatarRenderer {
    fn supported_format(&self) -> &str {
        "sprite_sheet_8x9"
    }

    fn load(&mut self, manifest: &AvatarManifest, _asset_root: &Path) -> CoreResult<()> {
        self.width = manifest.hit_box.width.max(1);
        self.height = manifest.hit_box.height.max(1);
        Ok(())
    }

    fn set_state(&mut self, state: AvatarState) -> CoreResult<()> {
        self.state = state;
        Ok(())
    }

    fn next_frame(&mut self, delta_ms: u32) -> CoreResult<AvatarFrame> {
        let len = (self.width as usize) * (self.height as usize) * 4;
        let _ = self.state;
        Ok(AvatarFrame {
            width: self.width,
            height: self.height,
            rgba_pixels: vec![0u8; len],
            duration_ms: delta_ms.max(16),
        })
    }
}
