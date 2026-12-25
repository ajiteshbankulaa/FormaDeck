//! Animated raster frames (APNG decoded natively; WebP container metadata with
//! pluggable VP8/VP8L frame codec and deterministic procedural fallback).

use std::path::Path;

use uiflow_core::{
    AnimatedContainer, AvatarFormat, AvatarFrame, AvatarManifest, AvatarRenderer, AvatarState,
    CoreError, CoreResult, LoopMode,
};

use super::image_io::{decode_apng, parse_webp, RgbaImage, WebpFrame};
use super::raster::{fill_ellipse, hsv_to_rgb};
use super::sprite_2d::{resolve_asset_path, validate_manifest_for};

/// Pluggable codec for a single WebP frame bitstream. Downstream crates can
/// inject an `image`/`libwebp` backed decoder without touching the overlay.
pub trait WebpFrameDecoder: Send + Sync {
    fn decode_frame(&self, data: &[u8], width: u32, height: u32) -> CoreResult<RgbaImage>;
}

#[derive(Debug)]
pub struct AnimatedFramesRenderer {
    frames: Vec<RgbaImage>,
    delays_ms: Vec<u32>,
    loop_mode: LoopMode,
    fps: u32,
    target_width: u32,
    target_height: u32,
    state: AvatarState,
    elapsed_ms: u64,
    container: Option<AnimatedContainer>,
    webp_decoder: Option<Box<dyn WebpFrameDecoder>>,
}

impl Default for AnimatedFramesRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl AnimatedFramesRenderer {
    pub fn new() -> Self {
        Self {
            frames: Vec::new(),
            delays_ms: Vec::new(),
            loop_mode: LoopMode::Loop,
            fps: 12,
            target_width: 64,
            target_height: 64,
            state: AvatarState::Idle,
            elapsed_ms: 0,
            container: None,
            webp_decoder: None,
        }
    }

    /// Build from pre-decoded RGBA frames (used when an upstream codec decoded WebP).
    pub fn from_frames(
        frames: Vec<RgbaImage>,
        delays_ms: Vec<u32>,
        loop_mode: LoopMode,
    ) -> CoreResult<Self> {
        if frames.is_empty() {
            return Err(CoreError::Validation(
                "animated_frames requires at least one frame".into(),
            ));
        }
        let width = frames[0].width;
        let height = frames[0].height;
        let mut renderer = Self::new();
        renderer.target_width = width;
        renderer.target_height = height;
        renderer.assign_frames(frames, delays_ms, loop_mode)?;
        Ok(renderer)
    }

