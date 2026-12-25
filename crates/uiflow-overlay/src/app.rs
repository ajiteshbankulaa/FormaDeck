//! `winit` + `softbuffer` transparent click-through overlay runtime.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use softbuffer::{Context, Surface};
use uiflow_core::{AvatarManifest, AvatarState, CoreError, CoreResult, EscalationRequest};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::companion::{CompanionController, OverlayFrame};
use crate::escalation::EscalationAction;
use crate::window::OverlayWindowConfig;

/// Commands accepted by the running overlay event loop.
#[derive(Debug, Clone)]
pub enum OverlayCommand {
    SetState(AvatarState),
    SetSuspended(bool),
    LoadAvatar {
        manifest: Box<AvatarManifest>,
        asset_root: PathBuf,
    },
    ShowEscalation(Box<EscalationRequest>),
    ResolveEscalation {
        action: EscalationAction,
        responder: String,
        note: Option<String>,
        responded_at_rfc3339: String,
    },
    DismissEscalation {
        responded_at_rfc3339: String,
    },
    RequestRedraw,
    Shutdown,
}

/// Cheap cloneable handle for driving the overlay from the app, CLI, or Studio.
#[derive(Clone)]
pub struct OverlayHandle {
    proxy: EventLoopProxy<OverlayCommand>,
}

impl std::fmt::Debug for OverlayHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OverlayHandle")
    }
}

impl OverlayHandle {
    fn send(&self, command: OverlayCommand) -> CoreResult<()> {
        self.proxy
            .send_event(command)
            .map_err(|_| CoreError::Adapter {
                adapter: "overlay-window".into(),
                message: "overlay event loop is closed".into(),
            })
    }

    pub fn set_state(&self, state: AvatarState) -> CoreResult<()> {
        self.send(OverlayCommand::SetState(state))
    }

    pub fn set_suspended(&self, suspended: bool) -> CoreResult<()> {
        self.send(OverlayCommand::SetSuspended(suspended))
    }

    pub fn load_avatar(&self, manifest: AvatarManifest, asset_root: PathBuf) -> CoreResult<()> {
        self.send(OverlayCommand::LoadAvatar {
            manifest: Box::new(manifest),
            asset_root,
        })
    }

    pub fn show_escalation(&self, request: EscalationRequest) -> CoreResult<()> {
        self.send(OverlayCommand::ShowEscalation(Box::new(request)))
    }

    pub fn resolve_escalation(
        &self,
        action: EscalationAction,
        responder: impl Into<String>,
        note: Option<String>,
        responded_at_rfc3339: impl Into<String>,
    ) -> CoreResult<()> {
        self.send(OverlayCommand::ResolveEscalation {
            action,
            responder: responder.into(),
            note,
            responded_at_rfc3339: responded_at_rfc3339.into(),
        })
    }

    pub fn dismiss_escalation(&self, responded_at_rfc3339: impl Into<String>) -> CoreResult<()> {
        self.send(OverlayCommand::DismissEscalation {
            responded_at_rfc3339: responded_at_rfc3339.into(),
        })
    }

    pub fn request_redraw(&self) -> CoreResult<()> {
        self.send(OverlayCommand::RequestRedraw)
    }

    pub fn shutdown(&self) -> CoreResult<()> {
        self.send(OverlayCommand::Shutdown)
    }
}

/// Event loop + handle pair for embedding the overlay on the main thread.
pub struct OverlayRuntime {
    event_loop: EventLoop<OverlayCommand>,
    config: OverlayWindowConfig,
    controller: CompanionController,
}

impl OverlayRuntime {
    /// Create the winit event loop (must be called on the main thread) and a
    /// handle that can drive it from worker tasks.
    pub fn new(
        config: OverlayWindowConfig,
        controller: CompanionController,
    ) -> CoreResult<(Self, OverlayHandle)> {
        config.validate()?;
        let event_loop =
            EventLoop::with_user_event()
                .build()
                .map_err(|err| CoreError::Adapter {
                    adapter: "overlay-window".into(),
                    message: format!("failed to create event loop: {err}"),
                })?;
        let handle = OverlayHandle {
            proxy: event_loop.create_proxy(),
        };
        Ok((
            Self {
                event_loop,
                config,
                controller,
            },
            handle,
        ))
    }

    /// Run the overlay until shutdown.
    pub fn run(self) -> CoreResult<()> {
        let mut app = OverlayApp::new(self.config, self.controller);
        self.event_loop
            .run_app(&mut app)
            .map_err(|err| CoreError::Adapter {
                adapter: "overlay-window".into(),
                message: format!("overlay event loop failed: {err}"),
            })
    }
}

/// Convenience one-call runner.
pub fn run_overlay(config: OverlayWindowConfig, controller: CompanionController) -> CoreResult<()> {
    let (runtime, _handle) = OverlayRuntime::new(config, controller)?;
    runtime.run()
}

/// Convert one RGBA pixel into softbuffer's `0x00RRGGBB` layout.
pub fn rgba_to_softbuffer(pixel: [u8; 4]) -> u32 {
    ((pixel[0] as u32) << 16) | ((pixel[1] as u32) << 8) | (pixel[2] as u32)
}

