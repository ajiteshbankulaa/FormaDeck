use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use uiflow_core::testing::{sample_avatar_all_formats, sample_avatar_sprite_sheet};
use uiflow_core::{
    AnimatedContainer, AssetIntegrity, AvatarFormat, AvatarManifest, AvatarRenderer, AvatarState,
    CapabilityTier, CoreResult, EscalationRequest, EventSeverity, HitBox, LoopMode,
    LottieRendererHint, VrmSpecVersion,
};
use winit::event_loop::ControlFlow;

use crate::companion::CompanionController;
use crate::escalation::{
    EscalationAction, EscalationCard, EscalationCardLayout, EscalationOutcome, HitTarget,
    InteractionMode, WidgetRect,
};
use crate::power::{CodingWindowTracker, PowerManager, WindowActivity};
use crate::renderers::animated_frames::{AnimatedFramesRenderer, WebpFrameDecoder};
use crate::renderers::image_io::{test_png, RgbaImage};
use crate::renderers::live2d_slot::{Live2dBackend, Live2dSlotRenderer, SoftwareLive2dBackend};
use crate::renderers::sprite_2d::{
    petdex_state_row, ClawdRenderer, PetdexSpriteRenderer, CLAWD_FRAME_COUNT, CLAWD_FRAME_MS,
    PETDEX_ROWS, PETDEX_SPARE_ROW,
};
use crate::renderers::vector_lottie::VectorLottieRenderer;
use crate::renderers::vrm_wgpu::{SoftwareVrmBackend, VrmFrameBackend, VrmScene, VrmWgpuRenderer};
use crate::renderers::{renderer_kind_for_format, RendererDispatch, RendererKind};
use crate::{parse_avatar_manifest_json, platform};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_asset_root(tag: &str) -> PathBuf {
    let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "uiflow-overlay-test-{}-{}-{}",
        std::process::id(),
        id,
        tag
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create temp asset root");
    path
}

fn write_asset(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create asset parent dir");
    }
    std::fs::write(&path, bytes).expect("write asset file");
}

fn manifest_with(format: AvatarFormat, hit_box: u32) -> AvatarManifest {
    AvatarManifest {
        schema_version: "1.0.0".into(),
        id: "test-avatar".into(),
        name: "Test Avatar".into(),
        author: "FormaDeck Tests".into(),
        version: "1.0.0".into(),
        license: "Apache-2.0".into(),
        format,
        states: vec![
            AvatarState::Idle,
            AvatarState::Thinking,
            AvatarState::Working,
            AvatarState::Success,
            AvatarState::Warning,
            AvatarState::Error,
            AvatarState::WaitingApproval,
            AvatarState::Sleeping,
        ],
        hit_box: HitBox {
            width: hit_box,
            height: hit_box,
            anchor_x: 0.5,
            anchor_y: 1.0,
        },
        integrity: AssetIntegrity {
            sha256: "a".repeat(64),
            signature_ed25519: None,
        },
    }
}

/// Tiny 8x8 sprite sheet (8 cols x 9 rows) where each cell encodes row/column.
fn petdex_sheet_png() -> Vec<u8> {
    let mut sheet = RgbaImage::new(64, 72);
    for row in 0..9u32 {
        for col in 0..8u32 {
            let color = [(col * 20) as u8, (row * 20) as u8, 100, 255];
            for y in 0..8 {
                for x in 0..8 {
                    sheet.set_pixel((col * 8 + x) as i32, (row * 8 + y) as i32, color);
                }
            }
        }
    }
    test_png::encode_png_rgba(&sheet)
}

fn fixture_sheet_png() -> Vec<u8> {
    let mut sheet = RgbaImage::new(512, 576);
    sheet.fill([200, 120, 80, 255]);
    test_png::encode_png_rgba(&sheet)
}

fn minimal_lottie_json() -> &'static str {
    r#"{
      "v": "5.7.4",
      "w": 40,
      "h": 40,
      "fr": 30,
      "ip": 0,
      "op": 30,
      "layers": [
        {
          "ty": 4,
          "ks": {
            "p": {"a": 0, "k": [20, 20]},
            "s": {"a": 0, "k": [100, 100]},
            "o": {"a": 0, "k": 100},
            "r": {"a": 0, "k": 0}
          },
          "shapes": [
            {
              "ty": "gr",
              "it": [
                {
                  "ty": "el",
                  "p": {"a": 0, "k": [0, 0]},
                  "s": {
                    "a": 1,
                    "k": [
                      {"t": 0, "s": [10, 10], "e": [30, 30]},
                      {"t": 15, "s": [30, 30], "e": [10, 10]},
                      {"t": 30, "s": [10, 10]}
                    ]
                  }
                },
                {
                  "ty": "fl",
                  "c": {"a": 0, "k": [1.0, 0.5, 0.25]},
                  "o": {"a": 0, "k": 100}
                }
              ]
            }
          ]
        }
      ]
    }"#
}

fn glb_bytes() -> Vec<u8> {
    let json = br#"{"asset":{"version":"2.0"},"meshes":[{},{}]}"#;
    let mut out = Vec::new();
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    let total = 12 + 8 + json.len();
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(json);
    out
}

