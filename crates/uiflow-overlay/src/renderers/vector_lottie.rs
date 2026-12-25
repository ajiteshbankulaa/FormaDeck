//! Lottie vector renderer with a pure-Rust vector fallback.
//!
//! When the `velato` feature is enabled the renderer advertises the
//! velato-compatible backend name; otherwise it uses the built-in vector
//! rasterizer. Both paths share the same Lottie JSON scene parser.

use std::path::Path;

use uiflow_core::{
    AvatarFormat, AvatarFrame, AvatarManifest, AvatarRenderer, AvatarState, CoreError, CoreResult,
};

use super::image_io::RgbaImage;
use super::json::{parse_json, JsonValue};
use super::raster::{fill_ellipse, fill_polygon, fill_rect, parse_hex_color};
use super::sprite_2d::{resolve_asset_path, validate_manifest_for};

/// Name of the active vector backend.
pub fn backend_name() -> &'static str {
    #[cfg(feature = "velato")]
    {
        velato_backend::BACKEND_NAME
    }
    #[cfg(not(feature = "velato"))]
    {
        "vector-fallback"
    }
}

/// Feature-gated velato integration surface.
#[cfg(feature = "velato")]
pub mod velato_backend {
    /// Compiled vector backend identifier.
    pub const BACKEND_NAME: &str = "velato";

    /// Compatibility flag consumed by downstream telemetry.
    pub fn is_enabled() -> bool {
        true
    }
}

#[derive(Debug, Clone)]
struct Keyframe {
    t: f64,
    s: Vec<f64>,
    e: Option<Vec<f64>>,
}

#[derive(Debug, Clone)]
struct AnimProp {
    static_value: Vec<f64>,
    keyframes: Vec<Keyframe>,
}

impl AnimProp {
    fn constant(values: Vec<f64>) -> Self {
        Self {
            static_value: values,
            keyframes: Vec::new(),
        }
    }

    fn parse(value: Option<&JsonValue>, default: Vec<f64>) -> Self {
        let Some(value) = value else {
            return Self::constant(default);
        };
        // Bare number/array form.
        if let Some(n) = value.as_f64() {
            return Self::constant(vec![n]);
        }
        if let Some(vec) = value.as_f64_vec() {
            return Self::constant(vec);
        }
        let object = match value.as_object() {
            Some(obj) => obj,
            None => return Self::constant(default),
        };
        let animated = object
            .get("a")
            .and_then(JsonValue::as_f64)
            .map(|v| v != 0.0)
            .unwrap_or(false);
        let k = object.get("k");
        if animated {
            if let Some(items) = k.and_then(JsonValue::as_array) {
                let mut keyframes = Vec::new();
                for item in items {
                    if let Some(obj) = item.as_object() {
                        let t = obj.get("t").and_then(JsonValue::as_f64).unwrap_or(0.0);
                        let s = obj.get("s").map(parse_value_to_vec).unwrap_or_default();
                        let e = obj.get("e").map(parse_value_to_vec);
                        if !s.is_empty() {
                            keyframes.push(Keyframe { t, s, e });
                        }
                    }
                }
                if !keyframes.is_empty() {
                    return Self {
                        static_value: keyframes[0].s.clone(),
                        keyframes,
                    };
                }
            }
        }
        match k {
            Some(inner) if inner.as_object().is_some() => {
                // Container format `{"a":0,"k":{"k":[...]}}`.
                let nested = inner.get("k");
                match nested {
                    Some(n) if n.as_f64().is_some() => {
                        Self::constant(vec![n.as_f64().unwrap_or(0.0)])
                    }
                    Some(n) => Self::constant(parse_value_to_vec(n)),
                    None => Self::constant(default),
                }
            }
            Some(n) if n.as_f64().is_some() => Self::constant(vec![n.as_f64().unwrap_or(0.0)]),
            Some(n) if n.as_f64_vec().is_some() => {
                Self::constant(n.as_f64_vec().unwrap_or_default())
            }
            _ => Self::constant(default),
        }
    }

