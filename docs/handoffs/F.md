# Agent F Handoff — `uiflow-overlay` (`feat/w1-overlay`)

Owned paths changed: `crates/uiflow-overlay/**`, `docs/handoffs/F.md`.
No frozen files were touched (`uiflow-core`, `schemas/`, root `Cargo.toml`, `Cargo.lock`,
`rust-toolchain.toml`, `.github/workflows/ci.yml`, `crates/uiflow-adapters/src/lib.rs`).
No new external dependencies were added (features `velato` and `vrm-wgpu` are compile-time
switches with no new crates), so the frozen lockfile is unchanged.

---

## (a) Public entrypoints / constructors for Wave 2 (`uiflow-app`, `uiflow-studio`)

### 1. Renderer dispatch (`AvatarRenderer` implementation)

```rust
use uiflow_overlay::{RendererDispatch, RendererKind, SoftwareAvatarRenderer};
use uiflow_core::{AvatarManifest, AvatarRenderer};

let mut renderer = RendererDispatch::new(); // or SoftwareAvatarRenderer::new()
let kind: RendererKind = renderer.load_manifest(&manifest, &asset_root)?;
renderer.set_state(AvatarState::Working)?;
let frame: AvatarFrame = renderer.next_frame(16)?;
```

- `RendererDispatch` / `SoftwareAvatarRenderer` implement frozen `uiflow_core::AvatarRenderer`
  (`supported_format`, `load`, `set_state`, `next_frame`) and route all 6 Avatar Model Hub formats:
  - `RendererKind::Sprite2d` → `PetdexSpriteRenderer::new()` (`sprite_sheet_8x9`, 8×9 grid, PNG sheet decoded natively)
  - `RendererKind::Clawd` → `ClawdRenderer::new()` (`clawd_theme`, procedural state frames; palette from `palette_variant` + optional JSON `body_color` / `accent_color`)
  - `RendererKind::AnimatedFrames` → `AnimatedFramesRenderer::new()` (`animated_frames`; APNG natively decoded, WebP RIFF/ANIM/ANMF metadata parsed)
  - `RendererKind::VectorLottie` → `VectorLottieRenderer::new()` (`vector_lottie`, pure-Rust Lottie shape/keyframe fallback; feature `velato` exposes `renderers::vector_lottie::velato_backend` / `backend_name() == "velato"`)
  - `RendererKind::VrmWgpu` → `VrmWgpuRenderer::new()` (`vrm_3d`, GLB header/JSON chunk scene inspection + CPU projection; feature `vrm-wgpu` enables `renderers::vrm_wgpu::wgpu_slot` pipeline descriptor/backend slot)
  - `RendererKind::Live2d` → `Live2dSlotRenderer::new()` (`live2d`, trait-adapter slot around `Live2dBackend`)
- `renderer_kind_for_format(&AvatarFormat) -> RendererKind` is exported.
- `AnimatedFramesRenderer::from_frames(frames, delays_ms, loop_mode)` and
  `AnimatedFramesRenderer::set_webp_decoder(Box<dyn WebpFrameDecoder>)` let Wave 2 inject a
  decoded frame list / `image`/`libwebp` VP8 decoder. Without an injected decoder, WebP
  animations render deterministic procedural fallback frames (container metadata/frame timing is
  still honored; a `tracing::warn!` is emitted).
- `VrmWgpuRenderer::with_backend(Box<dyn VrmFrameBackend>)` and
  `Live2dSlotRenderer::with_backend(Box<dyn Live2dBackend>)` allow custom GPU/Cubism slots.
- Public per-format renderers/types: `PetdexSpriteRenderer`, `ClawdRenderer`,
  `AnimatedFramesRenderer`, `WebpFrameDecoder`, `VectorLottieRenderer`, `VrmWgpuRenderer`,
  `VrmFrameBackend`, `SoftwareVrmBackend`, `VrmScene`, `Live2dSlotRenderer`, `Live2dBackend`,
  `SoftwareLive2dBackend`.
- Internal, dependency-free PNG/APNG decoder + RIFF/WebP parser live in
  `uiflow_overlay::renderers::image_io` (`RgbaImage`, `decode_png`, `decode_apng`, `parse_webp`,
  `WebpAnimation`, `WebpFrame`).