fn write_fixture_assets(root: &Path) {
    write_asset(root, "avatars/nova/sheet.png", &fixture_sheet_png());
    write_asset(root, "avatars/clawd/theme.json", b"{}");
    write_asset(
        root,
        "avatars/spark/idle.webp",
        &test_png::encode_webp_animation(16, 16, 2),
    );
    write_asset(
        root,
        "avatars/pulse/anim.json",
        minimal_lottie_json().as_bytes(),
    );
    write_asset(root, "avatars/atlas/model.vrm", &glb_bytes());
    write_asset(root, "avatars/echo/echo.model3.json", b"{}");
}

fn escalation_request(request_id: &str, timeout_secs: u64) -> EscalationRequest {
    EscalationRequest {
        request_id: request_id.into(),
        action: "shim:run-tests".into(),
        target: "workspace".into(),
        capability_tier: CapabilityTier::L3Shim,
        severity: EventSeverity::Warn,
        reason: "L3 shim requires HOOTL approval".into(),
        metadata: BTreeMap::new(),
        timeout_secs,
    }
}

fn has_visible_pixel(frame: &uiflow_core::AvatarFrame) -> bool {
    frame
        .rgba_pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[3] > 0)
}

#[test]
fn dispatch_loads_every_avatar_model_hub_format() {
    let root = temp_asset_root("all-formats");
    write_fixture_assets(&root);
    let manifests = sample_avatar_all_formats();
    assert_eq!(manifests.len(), 6);
    for manifest in manifests {
        let mut dispatch = RendererDispatch::new();
        let kind = dispatch
            .load_manifest(&manifest, &root)
            .expect("format loads through dispatch");
        assert_eq!(kind, renderer_kind_for_format(&manifest.format));
        assert!(dispatch.is_loaded());
        for state in [
            AvatarState::Idle,
            AvatarState::Working,
            AvatarState::WaitingApproval,
            AvatarState::Error,
        ] {
            dispatch.set_state(state).expect("state accepted");
            let frame = dispatch.next_frame(16).expect("frame produced");
            assert_eq!(frame.width, manifest.hit_box.width);
            assert_eq!(frame.height, manifest.hit_box.height);
            assert_eq!(
                frame.rgba_pixels.len(),
                (frame.width * frame.height * 4) as usize
            );
            assert!(frame.duration_ms >= 1);
            assert!(has_visible_pixel(&frame), "frame has visible pixels");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn petdex_sprite_renderer_maps_state_rows_and_animates() {
    let root = temp_asset_root("petdex");
    write_asset(&root, "sheet.png", &petdex_sheet_png());
    let manifest = manifest_with(
        AvatarFormat::SpriteSheet8x9 {
            sheet_path: "sheet.png".into(),
            columns: 8,
            rows: 9,
            frame_width: 8,
            frame_height: 8,
            fps: 10,
        },
        8,
    );
    let mut renderer = PetdexSpriteRenderer::new();
    renderer.load(&manifest, &root).expect("load petdex sheet");
    assert_eq!(renderer.supported_format(), "sprite_sheet_8x9");
    assert_eq!(renderer.frame_count(), 8);

    renderer
        .set_state(AvatarState::Working)
        .expect("set working");
    let first = renderer.next_frame(0).expect("frame 0");
    assert_eq!(first.width, 8);
    assert_eq!(first.height, 8);
    assert_eq!(first.duration_ms, 100);
    assert_eq!(&first.rgba_pixels[0..4], &[0, 40, 100, 255]);

    // 90ms does not yet advance the frame; 10ms more moves to column 1.
    let still = renderer.next_frame(90).expect("frame still col 0");
    assert_eq!(&still.rgba_pixels[0..4], &[0, 40, 100, 255]);
    let next = renderer.next_frame(10).expect("frame col 1");
    assert_eq!(&next.rgba_pixels[0..4], &[20, 40, 100, 255]);

    renderer.set_state(AvatarState::Error).expect("set error");
    let error = renderer.next_frame(0).expect("error frame");
    assert_eq!(&error.rgba_pixels[0..4], &[0, 100, 100, 255]);

    // 8 distinct rows map to the 8 states; row 8 is the Petdex spare row.
    let rows: Vec<u32> = [
        AvatarState::Idle,
        AvatarState::Thinking,
        AvatarState::Working,
        AvatarState::Success,
        AvatarState::Warning,
        AvatarState::Error,
        AvatarState::WaitingApproval,
        AvatarState::Sleeping,
    ]
    .into_iter()
    .map(petdex_state_row)
    .collect();
    assert_eq!(rows, vec![0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(PETDEX_ROWS, 9);
    assert_eq!(PETDEX_SPARE_ROW, 8);

    // Core fixture manifest also validates against the 8x9 requirement.
    let fixture = sample_avatar_sprite_sheet();
    fixture.validate().expect("fixture valid");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn petdex_renderer_rejects_sheet_outside_package_root() {
    let root = temp_asset_root("petdex-escape");
    let manifest = manifest_with(
        AvatarFormat::SpriteSheet8x9 {
            sheet_path: "../escape.png".into(),
            columns: 8,
            rows: 9,
            frame_width: 8,
            frame_height: 8,
            fps: 10,
        },
        8,
    );
    let mut renderer = PetdexSpriteRenderer::new();
    assert!(renderer.load(&manifest, &root).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn clawd_renderer_renders_state_frames_and_palette() {
    let root = temp_asset_root("clawd");
    write_asset(
        &root,
        "theme.json",
        b"{\"body_color\":\"#112233\",\"accent_color\":\"#445566\"}",
    );
    let manifest = manifest_with(
        AvatarFormat::ClawdTheme {
            manifest_path: "theme.json".into(),
            palette_variant: "midnight".into(),
        },
        64,
    );
    let mut renderer = ClawdRenderer::new();
    renderer.load(&manifest, &root).expect("load clawd");
    assert_eq!(renderer.palette_variant(), "midnight");
    assert_eq!(renderer.body_color(), [17, 34, 51, 255]);
    renderer.set_state(AvatarState::Error).expect("error state");
    let frame0 = renderer.next_frame(0).expect("clawd frame 0");
    assert_eq!(frame0.width, 64);
    assert_eq!(frame0.height, 64);
    assert_eq!(frame0.duration_ms, CLAWD_FRAME_MS);
    assert!(has_visible_pixel(&frame0));
    let frame1 = renderer.next_frame(CLAWD_FRAME_MS).expect("clawd frame 1");
    assert_ne!(frame0.rgba_pixels, frame1.rgba_pixels);
    renderer.set_state(AvatarState::Idle).expect("idle state");
    let idle = renderer.next_frame(0).expect("idle frame");
    assert_ne!(idle.rgba_pixels, frame0.rgba_pixels);
    assert_eq!(CLAWD_FRAME_COUNT, 4);
    // Procedural frame generator is public for theme previews.
    let preview = ClawdRenderer::render_clawd_frame(
        AvatarState::Success,
        2,
        [217, 119, 87, 255],
        [240, 246, 252, 255],
        32,
        32,
    );
    assert_eq!(preview.width, 32);
    assert!(preview.pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn animated_frames_apng_respects_loop_modes() {
    let root = temp_asset_root("apng");
    let mut red = RgbaImage::new(4, 4);
    red.fill([255, 0, 0, 255]);
    let mut green = RgbaImage::new(4, 4);
    green.fill([0, 255, 0, 255]);
    let mut blue = RgbaImage::new(4, 4);
    blue.fill([0, 0, 255, 255]);
    let bytes = test_png::encode_apng_rgba(&[red.clone(), green.clone(), blue.clone()], 1, 10);
    write_asset(&root, "idle.apng", &bytes);

    let make_manifest = |loop_mode: LoopMode| {
        manifest_with(
            AvatarFormat::AnimatedFrames {
                container: AnimatedContainer::Apng,
                asset_path: "idle.apng".into(),
                fps: 10,
                loop_mode,
            },
            4,
        )
    };

    let mut looping = AnimatedFramesRenderer::new();
    looping
        .load(&make_manifest(LoopMode::Loop), &root)
        .expect("load apng loop");
    assert_eq!(looping.frame_count(), 3);
    assert_eq!(looping.supported_format(), "animated_frames");
    let f0 = looping.next_frame(0).expect("frame 0");
    assert_eq!(&f0.rgba_pixels[0..4], &[255, 0, 0, 255]);
    let f1 = looping.next_frame(100).expect("frame 1");
    assert_eq!(&f1.rgba_pixels[0..4], &[0, 255, 0, 255]);
    let f2 = looping.next_frame(100).expect("frame 2");
    assert_eq!(&f2.rgba_pixels[0..4], &[0, 0, 255, 255]);
    let f3 = looping.next_frame(100).expect("frame 3 wraps");
    assert_eq!(&f3.rgba_pixels[0..4], &[255, 0, 0, 255]);
    assert_eq!(f0.duration_ms, 100);

    let mut once = AnimatedFramesRenderer::new();
    once.load(&make_manifest(LoopMode::Once), &root)
        .expect("load apng once");
    assert_eq!(
        &once.next_frame(0).expect("once f0").rgba_pixels[0..4],
        &[255, 0, 0, 255]
    );
    let last = once.next_frame(10_000).expect("once holds last");
    assert_eq!(&last.rgba_pixels[0..4], &[0, 0, 255, 255]);

    let mut ping_pong = AnimatedFramesRenderer::new();
    ping_pong
        .load(&make_manifest(LoopMode::PingPong), &root)
        .expect("load apng ping pong");
    let sequence: Vec<[u8; 4]> = [0u32, 100, 100, 100, 100, 100]
        .into_iter()
        .map(|delta| {
            let frame = ping_pong.next_frame(delta).expect("ping pong frame");
            [
                frame.rgba_pixels[0],
                frame.rgba_pixels[1],
                frame.rgba_pixels[2],
                frame.rgba_pixels[3],
            ]
        })
        .collect();
    assert_eq!(
        sequence,
        vec![
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [0, 255, 0, 255],
            [255, 0, 0, 255],
            [0, 255, 0, 255],
        ]
    );

    let from_frames =
        AnimatedFramesRenderer::from_frames(vec![red, green], vec![50, 70], LoopMode::Loop)
            .expect("from_frames");
    assert_eq!(from_frames.frame_count(), 2);
    let _ = std::fs::remove_dir_all(&root);
}

struct IndexedWebpDecoder;

impl WebpFrameDecoder for IndexedWebpDecoder {
    fn decode_frame(&self, data: &[u8], width: u32, height: u32) -> CoreResult<RgbaImage> {
        let index = data.get(1).copied().unwrap_or(0);
        let mut image = RgbaImage::new(width, height);
        image.fill([index.saturating_mul(50), 10, 20, 255]);
        Ok(image)
    }
}

#[test]
fn animated_frames_webp_parses_and_uses_decode_fallback() {
    let root = temp_asset_root("webp");
    let webp = test_png::encode_webp_animation(16, 16, 3);
    write_asset(&root, "spark.webp", &webp);
    let manifest = manifest_with(
        AvatarFormat::AnimatedFrames {
            container: AnimatedContainer::Webp,
            asset_path: "spark.webp".into(),
            fps: 10,
            loop_mode: LoopMode::Loop,
        },
        16,
    );

    let mut fallback = AnimatedFramesRenderer::new();
    fallback.load(&manifest, &root).expect("load webp fallback");
    assert_eq!(fallback.container(), Some(AnimatedContainer::Webp));
    assert_eq!(fallback.frame_count(), 3);
    let first = fallback.next_frame(0).expect("webp fallback frame 0");
    let second = fallback.next_frame(100).expect("webp fallback frame 1");
    assert!(has_visible_pixel(&first));
    assert_ne!(first.rgba_pixels, second.rgba_pixels);

    let mut decoded = AnimatedFramesRenderer::new();
    decoded.set_webp_decoder(Box::new(IndexedWebpDecoder));
    decoded.load(&manifest, &root).expect("load webp decoded");
    let d0 = decoded.next_frame(0).expect("decoded frame 0");
    assert_eq!(&d0.rgba_pixels[0..4], &[0, 10, 20, 255]);
    let d1 = decoded.next_frame(100).expect("decoded frame 1");
    assert_eq!(&d1.rgba_pixels[0..4], &[50, 10, 20, 255]);
    let d2 = decoded.next_frame(100).expect("decoded frame 2");
    assert_eq!(&d2.rgba_pixels[0..4], &[100, 10, 20, 255]);

    let (w, h, frames) =
        crate::renderers::animated_frames::webp_frame_metadata(&webp).expect("metadata");
    assert_eq!((w, h, frames.len()), (16, 16, 3));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn vector_lottie_parses_animates_and_reports_backend() {
    let root = temp_asset_root("lottie");
    write_asset(&root, "anim.json", minimal_lottie_json().as_bytes());
    let manifest = manifest_with(
        AvatarFormat::VectorLottie {
            lottie_path: "anim.json".into(),
            renderer_hint: LottieRendererHint::Canvas,
        },
        40,
    );
    let mut renderer = VectorLottieRenderer::new();
    renderer.load(&manifest, &root).expect("load lottie");
    assert_eq!(renderer.supported_format(), "vector_lottie");
    assert_eq!(renderer.duration_ms(), 1000);
    assert!(renderer.renderer_hint().is_some());
    #[cfg(feature = "velato")]
    assert_eq!(renderer.backend(), "velato");
    #[cfg(not(feature = "velato"))]
    assert_eq!(renderer.backend(), "vector-fallback");

    let frame0 = renderer.next_frame(0).expect("lottie frame 0");
    assert_eq!(frame0.width, 40);
    assert_eq!(frame0.height, 40);
    assert!(has_visible_pixel(&frame0));
    // Center pixel is filled by the ellipse.
    let center_idx = (20 * 40 + 20) * 4;
    assert!(frame0.rgba_pixels[center_idx + 3] > 0);
    let frame_later = renderer.next_frame(500).expect("lottie frame 500ms");
    assert_ne!(frame0.rgba_pixels, frame_later.rgba_pixels);
    renderer
        .set_state(AvatarState::Success)
        .expect("success state");
    let tinted = renderer.next_frame(0).expect("tinted frame");
    assert_ne!(tinted.rgba_pixels, frame0.rgba_pixels);

    // Missing and malformed assets are surfaced cleanly.
    let missing = manifest_with(
        AvatarFormat::VectorLottie {
            lottie_path: "missing.json".into(),
            renderer_hint: LottieRendererHint::Svg,
        },
        40,
    );
    let mut bad = VectorLottieRenderer::new();
    assert!(bad.load(&missing, &root).is_err());
    write_asset(&root, "broken.json", b"{not json");
    let broken = manifest_with(
        AvatarFormat::VectorLottie {
            lottie_path: "broken.json".into(),
            renderer_hint: LottieRendererHint::Svg,
        },
        40,
    );
    assert!(bad.load(&broken, &root).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

struct SolidVrmBackend {
    seen: VrmScene,
}

impl VrmFrameBackend for SolidVrmBackend {
    fn backend_name(&self) -> &str {
        "test-vrm"
    }

    fn render(
        &mut self,
        scene: &VrmScene,
        _state: AvatarState,
        _time_ms: u64,
        width: u32,
        height: u32,
    ) -> CoreResult<RgbaImage> {
        self.seen = scene.clone();
        let mut image = RgbaImage::new(width, height);
        image.fill([1, 2, 3, 255]);
        Ok(image)
    }
}

#[test]
fn vrm_wgpu_module_parses_glb_and_delegates_backend() {
    let root = temp_asset_root("vrm");
    write_asset(&root, "model.vrm", &glb_bytes());
    let manifest = manifest_with(
        AvatarFormat::Vrm3d {
            vrm_path: "model.vrm".into(),
            spec_version: VrmSpecVersion::V1_0,
            spring_bones: true,
        },
        48,
    );
    let mut renderer = VrmWgpuRenderer::new();
    renderer.load(&manifest, &root).expect("load vrm");
    assert_eq!(renderer.supported_format(), "vrm_3d");
    #[cfg(feature = "vrm-wgpu")]
    assert_eq!(renderer.backend_name(), "wgpu-slot");
    #[cfg(not(feature = "vrm-wgpu"))]
    assert_eq!(renderer.backend_name(), "software-vrm");
    let scene = renderer.scene().expect("scene parsed").clone();
    assert!(scene.has_glb_header);
    assert_eq!(scene.mesh_count, 2);
    assert_eq!(scene.spec_version, "1.0");
    assert!(scene.spring_bones);
    let frame = renderer.next_frame(0).expect("vrm frame");
    assert_eq!(frame.width, 48);
    assert_eq!(frame.height, 48);
    assert!(has_visible_pixel(&frame));
    renderer
        .set_state(AvatarState::Success)
        .expect("success state");
    let frame2 = renderer.next_frame(16).expect("vrm frame 2");
    assert_ne!(frame.rgba_pixels, frame2.rgba_pixels);

    let mut custom = VrmWgpuRenderer::with_backend(Box::new(SolidVrmBackend {
        seen: VrmScene {
            source_path: String::new(),
            spec_version: String::new(),
            spring_bones: false,
            has_glb_header: false,
            mesh_count: 0,
        },
    }));
    custom.load(&manifest, &root).expect("load custom vrm");
    assert_eq!(custom.backend_name(), "test-vrm");
    let custom_frame = custom.next_frame(0).expect("custom frame");
    assert_eq!(&custom_frame.rgba_pixels[0..4], &[1, 2, 3, 255]);

    let mut software = SoftwareVrmBackend::new();
    let software_frame = software
        .render(&scene, AvatarState::Thinking, 250, 32, 32)
        .expect("software vrm");
    assert_eq!(software_frame.width, 32);
    assert_eq!(software.backend_name(), "software-vrm");
    let _ = std::fs::remove_dir_all(&root);
}

struct SlotTestBackend {
    cubism_version: u8,
    physics_enabled: bool,
}

impl Live2dBackend for SlotTestBackend {
    fn backend_name(&self) -> &str {
        "slot-test"
    }

    fn load(
        &mut self,
        model_json_path: &Path,
        cubism_version: u8,
        physics_enabled: bool,
    ) -> CoreResult<()> {
        if !model_json_path.is_file() {
            return Err(uiflow_core::CoreError::NotFound("model missing".into()));
        }
        self.cubism_version = cubism_version;
        self.physics_enabled = physics_enabled;
        Ok(())
    }

    fn render(
        &mut self,
        _state: AvatarState,
        _elapsed_ms: u64,
        width: u32,
        height: u32,
    ) -> CoreResult<RgbaImage> {
        let mut image = RgbaImage::new(width, height);
        image.fill([
            self.cubism_version,
            if self.physics_enabled { 1 } else { 0 },
            7,
            255,
        ]);
        Ok(image)
    }
}

#[test]
fn live2d_slot_adapter_uses_default_and_custom_backends() {
    let root = temp_asset_root("live2d");
    write_asset(&root, "echo.model3.json", b"{}");
    let manifest = manifest_with(
        AvatarFormat::Live2d {
            model_json_path: "echo.model3.json".into(),
            cubism_version: 4,
            physics_enabled: true,
        },
        32,
    );
    let mut renderer = Live2dSlotRenderer::new();
    renderer.load(&manifest, &root).expect("load live2d");
    assert_eq!(renderer.supported_format(), "live2d");
    assert_eq!(renderer.backend_name(), "software-live2d");
    assert_eq!(renderer.cubism_version(), 4);
    assert!(renderer.physics_enabled());
    let frame = renderer.next_frame(0).expect("live2d frame");
    assert_eq!(frame.width, 32);
    assert!(has_visible_pixel(&frame));
    renderer.set_state(AvatarState::Sleeping).expect("sleeping");

    let mut custom = Live2dSlotRenderer::with_backend(Box::new(SlotTestBackend {
        cubism_version: 0,
        physics_enabled: false,
    }));
    custom.load(&manifest, &root).expect("load custom live2d");
    assert_eq!(custom.backend_name(), "slot-test");
    let custom_frame = custom.next_frame(0).expect("custom frame");
    assert_eq!(&custom_frame.rgba_pixels[0..4], &[4, 1, 7, 255]);

    let mut software = SoftwareLive2dBackend::new();
    software
        .load(&root.join("echo.model3.json"), 5, false)
        .expect("software backend load");
    assert_eq!(software.cubism_version(), 5);
    assert!(!software.physics_enabled());

    let missing = manifest_with(
        AvatarFormat::Live2d {
            model_json_path: "missing.model3.json".into(),
            cubism_version: 4,
            physics_enabled: true,
        },
        32,
    );
    let mut missing_renderer = Live2dSlotRenderer::new();
    assert!(missing_renderer.load(&missing, &root).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn escalation_card_enables_only_card_hit_testing_and_reverts() {
    let mut controller = CompanionController::new().with_viewport(320, 240);
    assert_eq!(controller.interaction_mode(), InteractionMode::ClickThrough);
    assert!(controller.is_click_through());
    assert_eq!(controller.hit_test(10, 10), None);
    assert_eq!(controller.hit_test(160, 120), None);

    let layout = controller.show_escalation(escalation_request("req-1", 30));
    assert_eq!(
        controller.interaction_mode(),
        InteractionMode::EscalationCard(layout.card)
    );
    assert!(!controller.is_click_through());
    assert!(layout.approve.width > 0 && layout.approve.height > 0);
    assert!(layout.reject.width > 0 && layout.reject.height > 0);
    assert!(layout.card.contains(layout.approve.x, layout.approve.y));
    // Approve/reject rects are strictly inside the card and disjoint.
    assert!(layout.approve.x >= layout.card.x);
    assert!(layout.approve.right() <= layout.card.right());
    assert!(layout.reject.right() <= layout.card.right());
    assert!(!layout.approve.intersects(&layout.reject));

    let approve_center = (
        layout.approve.x + (layout.approve.width / 2) as i32,
        layout.approve.y + (layout.approve.height / 2) as i32,
    );
    let reject_center = (
        layout.reject.x + (layout.reject.width / 2) as i32,
        layout.reject.y + (layout.reject.height / 2) as i32,
    );
    assert_eq!(
        controller.hit_test(approve_center.0, approve_center.1),
        Some(HitTarget::Approve)
    );
    assert_eq!(
        controller.hit_test(reject_center.0, reject_center.1),
        Some(HitTarget::Reject)
    );
    // Inside card header is card body; outside the card passes through.
    assert_eq!(
        controller.hit_test(layout.card.x + 2, layout.card.y + 2),
        Some(HitTarget::CardBody)
    );
    assert_eq!(controller.hit_test(0, 0), None);
    assert_eq!(controller.hit_test(319, 0), None);

    // Clicking the card body does not resolve.
    assert_eq!(
        controller.resolve_click(layout.card.x + 2, layout.card.y + 2, "now"),
        None
    );
    assert!(controller.active_escalation().is_some());

    // Approve resolves and immediately returns the overlay to click-through.
    let resolution = controller
        .resolve_click(approve_center.0, approve_center.1, "2026-12-25T16:00:00Z")
        .expect("approve resolves");
    assert_eq!(resolution.outcome, EscalationOutcome::Approved);
    assert!(resolution.response.approved);
    assert_eq!(resolution.response.request_id, "req-1");
    assert_eq!(
        resolution.response.responded_at_rfc3339,
        "2026-12-25T16:00:00Z"
    );
    assert_eq!(controller.interaction_mode(), InteractionMode::ClickThrough);
    assert!(controller.is_click_through());
    assert!(controller.active_escalation().is_none());
    assert_eq!(
        controller.hit_test(approve_center.0, approve_center.1),
        None
    );
    assert_eq!(
        controller.resolve_escalation(
            EscalationAction::Approve,
            "user",
            None,
            "2026-12-25T16:00:01Z"
        ),
        None
    );

    // Reject path.
    let layout = controller.show_escalation(escalation_request("req-2", 30));
    let reject_center = (
        layout.reject.x + (layout.reject.width / 2) as i32,
        layout.reject.y + (layout.reject.height / 2) as i32,
    );
    let rejected = controller
        .resolve_click(reject_center.0, reject_center.1, "2026-12-25T16:01:00Z")
        .expect("reject resolves");
    assert_eq!(rejected.outcome, EscalationOutcome::Rejected);
    assert!(!rejected.response.approved);
    assert_eq!(controller.interaction_mode(), InteractionMode::ClickThrough);
}

#[test]
fn escalation_card_timeout_and_dismiss_revert_click_through() {
    let mut controller = CompanionController::new().with_viewport(320, 240);
    controller.show_escalation(escalation_request("req-timeout", 1));
    assert!(controller.hit_test(20, 20).is_some() || controller.hit_test(160, 200).is_some());
    assert_eq!(
        controller.tick_escalation(500, "2026-12-25T16:00:00Z"),
        None
    );
    assert!(controller.active_escalation().is_some());
    let timed_out = controller
        .tick_escalation(500, "2026-12-25T16:00:01Z")
        .expect("timeout resolves");
    assert_eq!(timed_out.outcome, EscalationOutcome::TimedOut);
    assert!(!timed_out.response.approved);
    assert_eq!(controller.interaction_mode(), InteractionMode::ClickThrough);
    assert!(controller.active_escalation().is_none());

    controller.show_escalation(escalation_request("req-dismiss", 30));
    let dismissed = controller
        .dismiss_escalation("2026-12-25T16:02:00Z")
        .expect("dismiss resolves");
    assert_eq!(dismissed.outcome, EscalationOutcome::Dismissed);
    assert_eq!(controller.interaction_mode(), InteractionMode::ClickThrough);

    // Standalone card behavior.
    let mut card = EscalationCard::new(escalation_request("req-standalone", 5), 320, 240);
    assert!(card.is_active());
    assert_eq!(card.timeout_ms(), 5000);
    let layout = card.layout();
    let approve = (
        layout.approve.x + (layout.approve.width / 2) as i32,
        layout.approve.y + (layout.approve.height / 2) as i32,
    );
    let resolution = card
        .resolve(
            EscalationAction::Approve,
            "operator",
            Some("looks good".into()),
            "2026-12-25T16:03:00Z",
        )
        .expect("resolve");
    assert!(resolution.response.approved);
    assert_eq!(resolution.response.responder, "operator");
    assert_eq!(resolution.response.note.as_deref(), Some("looks good"));
    assert!(!card.is_active());
    assert_eq!(card.hit_test(approve.0, approve.1), None);
    assert_eq!(card.interaction_mode(), InteractionMode::ClickThrough);
    card.relayout(640, 480);
    assert!(card.layout().card.width <= 340);
}

#[test]
fn layout_stays_inside_small_viewports() {
    for (w, h) in [(64u32, 64u32), (160, 160), (320, 240), (800, 600)] {
        let layout = EscalationCardLayout::compute(w, h);
        assert!(layout.card.x >= 0 && layout.card.y >= 0);
        assert!(layout.card.right() <= w as i32);
        assert!(layout.card.bottom() <= h as i32);
        assert!(layout.approve.right() <= layout.card.right());
        assert!(layout.reject.right() <= layout.card.right());
        assert!(layout.approve.bottom() <= layout.card.bottom());
    }
    let rect = WidgetRect::new(-5, -5, 20, 20);
    let clamped = rect.clamp_to(10, 10);
    assert_eq!(clamped, WidgetRect::new(0, 0, 10, 10));
    assert!(WidgetRect::new(0, 0, 5, 5).intersects(&WidgetRect::new(4, 4, 5, 5)));
    assert!(!WidgetRect::new(0, 0, 5, 5).intersects(&WidgetRect::new(5, 5, 5, 5)));
}

#[test]
fn controller_composites_card_and_reverts_after_resolution() {
    let root = temp_asset_root("controller");
    write_asset(&root, "sheet.png", &petdex_sheet_png());
    let manifest = manifest_with(
        AvatarFormat::SpriteSheet8x9 {
            sheet_path: "sheet.png".into(),
            columns: 8,
            rows: 9,
            frame_width: 8,
            frame_height: 8,
            fps: 10,
        },
        8,
    );
    let mut controller = CompanionController::new().with_viewport(320, 240);
    let kind = controller
        .load_avatar(&manifest, &root)
        .expect("controller loads avatar");
    assert_eq!(kind, RendererKind::Sprite2d);
    assert_eq!(controller.active_format(), "sprite_sheet_8x9");
    assert_eq!(controller.renderer_kind(), Some(RendererKind::Sprite2d));

    let base_frame = controller.render_next(0).expect("frame").expect("awake");
    assert_eq!((base_frame.width, base_frame.height), (320, 240));
    assert!(base_frame.active_card.is_none());
    // Avatar is bottom-centered.
    let avatar_pixel_idx = ((240 - 8 + 4) * 320 + 160) * 4;
    assert_eq!(base_frame.rgba_pixels[avatar_pixel_idx + 3], 255);

    let layout = controller.show_escalation(escalation_request("req-overlay", 30));
    let card_frame = controller.render_next(0).expect("frame").expect("awake");
    assert_eq!(card_frame.active_card, Some(layout));
    let card_pixel_idx = ((layout.approve.y + (layout.approve.height / 2) as i32) * 320
        + layout.approve.x
        + (layout.approve.width / 2) as i32) as usize
        * 4;
    assert_ne!(
        base_frame.rgba_pixels[card_pixel_idx..card_pixel_idx + 4],
        card_frame.rgba_pixels[card_pixel_idx..card_pixel_idx + 4]
    );

    // Clicking outside the card does not resolve or change interaction mode.
    assert_eq!(controller.resolve_click(0, 0, "2026-12-25T16:04:00Z"), None);
    assert!(!controller.is_click_through());

    let approve = (
        layout.approve.x + (layout.approve.width / 2) as i32,
        layout.approve.y + (layout.approve.height / 2) as i32,
    );
    let resolution = controller
        .resolve_click(approve.0, approve.1, "2026-12-25T16:04:01Z")
        .expect("approve resolves");
    assert_eq!(resolution.outcome, EscalationOutcome::Approved);
    assert!(controller.is_click_through());
    let after = controller.render_next(0).expect("frame").expect("awake");
    assert!(after.active_card.is_none());
    assert_eq!(
        after.rgba_pixels[card_pixel_idx..card_pixel_idx + 4],
        base_frame.rgba_pixels[card_pixel_idx..card_pixel_idx + 4]
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn zero_idle_power_mode_halts_timers_and_frames() {
    let root = temp_asset_root("power");
    write_asset(&root, "sheet.png", &petdex_sheet_png());
    let manifest = manifest_with(
        AvatarFormat::SpriteSheet8x9 {
            sheet_path: "sheet.png".into(),
            columns: 8,
            rows: 9,
            frame_width: 8,
            frame_height: 8,
            fps: 10,
        },
        8,
    );
    let mut controller = CompanionController::new().with_viewport(64, 64);
    controller
        .load_avatar(&manifest, &root)
        .expect("load avatar");
    let frame_before = controller.render_next(0).expect("frame").expect("awake");
    assert!(!controller.is_suspended());

    assert!(controller.set_suspended(true));
    assert!(!controller.set_suspended(true));
    assert!(controller.is_suspended());
    // Suspended: no frame produced, no animation advance, event loop waits.
    assert!(controller
        .render_next(5_000)
        .expect("suspended ok")
        .is_none());
    assert!(matches!(
        controller.control_flow(Instant::now()),
        ControlFlow::Wait
    ));
    assert!(!controller.should_render(Instant::now()));

    // Resume: frame is identical because no animation time elapsed while idle.
    assert!(controller.set_suspended(false));
    let frame_after = controller.render_next(0).expect("frame").expect("awake");
    assert_eq!(frame_before.rgba_pixels, frame_after.rgba_pixels);
    assert!(matches!(
        controller.control_flow(Instant::now()),
        ControlFlow::WaitUntil(_)
    ));

    // Standalone power manager scheduling.
    let now = Instant::now();
    let mut power = PowerManager::new(16);
    assert!(power.should_render(now));
    assert!(matches!(power.control_flow(now), ControlFlow::WaitUntil(_)));
    power.record_frame(now, Duration::from_millis(33));
    assert_eq!(power.next_deadline(), Some(now + Duration::from_millis(33)));
    assert!(!power.should_render(now));
    assert!(power.should_render(now + Duration::from_millis(33)));
    power.set_suspended(true);
    assert!(power.next_deadline().is_none());
    assert!(!power.should_render(now + Duration::from_secs(10)));
    assert!(matches!(power.control_flow(now), ControlFlow::Wait));
    power.record_frame(now, Duration::from_millis(33));
    assert!(power.next_deadline().is_none());
    power.set_suspended(false);
    power.schedule_next(now);
    assert_eq!(power.next_deadline(), Some(now + Duration::from_millis(16)));

    // Workspace focus tracker: any focused coding window keeps the overlay awake.
    let mut tracker = CodingWindowTracker::new();
    assert!(tracker.should_suspend());
    assert!(controller.apply_workspace_tracker(&tracker));
    assert!(controller.is_suspended());
    tracker.report("terminal-1", WindowActivity::VisibleUnfocused);
    assert!(tracker.should_suspend());
    tracker.report("editor-1", WindowActivity::Minimized);
    assert!(tracker.should_suspend());
    tracker.report("editor-1", WindowActivity::Focused);
    assert!(!tracker.should_suspend());
    assert_eq!(tracker.focused_count(), 1);
    assert_eq!(tracker.active_count(), 2);
    assert!(controller.apply_workspace_tracker(&tracker));
    assert!(!controller.is_suspended());
    tracker.report("editor-1", WindowActivity::Minimized);
    assert!(tracker.should_suspend());
    assert!(controller.apply_workspace_tracker(&tracker));
    assert!(controller.is_suspended());
    tracker.remove("terminal-1");
    tracker.report("editor-1", WindowActivity::Closed);
    assert_eq!(tracker.active_count(), 0);
    assert!(tracker.should_suspend());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn manifest_json_loader_matches_frozen_contract() {
    let json = r#"{
      "schema_version": "1.0.0",
      "id": "live2d-echo",
      "name": "Echo",
      "author": "FormaDeck Team",
      "version": "1.0.0",
      "license": "Apache-2.0",
      "format": {
        "type": "live2d",
        "model_json_path": "avatars/echo/echo.model3.json",
        "cubism_version": 4,
        "physics_enabled": true
      },
      "states": ["idle", "working", "waiting_approval"],
      "hit_box": {"width": 128, "height": 128, "anchor_x": 0.5, "anchor_y": 1.0},
      "integrity": {"sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}
    }"#;
    let manifest = parse_avatar_manifest_json(json).expect("manifest parses");
    assert_eq!(manifest.id, "live2d-echo");
    assert_eq!(manifest.states.len(), 3);
    assert!(matches!(
        manifest.format,
        AvatarFormat::Live2d {
            cubism_version: 4,
            physics_enabled: true,
            ..
        }
    ));
    assert_eq!(manifest.integrity.signature_ed25519, None);
    assert!(parse_avatar_manifest_json("{}").is_err());
}

#[test]
fn platform_window_plans_cover_all_oses() {
    // Windows layered/click-through/tool/no-activate style bits.
    let windows_style = platform::windows::compute_extended_style(0, true);
    assert_ne!(windows_style & platform::windows::WS_EX_LAYERED, 0);
    assert_ne!(windows_style & platform::windows::WS_EX_TRANSPARENT, 0);
    assert_ne!(windows_style & platform::windows::WS_EX_TOOLWINDOW, 0);
    assert_ne!(windows_style & platform::windows::WS_EX_NOACTIVATE, 0);
    assert_eq!(
        platform::windows::compute_extended_style(windows_style, false)
            & platform::windows::WS_EX_TRANSPARENT,
        0
    );
    let rect = WidgetRect::new(12, 20, 120, 48);
    assert_eq!(
        platform::windows::region_bounds(Some(rect)),
        Some((12, 20, 132, 68))
    );

    // macOS floating + full-screen auxiliary flags.
    let mac = platform::macos::behavior_for(true, true);
    assert!(mac.ignores_mouse_events);
    assert_eq!(mac.window_level, platform::macos::NSFLOATING_WINDOW_LEVEL);
    assert_ne!(
        mac.collection_behavior
            & platform::macos::NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES,
        0
    );
    assert_ne!(
        mac.collection_behavior
            & platform::macos::NS_WINDOW_COLLECTION_BEHAVIOR_FULL_SCREEN_AUXILIARY,
        0
    );

    // Linux X11 input shape + Wayland layer-shell abstraction.
    assert!(platform::linux::x11_input_rectangles(
        platform::linux::X11InputShapePlan::click_through()
    )
    .is_empty());
    assert_eq!(
        platform::linux::x11_input_rectangles(platform::linux::X11InputShapePlan::card(rect)),
        vec![[12, 20, 120, 48]]
    );
    let layer = platform::linux::LayerShellConfig::default();
    assert_eq!(layer.layer, "overlay");
    assert!(layer.plan_for(None).click_through);
    assert!(!layer.plan_for(Some(rect)).click_through);
}