    /// Provide a WebP frame decoder before [`AvatarRenderer::load`].
    pub fn set_webp_decoder(&mut self, decoder: Box<dyn WebpFrameDecoder>) {
        self.webp_decoder = Some(decoder);
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn loop_mode(&self) -> LoopMode {
        self.loop_mode
    }

    pub fn container(&self) -> Option<AnimatedContainer> {
        self.container
    }

    fn assign_frames(
        &mut self,
        frames: Vec<RgbaImage>,
        delays_ms: Vec<u32>,
        loop_mode: LoopMode,
    ) -> CoreResult<()> {
        if frames.is_empty() {
            return Err(CoreError::Validation(
                "animated_frames requires at least one frame".into(),
            ));
        }
        let delays = if delays_ms.len() == frames.len() {
            delays_ms
        } else {
            let fallback = (1000 / self.fps.max(1)).max(1);
            vec![fallback; frames.len()]
        };
        self.frames = frames;
        self.delays_ms = delays.into_iter().map(|d| d.max(1)).collect();
        self.loop_mode = loop_mode;
        self.elapsed_ms = 0;
        Ok(())
    }

    fn sequence_len(&self) -> usize {
        let n = self.frames.len();
        match self.loop_mode {
            LoopMode::PingPong if n > 1 => 2 * n - 2,
            _ => n,
        }
    }

    /// Map a position in the playback sequence to a frame index without
    /// allocating a `Vec` on every frame.
    fn sequence_frame(&self, position: usize) -> usize {
        let n = self.frames.len();
        if n == 0 {
            return 0;
        }
        match self.loop_mode {
            LoopMode::PingPong if n > 1 && position >= n => (2 * n - 2) - position,
            _ => position.min(n - 1),
        }
    }

    fn frame_index_for_elapsed(&self) -> usize {
        let n = self.frames.len();
        if n == 0 {
            return 0;
        }
        let len = self.sequence_len();
        let total: u64 = (0..len)
            .map(|pos| {
                self.delays_ms
                    .get(self.sequence_frame(pos))
                    .copied()
                    .unwrap_or(1) as u64
            })
            .sum();
        if total == 0 {
            return 0;
        }
        let t = match self.loop_mode {
            LoopMode::Loop | LoopMode::PingPong => self.elapsed_ms % total,
            LoopMode::Once => {
                if self.elapsed_ms >= total {
                    return self.sequence_frame(len.saturating_sub(1));
                }
                self.elapsed_ms
            }
        };
        let mut cursor = 0u64;
        for pos in 0..len {
            let idx = self.sequence_frame(pos);
            let delay = self.delays_ms.get(idx).copied().unwrap_or(1) as u64;
            if t < cursor + delay {
                return idx;
            }
            cursor += delay;
        }
        self.sequence_frame(len.saturating_sub(1))
    }

    fn procedural_webp_frames(
        &self,
        animation: &crate::renderers::image_io::WebpAnimation,
        fps: u32,
    ) -> (Vec<RgbaImage>, Vec<u32>) {
        let count = animation.frames.len().max(1);
        let fallback_delay = (1000 / fps.max(1)).max(1);
        let mut frames = Vec::with_capacity(count);
        let mut delays = Vec::with_capacity(count);
        for (idx, meta) in animation.frames.iter().enumerate() {
            let phase = idx as f64 / count as f64;
            let hue = (phase * 300.0 + (meta.x + meta.y) as f64 * 0.2) % 360.0;
            let primary = hsv_to_rgb(hue, 0.65, 0.95);
            let secondary = hsv_to_rgb((hue + 80.0) % 360.0, 0.55, 0.9);
            let mut canvas = RgbaImage::new(self.target_width.max(1), self.target_height.max(1));
            let cx = canvas.width as f64 / 2.0;
            let cy = canvas.height as f64 / 2.0;
            let radius = (canvas.width.min(canvas.height) as f64) * 0.32;
            let wobble = (phase * std::f64::consts::TAU).sin() * radius * 0.15;
            fill_ellipse(&mut canvas, cx + wobble, cy, radius, radius, primary);
            fill_ellipse(
                &mut canvas,
                cx - wobble * 0.5,
                cy - radius * 0.25,
                radius * 0.45,
                radius * 0.45,
                secondary,
            );
            frames.push(canvas);
            delays.push(if meta.duration_ms > 0 {
                meta.duration_ms
            } else {
                fallback_delay
            });
        }
        (frames, delays)
    }

    fn webp_frame_canvas(
        decoder: &dyn WebpFrameDecoder,
        animation: &crate::renderers::image_io::WebpAnimation,
    ) -> CoreResult<(Vec<RgbaImage>, Vec<u32>)> {
        let mut canvas = RgbaImage::new(animation.width, animation.height);
        let mut frames = Vec::with_capacity(animation.frames.len());
        let mut delays = Vec::with_capacity(animation.frames.len());
        for meta in &animation.frames {
            let decoded = decoder.decode_frame(&meta.data, meta.width, meta.height)?;
            let frame_image = if decoded.width == meta.width && decoded.height == meta.height {
                decoded
            } else {
                decoded.scaled(meta.width, meta.height)
            };
            if meta.blend {
                canvas.blit(&frame_image, meta.x as i32, meta.y as i32);
            } else {
                for sy in 0..frame_image.height {
                    for sx in 0..frame_image.width {
                        let px = frame_image.get_pixel(sx, sy);
                        canvas.set_pixel((meta.x + sx) as i32, (meta.y + sy) as i32, px);
                    }
                }
            }
            frames.push(canvas.clone());
            delays.push(meta.duration_ms);
            if meta.dispose_to_background {
                canvas.clear_rect(meta.x as i32, meta.y as i32, meta.width, meta.height);
            }
        }
        Ok((frames, delays))
    }
}

impl std::fmt::Debug for Box<dyn WebpFrameDecoder> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WebpFrameDecoder")
    }
}