### 2. Overlay runtime / handle (winit 0.30 + softbuffer 0.4)

```rust
use uiflow_overlay::{OverlayRuntime, OverlayWindowConfig, CompanionController, run_overlay};

let config = OverlayWindowConfig::default()
    .with_size(160, 160)
    .with_anchor(CompanionAnchor::BottomRight, 16)
    .with_click_through(true);
config.validate()?;

let (runtime, handle) = OverlayRuntime::new(config, CompanionController::new())?;
// Spawn runtime.run() on the main thread (winit requirement); drive from workers via handle:
handle.load_avatar(manifest, asset_root)?;
handle.set_state(AvatarState::Working)?;
handle.set_suspended(true)?; // Zero-Idle: ControlFlow::Wait, no frames rendered
handle.show_escalation(request)?;
handle.resolve_escalation(EscalationAction::Approve, "operator", None, utc_now_rfc3339())?;
handle.shutdown()?;
```

- `OverlayRuntime::new(config, controller) -> CoreResult<(OverlayRuntime, OverlayHandle)>`
- `OverlayRuntime::run(self) -> CoreResult<()>`
- `run_overlay(config, controller) -> CoreResult<()>` (blocking convenience runner)
- `OverlayHandle` (Clone): `set_state`, `set_suspended`, `load_avatar`, `show_escalation`,
  `resolve_escalation`, `dismiss_escalation`, `request_redraw`, `shutdown`
- `OverlayCommand` is the underlying `EventLoopProxy` message enum for custom integrations.
- `OverlayWindowConfig` (Default + builders `with_size`, `with_anchor`, `with_click_through`,
  `with_always_on_top`, `with_opacity`, `logical_size`, `window_level`, `validate`):
  default is 160×160, transparent, always-on-top, click-through, bottom-right anchor,
  `margin_logical = 16`, `opacity = 0.95`.
- `rgba_to_softbuffer([r, g, b, a]) -> u32` converts frames to softbuffer's `0x00RRGGBB` layout.
- `utc_now_rfc3339()` / `format_unix_rfc3339(secs)` provide timestamps without clock crates.

### 3. Headless controller (embedded mode / tests)

`CompanionController::new()`, `with_config`, `with_viewport`, `set_config`, `set_viewport`:
- `load_avatar(&manifest, asset_root) -> CoreResult<RendererKind>`
- `load_avatar_json(&manifest_json, asset_root) -> CoreResult<RendererKind>` (uses
  `parse_avatar_manifest_json`; no direct `serde_json` dependency)
- `set_state(AvatarState)`, `state()`, `active_format()`, `renderer_kind()`
- `set_suspended(bool) -> bool`, `is_suspended()`
- `apply_workspace_tracker(&CodingWindowTracker) -> bool`
- `show_escalation(request) -> EscalationCardLayout`, `active_escalation()`,
  `active_escalation_layout()`, `interaction_mode()`, `is_click_through()`, `hit_test(x, y)`
- `resolve_escalation(action, responder, note, responded_at_rfc3339)`,
  `resolve_click(x, y, responded_at_rfc3339)`, `dismiss_escalation(responded_at_rfc3339)`,
  `tick_escalation(delta_ms, now_rfc3339)`
- `render_next(delta_ms) -> CoreResult<Option<OverlayFrame>>` (`Ok(None)` while suspended; no
  animation time advances), `render_once(delta_ms) -> CoreResult<OverlayFrame>` (event-driven
  one-shot frame while suspended, e.g. escalation toast)
- Scheduling: `control_flow(now) -> winit::event_loop::ControlFlow`, `should_render(now)`,
  `record_frame(now, frame_duration_ms)`, `power()` / `power_mut()`.
- `OverlayFrame { width, height, rgba_pixels, duration_ms, active_card }` with
  `into_avatar_frame()`.

### 4. Escalation card (HOOTL)

- `EscalationCard::new(request, viewport_w, viewport_h)`, `layout()`,
  `EscalationCardLayout::compute(w, h)` (pure geometry; `card` / `approve` / `reject` `WidgetRect`s),
  `hit_test(x, y) -> Option<HitTarget>` (`Approve` / `Reject` / `CardBody`),
  `interaction_mode() -> InteractionMode`, `resolve(...)`, `dismiss(...)`,
  `tick(delta_ms, now_rfc3339)`, `draw(&mut RgbaImage)`.