/// UTC timestamp in RFC3339 form without external clock crates.
pub fn utc_now_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    format_unix_rfc3339(secs)
}

pub fn format_unix_rfc3339(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86_400);
    let secs_of_day = unix_secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    // Howard Hinnant's civil_from_days algorithm.
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

struct OverlayApp {
    config: OverlayWindowConfig,
    controller: CompanionController,
    window: Option<Arc<Window>>,
    context: Option<Context<Arc<Window>>>,
    surface: Option<Surface<Arc<Window>, Arc<Window>>>,
    last_frame_at: Option<Instant>,
    cursor_position: Option<PhysicalPosition<f64>>,
}

impl OverlayApp {
    fn new(config: OverlayWindowConfig, controller: CompanionController) -> Self {
        Self {
            config,
            controller,
            window: None,
            context: None,
            surface: None,
            last_frame_at: None,
            cursor_position: None,
        }
    }

    fn sync_interaction_mode(&self) -> CoreResult<()> {
        let mode = self.controller.interaction_mode();
        if let Some(window) = self.window.as_ref() {
            crate::platform::apply_interaction_mode(window.as_ref(), mode)?;
        }
        Ok(())
    }

    fn request_redraw(&self) {
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
    }

    fn draw(&mut self) {
        if self.window.is_none() {
            return;
        }
        let suspended = self.controller.is_suspended();
        let now = Instant::now();
        let delta_ms = if suspended {
            0
        } else {
            self.last_frame_at
                .map(|last| now.duration_since(last).as_millis().min(u32::MAX as u128) as u32)
                .unwrap_or(0)
        };
        let render_result = if suspended {
            self.controller.render_once(delta_ms).map(Some)
        } else {
            self.controller.render_next(delta_ms)
        };
        let frame = match render_result {
            Ok(Some(frame)) => frame,
            Ok(None) => return,
            Err(err) => {
                tracing::warn!(%err, "overlay frame render failed");
                self.defer_after_frame_error(now, suspended);
                return;
            }
        };
        if let Some(surface) = self.surface.as_mut() {
            if let Err(err) = present_frame(surface, &frame) {
                tracing::warn!(%err, "overlay softbuffer present failed");
                self.defer_after_frame_error(now, suspended);
                return;
            }
        }
        if !suspended {
            self.controller.record_frame(now, frame.duration_ms);
            self.last_frame_at = Some(now);
        } else {
            self.last_frame_at = None;
        }
    }

    /// After a render/present error, wait before retrying so a persistent
    /// failure cannot spin the event loop at full speed.
    fn defer_after_frame_error(&mut self, now: Instant, suspended: bool) {
        if suspended {
            return;
        }
        self.controller.record_frame(now, 500);
        self.last_frame_at = Some(now);
    }
}

fn present_frame(
    surface: &mut Surface<Arc<Window>, Arc<Window>>,
    frame: &OverlayFrame,
) -> CoreResult<()> {
    let width = NonZeroU32::new(frame.width.max(1))
        .ok_or_else(|| CoreError::Internal("invalid overlay frame width".into()))?;
    let height = NonZeroU32::new(frame.height.max(1))
        .ok_or_else(|| CoreError::Internal("invalid overlay frame height".into()))?;
    surface
        .resize(width, height)
        .map_err(|err| CoreError::Adapter {
            adapter: "overlay-softbuffer".into(),
            message: format!("surface resize failed: {err}"),
        })?;
    let mut buffer = surface.buffer_mut().map_err(|err| CoreError::Adapter {
        adapter: "overlay-softbuffer".into(),
        message: format!("buffer acquisition failed: {err}"),
    })?;
    let pixel_count = (width.get() as usize).saturating_mul(height.get() as usize);
    let source_pixels = frame.rgba_pixels.as_chunks::<4>().0;
    for (dst, src) in buffer
        .iter_mut()
        .zip(source_pixels.iter())
        .take(pixel_count)
    {
        *dst = rgba_to_softbuffer(*src);
    }
    buffer.present().map_err(|err| CoreError::Adapter {
        adapter: "overlay-softbuffer".into(),
        message: format!("present failed: {err}"),
    })
}