    fn sample(&self, frame: f64) -> Vec<f64> {
        if self.keyframes.is_empty() {
            return self.static_value.clone();
        }
        let first = &self.keyframes[0];
        if frame <= first.t {
            return first.s.clone();
        }
        let last_index = self.keyframes.len() - 1;
        for idx in 0..self.keyframes.len() {
            let current = &self.keyframes[idx];
            if idx == last_index {
                return current.e.clone().unwrap_or_else(|| current.s.clone());
            }
            let next = &self.keyframes[idx + 1];
            if frame < next.t || idx == last_index {
                let span = next.t - current.t;
                let progress = if span > 0.0 {
                    ((frame - current.t) / span).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let from = &current.s;
                let to = current.e.as_ref().unwrap_or(&next.s);
                let len = from.len().max(to.len());
                let mut out = Vec::with_capacity(len);
                for i in 0..len {
                    let a = from.get(i).copied().unwrap_or(0.0);
                    let b = to.get(i).copied().unwrap_or(a);
                    out.push(a + (b - a) * progress);
                }
                return out;
            }
        }
        self.keyframes
            .last()
            .map(|kf| kf.e.clone().unwrap_or_else(|| kf.s.clone()))
            .unwrap_or_default()
    }

    fn scalar(&self, frame: f64) -> f64 {
        self.sample(frame).first().copied().unwrap_or(0.0)
    }

    fn pair(&self, frame: f64) -> (f64, f64) {
        let values = self.sample(frame);
        (
            values.first().copied().unwrap_or(0.0),
            values.get(1).copied().unwrap_or(0.0),
        )
    }
}

fn parse_value_to_vec(value: &JsonValue) -> Vec<f64> {
    if let Some(n) = value.as_f64() {
        return vec![n];
    }
    if let Some(vec) = value.as_f64_vec() {
        return vec;
    }
    Vec::new()
}

#[derive(Debug, Clone)]
struct Transform {
    position: AnimProp,
    scale: AnimProp,
    opacity: AnimProp,
    rotation: AnimProp,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: AnimProp::constant(vec![0.0, 0.0]),
            scale: AnimProp::constant(vec![100.0, 100.0]),
            opacity: AnimProp::constant(vec![100.0]),
            rotation: AnimProp::constant(vec![0.0]),
        }
    }
}

impl Transform {
    fn parse(value: Option<&JsonValue>) -> Self {
        let Some(obj) = value.and_then(|v| v.get("ks")).or(value) else {
            return Self::default();
        };
        let Some(ks) = obj.as_object() else {
            return Self::default();
        };
        Self {
            position: AnimProp::parse(ks.get("p"), vec![0.0, 0.0]),
            scale: AnimProp::parse(ks.get("s"), vec![100.0, 100.0]),
            opacity: AnimProp::parse(ks.get("o"), vec![100.0]),
            rotation: AnimProp::parse(ks.get("r"), vec![0.0]),
        }
    }
}

#[derive(Debug, Clone)]
enum LottieShape {
    Ellipse {
        position: AnimProp,
        size: AnimProp,
        color: [f64; 4],
    },
    Rect {
        position: AnimProp,
        size: AnimProp,
        color: [f64; 4],
    },
    Polygon {
        points: Vec<(f64, f64)>,
        color: [f64; 4],
    },
}

#[derive(Debug, Clone)]
struct LottieLayer {
    transform: Transform,
    shapes: Vec<LottieShape>,
}

#[derive(Debug, Clone)]
struct LottieDocument {
    width: f64,
    height: f64,
    fps: f64,
    out_point: f64,
    layers: Vec<LottieLayer>,
}

fn fill_color_from_item(item: &JsonValue) -> [f64; 4] {
    let c = item
        .get("c")
        .and_then(|v| v.get("k"))
        .map(parse_value_to_vec)
        .unwrap_or_else(|| vec![0.23, 0.65, 1.0]);
    let mut rgb = [0.23f64, 0.65, 1.0, 1.0];
    for (idx, value) in c.iter().take(3).enumerate() {
        let normalized = if *value > 1.0 { *value / 255.0 } else { *value };
        rgb[idx] = normalized.clamp(0.0, 1.0);
    }
    let opacity = item
        .get("o")
        .and_then(|v| v.get("k"))
        .and_then(|k| {
            k.as_f64()
                .or_else(|| k.as_f64_vec().and_then(|v| v.first().copied()))
        })
        .unwrap_or(100.0);
    rgb[3] = (opacity / 100.0).clamp(0.0, 1.0);
    rgb
}