- Interaction contract: `InteractionMode::ClickThrough` whenever no card is active;
  `InteractionMode::EscalationCard(card_rect)` only while active. Resolving/dismissing/timing out
  clears the card synchronously so `interaction_mode()` immediately returns `ClickThrough`.
- `platform::apply_interaction_mode(window, mode)` applies the OS hit-testing state
  (full click-through vs card-rect-only region).

### 5. Zero-Idle Power Mode

- `PowerManager::new(frame_interval_ms)`, `set_suspended(bool) -> bool`, `is_suspended()`,
  `control_flow(now) -> ControlFlow` (`ControlFlow::Wait` while suspended,
  `ControlFlow::WaitUntil(deadline)` while active), `should_render(now)`,
  `record_frame(now, Duration)`, `schedule_next(now)`, `request_immediate_frame()`,
  `clear_deadline()`, `frame_interval()`, `set_frame_interval_ms(ms)`.
- `CodingWindowTracker` / `WindowActivity { Focused, VisibleUnfocused, Minimized, Closed }`:
  `report(id, activity)`, `remove(id)`, `focused_count()`, `active_count()`,
  `should_suspend()` (true when no coding window is `Focused`), `activity_of(id)`.
- `CompanionController::apply_workspace_tracker(&tracker)` suspends/resumes automatically.

### 6. Platform / cross-OS click-through

- High-level: `apply_initial_attributes(&window, &config)`, `apply_interaction_mode(&window, mode)`,
  `set_click_through(&window, bool)`, `set_interactive_region(&window, Option<WidgetRect>)`,
  `anchor_window(&window, anchor, margin_logical)`.
- Pure/testable helpers: `compute_anchor_position(work_area, w, h, anchor, margin_physical)`,
  `logical_margin_to_physical(margin_logical, dpi_scale)`, `PhysicalRect`.
  - **Windows**: `platform::windows::{compute_extended_style, region_bounds, opacity_to_alpha,
    work_area_from_rects}`; sets `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW |
    WS_EX_NOACTIVATE` (clears `WS_EX_TRANSPARENT` + applies `SetWindowRgn` card rect when a card is
    active; clears region and restores `WS_EX_TRANSPARENT` on resolution). DPI-aware work-area
    anchoring uses `MonitorFromWindow` + `GetMonitorInfoW` (`rcWork`) with physical-pixel placement.
  - **macOS**: `platform::macos::{behavior_for, MacWindowBehavior, NSFLOATING_WINDOW_LEVEL,
    NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES,
    NS_WINDOW_COLLECTION_BEHAVIOR_FULL_SCREEN_AUXILIARY}`; sets `ignoresMouseEvents`, floating
    level, `canJoinAllSpaces | fullScreenAuxiliary`, shadow off via AppKit runtime.
  - **Linux**: `platform::linux::{X11InputShapePlan, x11_input_rectangles, LayerShellConfig,
    LayerShellPlan, WaylandLayerShell, LinuxDisplayServer, detect_display_server}`; X11 applies
    `XShapeCombineRectangles` on `ShapeInput` (empty = click-through, card rect = interactive);
    Wayland uses layer-shell abstraction + winit `set_cursor_hittest` fallback.
- Known platform note: exact sub-window region clipping is native on Windows (`SetWindowRgn`) and
  X11 (XShape); on macOS/Wayland the window stops ignoring mouse events while a card is active and
  the overlay event loop filters clicks with `CompanionController::hit_test` (only Approve/Reject
  resolve; outside-card clicks are ignored). When the card resolves, click-through is restored
  immediately via `set_click_through(true)`.

---

## (b) Test summary

VERIFY commands run on Windows (rustc 1.101 stable):

```
cargo test -p uiflow-overlay          # 37 passed, 0 failed
cargo clippy -p uiflow-overlay -- -D warnings                 # 0 warnings, exit 0
cargo clippy -p uiflow-overlay --all-targets -- -D warnings   # 0 warnings, exit 0
cargo test -p uiflow-overlay --all-features                   # 37 passed, 0 failed
cargo clippy -p uiflow-overlay --all-features --all-targets -- -D warnings  # 0 warnings
```

