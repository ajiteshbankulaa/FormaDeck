use std::path::Path;

use uiflow_core::{AvatarFrame, AvatarManifest, AvatarRenderer, AvatarState, CoreResult};

use crate::renderers::{RendererDispatch, RendererKind};

/// Software RGBA renderer (`softbuffer`-compatible) routing every Avatar
/// Model Hub format through the modular [`crate::renderers`] dispatch.
#[derive(Debug, Default)]
pub struct SoftwareAvatarRenderer {
    dispatch: RendererDispatch,
}

impl SoftwareAvatarRenderer {
    pub fn new() -> Self {
        Self {
            dispatch: RendererDispatch::new(),
        }
    }

    /// Load a manifest and return which modular renderer was selected.
    pub fn load_manifest(
        &mut self,
        manifest: &AvatarManifest,
        asset_root: &Path,
    ) -> CoreResult<RendererKind> {
        self.dispatch.load_manifest(manifest, asset_root)
    }

    pub fn renderer_kind(&self) -> Option<RendererKind> {
        self.dispatch.kind()
    }
}

impl AvatarRenderer for SoftwareAvatarRenderer {
    fn supported_format(&self) -> &str {
        self.dispatch.supported_format()
    }

    fn load(&mut self, manifest: &AvatarManifest, asset_root: &Path) -> CoreResult<()> {
        self.dispatch.load(manifest, asset_root)
    }

    fn set_state(&mut self, state: AvatarState) -> CoreResult<()> {
        self.dispatch.set_state(state)
    }

    fn next_frame(&mut self, delta_ms: u32) -> CoreResult<AvatarFrame> {
        self.dispatch.next_frame(delta_ms)
    }
}