impl ApplicationHandler<OverlayCommand> for OverlayApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title(self.config.title.clone())
            .with_inner_size(self.config.logical_size())
            .with_resizable(false)
            .with_decorations(false)
            .with_transparent(true)
            .with_visible(false)
            .with_window_level(self.config.window_level());
        let native_window = match event_loop.create_window(attributes) {
            Ok(window) => window,
            Err(err) => {
                tracing::error!(%err, "failed to create overlay window");
                event_loop.exit();
                return;
            }
        };
        if let Err(err) = crate::platform::apply_initial_attributes(&native_window, &self.config) {
            tracing::warn!(%err, "failed to apply platform click-through attributes");
        }
        if let Err(err) = crate::platform::anchor_window(
            &native_window,
            self.config.anchor,
            self.config.margin_logical,
        ) {
            tracing::warn!(%err, "failed to anchor overlay window");
        }
        native_window.set_visible(true);
        let window = Arc::new(native_window);

        let context = match Context::new(window.clone()) {
            Ok(context) => context,
            Err(err) => {
                tracing::error!(%err, "failed to create softbuffer context");
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        let width = match NonZeroU32::new(size.width.max(1)) {
            Some(width) => width,
            None => {
                event_loop.exit();
                return;
            }
        };
        let height = match NonZeroU32::new(size.height.max(1)) {
            Some(height) => height,
            None => {
                event_loop.exit();
                return;
            }
        };
        let mut surface = match Surface::new(&context, window.clone()) {
            Ok(surface) => surface,
            Err(err) => {
                tracing::error!(%err, "failed to create softbuffer surface");
                event_loop.exit();
                return;
            }
        };
        if let Err(err) = surface.resize(width, height) {
            tracing::warn!(%err, "initial surface resize failed");
        }
        self.controller
            .set_viewport(size.width.max(1), size.height.max(1));
        self.context = Some(context);
        self.surface = Some(surface);
        self.window = Some(window);
        if let Err(err) = self.sync_interaction_mode() {
            tracing::warn!(%err, "failed to synchronize initial click-through mode");
        }
        if self.controller.is_suspended() {
            event_loop.set_control_flow(ControlFlow::Wait);
        } else {
            self.request_redraw();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: OverlayCommand) {
        match event {
            OverlayCommand::SetState(state) => {
                if let Err(err) = self.controller.set_state(state) {
                    tracing::warn!(%err, "set_state command failed");
                }
                self.request_redraw();
            }
            OverlayCommand::SetSuspended(suspended) => {
                self.controller.set_suspended(suspended);
                if suspended {
                    self.controller.power_mut().clear_deadline();
                    event_loop.set_control_flow(ControlFlow::Wait);
                } else {
                    self.last_frame_at = None;
                    self.request_redraw();
                }
            }
            OverlayCommand::LoadAvatar {
                manifest,
                asset_root,
            } => {
                if let Err(err) = self.controller.load_avatar(&manifest, &asset_root) {
                    tracing::warn!(%err, "load_avatar command failed");
                }
                self.request_redraw();
            }
            OverlayCommand::ShowEscalation(request) => {
                self.controller.show_escalation(*request);
                if let Err(err) = self.sync_interaction_mode() {
                    tracing::warn!(%err, "failed to enable escalation hit-testing");
                }
                // Render the toast immediately even if frame timers are suspended.
                self.request_redraw();
            }
            OverlayCommand::ResolveEscalation {
                action,
                responder,
                note,
                responded_at_rfc3339,
            } => {
                let resolved = self.controller.resolve_escalation(
                    action,
                    responder,
                    note,
                    responded_at_rfc3339,
                );
                if resolved.is_some() {
                    if let Err(err) = self.sync_interaction_mode() {
                        tracing::warn!(%err, "failed to revert to click-through");
                    }
                    self.request_redraw();
                }
            }
            OverlayCommand::DismissEscalation {
                responded_at_rfc3339,
            } => {
                if self
                    .controller
                    .dismiss_escalation(responded_at_rfc3339)
                    .is_some()
                {
                    if let Err(err) = self.sync_interaction_mode() {
                        tracing::warn!(%err, "failed to revert to click-through");
                    }
                    self.request_redraw();
                }
            }
            OverlayCommand::RequestRedraw => {
                self.request_redraw();
            }
            OverlayCommand::Shutdown => {
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(size) => {
                self.controller
                    .set_viewport(size.width.max(1), size.height.max(1));
                if let Some(surface) = self.surface.as_mut() {
                    if let (Some(w), Some(h)) =
                        (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
                    {
                        let _ = surface.resize(w, h);
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_position = Some(position);
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor_position = None;
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let Some(pos) = self.cursor_position else {
                    return;
                };
                let x = pos.x.round() as i32;
                let y = pos.y.round() as i32;
                if self.controller.hit_test(x, y).is_none() {
                    return;
                }
                let responded_at = utc_now_rfc3339();
                if self.controller.resolve_click(x, y, responded_at).is_some() {
                    if let Err(err) = self.sync_interaction_mode() {
                        tracing::warn!(%err, "failed to revert to click-through after click");
                    }
                    self.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.controller.is_suspended() {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        let now = Instant::now();
        match self.controller.control_flow(now) {
            ControlFlow::Wait => event_loop.set_control_flow(ControlFlow::Wait),
            ControlFlow::WaitUntil(deadline) => {
                if now >= deadline {
                    self.request_redraw();
                } else {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
                }
            }
            ControlFlow::Poll => {
                event_loop.set_control_flow(ControlFlow::Poll);
                self.request_redraw();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_maps_to_softbuffer_format() {
        assert_eq!(rgba_to_softbuffer([0x12, 0x34, 0x56, 0xFF]), 0x0012_3456);
        assert_eq!(rgba_to_softbuffer([0, 0, 0, 0]), 0);
    }

    #[test]
    fn rfc3339_formatter_matches_known_epoch() {
        assert_eq!(format_unix_rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_rfc3339(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