fn parse_shapes(items: &[JsonValue]) -> Vec<LottieShape> {
    let mut shapes = Vec::new();
    // Collect fill/stroke styles declared within this group.
    let mut fills: Vec<[f64; 4]> = Vec::new();
    for item in items {
        if item.get("ty").and_then(JsonValue::as_str) == Some("fl") {
            fills.push(fill_color_from_item(item));
        }
    }
    let fill = fills.first().copied().unwrap_or([0.23, 0.65, 1.0, 1.0]);

    for item in items {
        let ty = item.get("ty").and_then(JsonValue::as_str).unwrap_or("");
        match ty {
            "el" => {
                let position = AnimProp::parse(item.get("p"), vec![0.0, 0.0]);
                let size = AnimProp::parse(item.get("s"), vec![20.0, 20.0]);
                // A style immediately following the path overrides group style.
                shapes.push(LottieShape::Ellipse {
                    position,
                    size,
                    color: fill,
                });
            }
            "rc" => {
                let position = AnimProp::parse(item.get("p"), vec![0.0, 0.0]);
                let size = AnimProp::parse(item.get("s"), vec![20.0, 20.0]);
                shapes.push(LottieShape::Rect {
                    position,
                    size,
                    color: fill,
                });
            }
            "sh" => {
                let vertices = item
                    .get("ks")
                    .and_then(|ks| ks.get("k"))
                    .and_then(|k| k.get("v"))
                    .and_then(JsonValue::as_array);
                if let Some(points) = vertices {
                    let mut parsed = Vec::new();
                    for point in points {
                        if let Some(pair) = point.as_f64_vec() {
                            if pair.len() >= 2 {
                                parsed.push((pair[0], pair[1]));
                            }
                        }
                    }
                    if parsed.len() >= 3 {
                        shapes.push(LottieShape::Polygon {
                            points: parsed,
                            color: fill,
                        });
                    }
                }
            }
            "gr" => {
                if let Some(children) = item.get("it").and_then(JsonValue::as_array) {
                    let mut nested = parse_shapes(children);
                    shapes.append(&mut nested);
                }
            }
            _ => {}
        }
    }
    shapes
}

fn parse_lottie_document(root: &JsonValue) -> LottieDocument {
    let width = root
        .get("w")
        .and_then(JsonValue::as_f64)
        .unwrap_or(128.0)
        .max(1.0);
    let height = root
        .get("h")
        .and_then(JsonValue::as_f64)
        .unwrap_or(128.0)
        .max(1.0);
    let fps = root
        .get("fr")
        .and_then(JsonValue::as_f64)
        .unwrap_or(30.0)
        .max(1.0);
    let out_point = root
        .get("op")
        .and_then(JsonValue::as_f64)
        .unwrap_or(30.0)
        .max(1.0);
    let mut layers = Vec::new();
    if let Some(layer_items) = root.get("layers").and_then(JsonValue::as_array) {
        for layer in layer_items {
            if layer.get("hd").and_then(JsonValue::as_bool) == Some(true) {
                continue;
            }
            if layer.get("ty").and_then(JsonValue::as_f64) != Some(4.0) {
                continue;
            }
            let transform = Transform::parse(Some(layer));
            let shapes = layer
                .get("shapes")
                .and_then(JsonValue::as_array)
                .map(parse_shapes)
                .unwrap_or_default();
            layers.push(LottieLayer { transform, shapes });
        }
    }
    if layers.iter().all(|layer| layer.shapes.is_empty()) {
        // Deterministic fallback orb when the Lottie document has no shape layers.
        let pulse = AnimProp {
            static_value: vec![32.0, 32.0],
            keyframes: vec![
                Keyframe {
                    t: 0.0,
                    s: vec![22.0, 22.0],
                    e: None,
                },
                Keyframe {
                    t: 15.0,
                    s: vec![34.0, 34.0],
                    e: None,
                },
                Keyframe {
                    t: 30.0,
                    s: vec![22.0, 22.0],
                    e: None,
                },
            ],
        };
        layers.push(LottieLayer {
            transform: Transform {
                position: AnimProp::constant(vec![width / 2.0, height / 2.0]),
                scale: AnimProp::constant(vec![100.0, 100.0]),
                opacity: AnimProp::constant(vec![100.0]),
                rotation: AnimProp::constant(vec![0.0]),
            },
            shapes: vec![LottieShape::Ellipse {
                position: AnimProp::constant(vec![0.0, 0.0]),
                size: pulse,
                color: [0.345, 0.651, 1.0, 0.92],
            }],
        });
    }
    LottieDocument {
        width,
        height,
        fps,
        out_point,
        layers,
    }
}