Coverage:
- Dispatch loads all 6 Avatar Model Hub formats from fixtures with visible frames across states.
- `sprite_2d`: Petdex 8×9 cell selection, state→row mapping, fps timing/delta accumulation,
  path traversal rejection; Clawd palette parsing + state frame rendering/differences.
- `animated_frames`: APNG decode + `Loop` / `Once` / `PingPong` timing; WebP RIFF metadata parse,
  procedural fallback animation, injected `WebpFrameDecoder` path; `from_frames`.
- `vector_lottie`: Lottie JSON parse, keyframe animation, ellipse/rect/polygon rendering,
  state tinting, missing/malformed asset errors, backend name (default and `velato` feature).
- `vrm_wgpu`: GLB header + JSON mesh-count inspection, default/custom `VrmFrameBackend`
  delegation, feature backend name; `live2d_slot`: default software backend + custom slot
  delegation/args propagation + missing model error.
- Image plumbing: stored/fixed-Huffman DEFLATE inflate, PNG CRC validation + roundtrip,
  APNG roundtrip delays, WebP container metadata, RGBA blend/scale.
- Escalation: full click-through before card, strict Approve/Reject/CardBody hit-testing while
  active, pass-through outside card, immediate revert to `ClickThrough` after approve/reject/
  timeout/dismiss, card layout inside small/large viewports, compositing onto controller frames.
- Zero-Idle: `set_suspended(true)` returns `ControlFlow::Wait`, `render_next` returns `None` and
  animation time does not advance; resume restores frames; `CodingWindowTracker` focus/minimized/
  closed transitions suspend/resume the controller.
- Platform pure plans: Windows style bits/region bounds/opacity/work area, macOS floating/
  collection flags, Linux X11 shape rectangles + Wayland layer-shell plan, DPI-aware anchoring;
  manifest JSON loader; RFC3339 formatter.

---

## (c) NEON_INTEGRATION_NOTES

- No changes requested in `uiflow-core`; frozen traits/types were used directly.
- Local helpers kept inside this crate (candidates if `uiflow-core` ever wants shared utilities):
  - `uiflow_overlay::parse_avatar_manifest_json` — dependency-free `AvatarManifest` JSON parser
    (avoids adding `serde_json` as a direct `uiflow-overlay` dependency and keeps `Cargo.lock`
    frozen). Wave 2 can use its own `serde_json` and call `RendererDispatch`/`CompanionController`
    directly.
  - `WidgetRect`, `EscalationCardLayout::compute` — overlay client-coordinate geometry shared by
    controller hit-testing, rendering, and OS region clipping.
  - `CodingWindowTracker` / `WindowActivity` — Wave 2 app should report focus/minimize state of
    coding terminals/editors/agents so Zero-Idle can suspend automatically; alternatively call
    `OverlayHandle::set_suspended(true/false)` from existing workspace tracking.
  - `WebpFrameDecoder`, `VrmFrameBackend`, `Live2dBackend` — trait slots for codecs/GPU/Cubism
    backends. Wave 2 `uiflow-app` can plug an `image`-crate WebP decoder or `wgpu` VRM backend
    without changing the overlay contract.
  - `renderers::image_io::{RgbaImage, decode_png, decode_apng, parse_webp}` — pure-Rust image
    utilities for asset previews/tests; no external process or shell invocation is used anywhere.
- Feature flags (default off, no extra crates): `velato` (advertise velato-compatible Lottie
  backend surface), `vrm-wgpu` (enable `wgpu_slot` pipeline descriptor + default slot backend
  name). Both compile cleanly with `--all-features`.
- Wave 2 wiring recommendation: run `OverlayRuntime` on the main thread; hold `OverlayHandle` in
  `uiflow-app`/Tauri state; call `handle.show_escalation(request)` when `uiflow-control` yields an
  `EscalationRequest`, then forward the returned `EscalationResolution.response` back as the
  `EscalationResponse`. Remember overlay default is full click-through; only an active card makes
  its rect interactive.
