//! Modular avatar renderer dispatch.
//!
//! Every Avatar Model Hub format maps to a dedicated module behind the frozen
//! [`AvatarRenderer`] trait.

pub mod animated_frames;
pub mod image_io;
pub mod json;
pub mod live2d_slot;
pub mod raster;
pub mod sprite_2d;
pub mod vector_lottie;
pub mod vrm_wgpu;

use std::path::Path;

use uiflow_core::{
    AvatarFormat, AvatarFrame, AvatarManifest, AvatarRenderer, AvatarState, CoreError, CoreResult,
};

use self::animated_frames::AnimatedFramesRenderer;
use self::live2d_slot::Live2dSlotRenderer;
use self::sprite_2d::{ClawdRenderer, PetdexSpriteRenderer};
use self::vector_lottie::VectorLottieRenderer;
use self::vrm_wgpu::VrmWgpuRenderer;

/// Identifier for the renderer module selected by a manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RendererKind {
    Sprite2d,
    Clawd,
    AnimatedFrames,
    VectorLottie,
    VrmWgpu,
    Live2d,
}

impl RendererKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Sprite2d => "sprite_2d",
            Self::Clawd => "sprite_2d/clawd",
            Self::AnimatedFrames => "animated_frames",
            Self::VectorLottie => "vector_lottie",
            Self::VrmWgpu => "vrm_wgpu",
            Self::Live2d => "live2d_slot",
        }
    }
}

pub fn renderer_kind_for_format(format: &AvatarFormat) -> RendererKind {
    match format {
        AvatarFormat::SpriteSheet8x9 { .. } => RendererKind::Sprite2d,
        AvatarFormat::ClawdTheme { .. } => RendererKind::Clawd,
        AvatarFormat::AnimatedFrames { .. } => RendererKind::AnimatedFrames,
        AvatarFormat::VectorLottie { .. } => RendererKind::VectorLottie,
        AvatarFormat::Vrm3d { .. } => RendererKind::VrmWgpu,
        AvatarFormat::Live2d { .. } => RendererKind::Live2d,
    }
}

/// Format-dispatching renderer implementing [`AvatarRenderer`].
pub struct RendererDispatch {
    inner: Option<Box<dyn AvatarRenderer>>,
    kind: Option<RendererKind>,
}

impl std::fmt::Debug for RendererDispatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RendererDispatch")
            .field("kind", &self.kind)
            .field("loaded", &self.inner.is_some())
            .finish()
    }
}

impl Default for RendererDispatch {
    fn default() -> Self {
        Self::new()
    }
}

impl RendererDispatch {
    pub fn new() -> Self {
        Self {
            inner: None,
            kind: None,
        }
    }

    /// Construct the concrete renderer for `manifest.format` and load it.
    pub fn load_manifest(
        &mut self,
        manifest: &AvatarManifest,
        asset_root: &Path,
    ) -> CoreResult<RendererKind> {
        manifest.validate()?;
        let kind = renderer_kind_for_format(&manifest.format);
        let mut renderer: Box<dyn AvatarRenderer> = match kind {
            RendererKind::Sprite2d => Box::new(PetdexSpriteRenderer::new()),
            RendererKind::Clawd => Box::new(ClawdRenderer::new()),
            RendererKind::AnimatedFrames => Box::new(AnimatedFramesRenderer::new()),
            RendererKind::VectorLottie => Box::new(VectorLottieRenderer::new()),
            RendererKind::VrmWgpu => Box::new(VrmWgpuRenderer::new()),
            RendererKind::Live2d => Box::new(Live2dSlotRenderer::new()),
        };
        renderer.load(manifest, asset_root)?;
        self.inner = Some(renderer);
        self.kind = Some(kind);
        Ok(kind)
    }

    pub fn kind(&self) -> Option<RendererKind> {
        self.kind
    }

    pub fn is_loaded(&self) -> bool {
        self.inner.is_some()
    }

    fn loaded_mut(&mut self) -> CoreResult<&mut dyn AvatarRenderer> {
        match self.inner.as_deref_mut() {
            Some(renderer) => Ok(renderer),
            None => Err(CoreError::Internal(
                "no avatar renderer has been loaded".into(),
            )),
        }
    }
}

impl AvatarRenderer for RendererDispatch {
    fn supported_format(&self) -> &str {
        match self.inner.as_deref() {
            Some(renderer) => renderer.supported_format(),
            None => "dispatch",
        }
    }

    fn load(&mut self, manifest: &AvatarManifest, asset_root: &Path) -> CoreResult<()> {
        self.load_manifest(manifest, asset_root).map(|_| ())
    }

    fn set_state(&mut self, state: AvatarState) -> CoreResult<()> {
        self.loaded_mut()?.set_state(state)
    }

    fn next_frame(&mut self, delta_ms: u32) -> CoreResult<AvatarFrame> {
        self.loaded_mut()?.next_frame(delta_ms)
    }
}