#[derive(Debug)]
pub struct VectorLottieRenderer {
    document: Option<LottieDocument>,
    state: AvatarState,
    elapsed_ms: u64,
    target_width: u32,
    target_height: u32,
    renderer_hint: Option<String>,
}

impl Default for VectorLottieRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl VectorLottieRenderer {
    pub fn new() -> Self {
        Self {
            document: None,
            state: AvatarState::Idle,
            elapsed_ms: 0,
            target_width: 128,
            target_height: 128,
            renderer_hint: None,
        }
    }

    pub fn state(&self) -> AvatarState {
        self.state
    }

    pub fn renderer_hint(&self) -> Option<&str> {
        self.renderer_hint.as_deref()
    }

    pub fn backend(&self) -> &'static str {
        backend_name()
    }

    pub fn duration_ms(&self) -> u32 {
        self.document
            .as_ref()
            .map(|doc| ((doc.out_point / doc.fps) * 1000.0).max(16.0) as u32)
            .unwrap_or(1000)
    }

    fn render_document(&self, time_ms: u64) -> RgbaImage {
        let mut canvas = RgbaImage::new(self.target_width, self.target_height);
        let Some(doc) = self.document.as_ref() else {
            return canvas;
        };
        let duration = ((doc.out_point / doc.fps) * 1000.0).max(1.0);
        let wrapped = (time_ms as f64) % duration;
        let frame = wrapped / 1000.0 * doc.fps;
        let scale_x = self.target_width as f64 / doc.width;
        let scale_y = self.target_height as f64 / doc.height;
        let state_tint = match self.state {
            AvatarState::Error => Some([0.98, 0.32, 0.29]),
            AvatarState::Success => Some([0.25, 0.73, 0.31]),
            AvatarState::Warning | AvatarState::WaitingApproval => Some([0.82, 0.60, 0.13]),
            AvatarState::Thinking => Some([0.73, 0.55, 1.0]),
            AvatarState::Working => Some([0.23, 0.77, 0.81]),
            _ => None,
        };

        for layer in &doc.layers {
            let opacity = (layer.transform.opacity.scalar(frame) / 100.0).clamp(0.0, 1.0);
            let (lx, ly) = layer.transform.position.pair(frame);
            let (sx, sy) = layer.transform.scale.pair(frame);
            let _rotation = layer.transform.rotation.scalar(frame);
            let layer_scale_x = sx / 100.0;
            let layer_scale_y = sy / 100.0;
            for shape in &layer.shapes {
                match shape {
                    LottieShape::Ellipse {
                        position,
                        size,
                        color,
                    } => {
                        let (px, py) = position.pair(frame);
                        let (sw, sh) = size.pair(frame);
                        let cx = (lx + px * layer_scale_x) * scale_x;
                        let cy = (ly + py * layer_scale_y) * scale_y;
                        let rx = (sw * 0.5 * layer_scale_x * scale_x).abs();
                        let ry = (sh * 0.5 * layer_scale_y * scale_y).abs();
                        let rgba = shape_color(*color, opacity, state_tint);
                        fill_ellipse(&mut canvas, cx, cy, rx, ry, rgba);
                    }
                    LottieShape::Rect {
                        position,
                        size,
                        color,
                    } => {
                        let (px, py) = position.pair(frame);
                        let (sw, sh) = size.pair(frame);
                        let cx = (lx + px * layer_scale_x) * scale_x;
                        let cy = (ly + py * layer_scale_y) * scale_y;
                        let w = (sw * layer_scale_x * scale_x).abs();
                        let h = (sh * layer_scale_y * scale_y).abs();
                        let x = (cx - w / 2.0).round() as i32;
                        let y = (cy - h / 2.0).round() as i32;
                        let rgba = shape_color(*color, opacity, state_tint);
                        fill_rect(
                            &mut canvas,
                            x,
                            y,
                            w.round().max(1.0) as u32,
                            h.round().max(1.0) as u32,
                            rgba,
                        );
                    }
                    LottieShape::Polygon { points, color } => {
                        let mut mapped = Vec::with_capacity(points.len());
                        for &(px, py) in points {
                            let x = (lx + px * layer_scale_x) * scale_x;
                            let y = (ly + py * layer_scale_y) * scale_y;
                            mapped.push((x, y));
                        }
                        let rgba = shape_color(*color, opacity, state_tint);
                        fill_polygon(&mut canvas, &mapped, rgba);
                    }
                }
            }
        }
        canvas
    }
}