impl AvatarRenderer for AnimatedFramesRenderer {
    fn supported_format(&self) -> &str {
        "animated_frames"
    }

    fn load(&mut self, manifest: &AvatarManifest, asset_root: &Path) -> CoreResult<()> {
        validate_manifest_for(manifest, self.supported_format())?;
        let (container, asset_path, fps, loop_mode) = match &manifest.format {
            AvatarFormat::AnimatedFrames {
                container,
                asset_path,
                fps,
                loop_mode,
            } => (*container, asset_path, *fps as u32, *loop_mode),
            _ => {
                return Err(CoreError::Validation(
                    "AnimatedFramesRenderer requires animated_frames format".into(),
                ))
            }
        };
        self.fps = fps.max(1);
        self.loop_mode = loop_mode;
        self.container = Some(container);
        self.target_width = manifest.hit_box.width.max(1);
        self.target_height = manifest.hit_box.height.max(1);
        let path = resolve_asset_path(asset_root, asset_path)?;
        let bytes = std::fs::read(&path).map_err(|err| {
            CoreError::Io(std::io::Error::new(
                err.kind(),
                format!("failed to read animated asset {}: {err}", path.display()),
            ))
        })?;
        let fallback_delay = (1000 / self.fps).max(1);
        let (frames, delays) = match container {
            AnimatedContainer::Apng => {
                let animation = decode_apng(&bytes)?;
                let mut frames = Vec::with_capacity(animation.frames.len());
                let mut delays = Vec::with_capacity(animation.frames.len());
                for frame in animation.frames {
                    frames.push(frame.image.scaled(self.target_width, self.target_height));
                    delays.push(if frame.delay_ms > 0 {
                        frame.delay_ms
                    } else {
                        fallback_delay
                    });
                }
                (frames, delays)
            }
            AnimatedContainer::Webp => {
                let animation = parse_webp(&bytes)?;
                match self.webp_decoder.as_deref() {
                    Some(decoder) => {
                        let (frames, delays) = Self::webp_frame_canvas(decoder, &animation)?;
                        let frames = frames
                            .into_iter()
                            .map(|f| f.scaled(self.target_width, self.target_height))
                            .collect();
                        let delays = delays
                            .into_iter()
                            .map(|d| if d > 0 { d } else { fallback_delay })
                            .collect();
                        (frames, delays)
                    }
                    None => {
                        tracing::warn!(
                            path = %path.display(),
                            frames = animation.frames.len(),
                            "no WebP frame decoder installed; using deterministic procedural fallback frames"
                        );
                        self.procedural_webp_frames(&animation, self.fps)
                    }
                }
            }
        };
        self.assign_frames(frames, delays, loop_mode)?;
        self.state = AvatarState::Idle;
        Ok(())
    }

    fn set_state(&mut self, state: AvatarState) -> CoreResult<()> {
        self.state = state;
        self.elapsed_ms = 0;
        Ok(())
    }

    fn next_frame(&mut self, delta_ms: u32) -> CoreResult<AvatarFrame> {
        if self.frames.is_empty() {
            return Err(CoreError::Internal(
                "animated frames renderer is not loaded".into(),
            ));
        }
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms as u64);
        let index = self.frame_index_for_elapsed();
        let image = self
            .frames
            .get(index)
            .ok_or_else(|| CoreError::Internal("animated frame index out of range".into()))?;
        let duration = self.delays_ms.get(index).copied().unwrap_or(16).max(1);
        Ok(AvatarFrame {
            width: image.width,
            height: image.height,
            rgba_pixels: image.pixels.clone(),
            duration_ms: duration,
        })
    }
}

/// Helper returning a WebP frame's metadata from a parsed container.
pub fn webp_frame_metadata(bytes: &[u8]) -> CoreResult<(u32, u32, Vec<WebpFrame>)> {
    let animation = parse_webp(bytes)?;
    Ok((animation.width, animation.height, animation.frames))
}