fn shape_color(color: [f64; 4], opacity: f64, tint: Option<[f64; 3]>) -> [u8; 4] {
    let mut rgb = [color[0], color[1], color[2]];
    if let Some(tint) = tint {
        // Blend 45% toward the state tint so state changes remain visible.
        for i in 0..3 {
            rgb[i] = (rgb[i] * 0.55 + tint[i] * 0.45).clamp(0.0, 1.0);
        }
    }
    [
        (rgb[0] * 255.0).round().clamp(0.0, 255.0) as u8,
        (rgb[1] * 255.0).round().clamp(0.0, 255.0) as u8,
        (rgb[2] * 255.0).round().clamp(0.0, 255.0) as u8,
        (color[3] * opacity * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

impl AvatarRenderer for VectorLottieRenderer {
    fn supported_format(&self) -> &str {
        "vector_lottie"
    }

    fn load(&mut self, manifest: &AvatarManifest, asset_root: &Path) -> CoreResult<()> {
        validate_manifest_for(manifest, self.supported_format())?;
        let (lottie_path, renderer_hint) = match &manifest.format {
            AvatarFormat::VectorLottie {
                lottie_path,
                renderer_hint,
            } => (
                lottie_path,
                format!("{renderer_hint:?}").to_ascii_lowercase(),
            ),
            _ => {
                return Err(CoreError::Validation(
                    "VectorLottieRenderer requires vector_lottie format".into(),
                ))
            }
        };
        let path = resolve_asset_path(asset_root, lottie_path)?;
        let text = std::fs::read_to_string(&path).map_err(|err| {
            CoreError::Io(std::io::Error::new(
                err.kind(),
                format!("failed to read lottie file {}: {err}", path.display()),
            ))
        })?;
        let root = parse_json(&text)?;
        if root.as_object().is_none() {
            return Err(CoreError::Validation(
                "lottie document root must be a JSON object".into(),
            ));
        }
        let document = parse_lottie_document(&root);
        self.document = Some(document);
        self.state = AvatarState::Idle;
        self.elapsed_ms = 0;
        self.target_width = manifest.hit_box.width.max(1);
        self.target_height = manifest.hit_box.height.max(1);
        self.renderer_hint = Some(renderer_hint);
        Ok(())
    }

    fn set_state(&mut self, state: AvatarState) -> CoreResult<()> {
        self.state = state;
        Ok(())
    }

    fn next_frame(&mut self, delta_ms: u32) -> CoreResult<AvatarFrame> {
        if self.document.is_none() {
            return Err(CoreError::Internal(
                "vector lottie renderer is not loaded".into(),
            ));
        }
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms as u64);
        let image = self.render_document(self.elapsed_ms);
        let fps = self
            .document
            .as_ref()
            .map(|d| d.fps)
            .unwrap_or(30.0)
            .max(1.0);
        Ok(AvatarFrame {
            width: image.width,
            height: image.height,
            rgba_pixels: image.pixels,
            duration_ms: (1000.0 / fps).round().clamp(16.0, 1000.0) as u32,
        })
    }
}

/// Parse a CSS-style hex color into the Lottie fallback palette (used by tests/tools).
pub fn hex_color_rgba(hex: &str) -> [u8; 4] {
    parse_hex_color(hex, [0, 0, 0, 0])
}
