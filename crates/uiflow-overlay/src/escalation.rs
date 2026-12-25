//! Interactive HOOTL escalation toast.
//!
//! The overlay stays fully click-through until an [`EscalationRequest`] card
//! is shown. Only the card rectangle becomes interactive, and the controller
//! reverts to full click-through the instant the card is resolved.

use uiflow_core::{EscalationRequest, EscalationResponse, EventSeverity};

use crate::renderers::image_io::RgbaImage;
use crate::renderers::raster::{
    draw_text, fill_rect, parse_hex_color, stroke_rect, text_width, truncate_text,
};

/// Rectangle in overlay client coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WidgetRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl WidgetRect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> i32 {
        self.x
            .saturating_add(self.width.min(i32::MAX as u32) as i32)
    }

    pub fn bottom(&self) -> i32 {
        self.y
            .saturating_add(self.height.min(i32::MAX as u32) as i32)
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.width > 0
            && self.height > 0
            && x >= self.x
            && y >= self.y
            && x < self.right()
            && y < self.bottom()
    }

    pub fn intersects(&self, other: &WidgetRect) -> bool {
        self.intersection(other).is_some()
    }

    pub fn intersection(&self, other: &WidgetRect) -> Option<WidgetRect> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if right <= left || bottom <= top {
            None
        } else {
            Some(WidgetRect {
                x: left,
                y: top,
                width: (right - left) as u32,
                height: (bottom - top) as u32,
            })
        }
    }

    /// Clamp this rectangle to a viewport of `(width, height)` pixels.
    pub fn clamp_to(&self, width: u32, height: u32) -> WidgetRect {
        let vw = width.min(i32::MAX as u32) as i32;
        let vh = height.min(i32::MAX as u32) as i32;
        let left = self.x.clamp(0, vw.max(0));
        let top = self.y.clamp(0, vh.max(0));
        let right = self.right().clamp(left, vw.max(0));
        let bottom = self.bottom().clamp(top, vh.max(0));
        WidgetRect {
            x: left,
            y: top,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EscalationCardLayout {
    pub card: WidgetRect,
    pub approve: WidgetRect,
    pub reject: WidgetRect,
}

impl EscalationCardLayout {
    /// Deterministic card geometry inside a viewport of `(window_width, window_height)`.
    pub fn compute(window_width: u32, window_height: u32) -> Self {
        let w = window_width.max(1);
        let h = window_height.max(1);
        let margin = (w / 32).clamp(3, 12);
        let card_w = w.saturating_sub(margin * 2).clamp(1, 340);
        let card_h = h.saturating_sub(margin * 2).clamp(1, 112);
        let x = ((w - card_w) / 2) as i32;
        let y = (h.saturating_sub(card_h + margin)) as i32;
        let padding = (card_w / 24).clamp(3, 8);
        let header_h = ((card_h * 28) / 100).max(1);
        let button_area_h = card_h.saturating_sub(header_h + padding * 2).max(1);
        let button_w = (card_w.saturating_sub(padding * 3) / 2).max(1);
        let button_y = y + (header_h + padding) as i32;
        let approve = WidgetRect::new(x + padding as i32, button_y, button_w, button_area_h);
        let reject_x = approve.right().saturating_add(padding as i32);
        let max_reject_w = (x + card_w as i32 - padding as i32)
            .saturating_sub(reject_x)
            .max(1) as u32;
        let reject = WidgetRect::new(
            reject_x,
            button_y,
            button_w.min(max_reject_w),
            button_area_h,
        );
        Self {
            card: WidgetRect::new(x, y, card_w, card_h),
            approve,
            reject,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscalationAction {
    Approve,
    Reject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    Approve,
    Reject,
    CardBody,
}

/// Window-level interaction mode derived from the active escalation card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractionMode {
    /// Full click-through: no avatar or toast region captures mouse input.
    ClickThrough,
    /// Only the escalation card rect may capture mouse input.
    EscalationCard(WidgetRect),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscalationOutcome {
    Approved,
    Rejected,
    TimedOut,
    Dismissed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EscalationResolution {
    pub response: EscalationResponse,
    pub outcome: EscalationOutcome,
}

/// Active HOOTL escalation card with strict hit-testing.
#[derive(Debug, Clone)]
pub struct EscalationCard {
    request: EscalationRequest,
    layout: EscalationCardLayout,
    active: bool,
    elapsed_ms: u64,
    timeout_ms: u64,
}

impl EscalationCard {
    pub fn new(request: EscalationRequest, window_width: u32, window_height: u32) -> Self {
        let timeout_ms = request.timeout_secs.saturating_mul(1000);
        Self {
            request,
            layout: EscalationCardLayout::compute(window_width, window_height),
            active: true,
            elapsed_ms: 0,
            timeout_ms,
        }
    }

    pub fn request(&self) -> &EscalationRequest {
        &self.request
    }

    pub fn request_id(&self) -> &str {
        &self.request.request_id
    }

    pub fn layout(&self) -> EscalationCardLayout {
        self.layout
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.elapsed_ms
    }

    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    pub fn relayout(&mut self, window_width: u32, window_height: u32) {
        self.layout = EscalationCardLayout::compute(window_width, window_height);
    }

    pub fn interaction_mode(&self) -> InteractionMode {
        if self.active {
            InteractionMode::EscalationCard(self.layout.card)
        } else {
            InteractionMode::ClickThrough
        }
    }

    /// Hit-test a pointer in client coordinates. Returns `None` outside the
    /// card or once the card is resolved (full click-through).
    pub fn hit_test(&self, x: i32, y: i32) -> Option<HitTarget> {
        if !self.active {
            return None;
        }
        if self.layout.approve.contains(x, y) {
            Some(HitTarget::Approve)
        } else if self.layout.reject.contains(x, y) {
            Some(HitTarget::Reject)
        } else if self.layout.card.contains(x, y) {
            Some(HitTarget::CardBody)
        } else {
            None
        }
    }

    /// Advance the escalation timer. Returns an auto-rejection once the
    /// request timeout elapses.
    pub fn tick(&mut self, delta_ms: u32, now_rfc3339: &str) -> Option<EscalationResolution> {
        if !self.active {
            return None;
        }
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms as u64);
        if self.timeout_ms > 0 && self.elapsed_ms >= self.timeout_ms {
            return self.resolve_internal(
                false,
                "formadeck-overlay-timeout",
                Some("escalation timed out".into()),
                now_rfc3339,
                EscalationOutcome::TimedOut,
            );
        }
        None
    }

    pub fn resolve(
        &mut self,
        action: EscalationAction,
        responder: impl Into<String>,
        note: Option<String>,
        responded_at_rfc3339: impl Into<String>,
    ) -> Option<EscalationResolution> {
        let (approved, outcome) = match action {
            EscalationAction::Approve => (true, EscalationOutcome::Approved),
            EscalationAction::Reject => (false, EscalationOutcome::Rejected),
        };
        self.resolve_internal(approved, responder, note, responded_at_rfc3339, outcome)
    }

    pub fn dismiss(
        &mut self,
        responded_at_rfc3339: impl Into<String>,
    ) -> Option<EscalationResolution> {
        self.resolve_internal(
            false,
            "formadeck-overlay-dismissed",
            Some("escalation dismissed".into()),
            responded_at_rfc3339,
            EscalationOutcome::Dismissed,
        )
    }

    fn resolve_internal(
        &mut self,
        approved: bool,
        responder: impl Into<String>,
        note: Option<String>,
        responded_at_rfc3339: impl Into<String>,
        outcome: EscalationOutcome,
    ) -> Option<EscalationResolution> {
        if !self.active {
            return None;
        }
        self.active = false;
        Some(EscalationResolution {
            response: EscalationResponse {
                request_id: self.request.request_id.clone(),
                approved,
                responder: responder.into(),
                note,
                responded_at_rfc3339: responded_at_rfc3339.into(),
            },
            outcome,
        })
    }

    /// Paint the card onto an overlay canvas.
    pub fn draw(&self, canvas: &mut RgbaImage) {
        if !self.active {
            return;
        }
        let card = self.layout.card;
        if card.width == 0 || card.height == 0 {
            return;
        }
        let accent = match self.request.severity {
            EventSeverity::Critical | EventSeverity::Error => {
                parse_hex_color("#f85149", [248, 81, 73, 255])
            }
            EventSeverity::Warn => parse_hex_color("#d29922", [210, 153, 34, 255]),
            _ => parse_hex_color("#58a6ff", [88, 166, 255, 255]),
        };
        fill_rect(
            canvas,
            card.x,
            card.y,
            card.width,
            card.height,
            [18, 24, 33, 244],
        );
        stroke_rect(canvas, card.x, card.y, card.width, card.height, accent);

        let padding = (card.width / 24).clamp(3, 8) as i32;
        let header_chars = ((card.width.saturating_sub(padding as u32 * 2)) / 6).max(1) as usize;
        let title = truncate_text(&self.request.action, header_chars);
        let title_color = [230, 237, 243, 255];
        let title_y = card.y + padding;
        draw_text(canvas, &title, card.x + padding, title_y, 1, title_color);

        let approve = self.layout.approve;
        let reject = self.layout.reject;
        let approve_bg = [35, 134, 54, 255];
        let reject_bg = [218, 54, 51, 255];
        let border = [48, 54, 61, 255];
        fill_rect(
            canvas,
            approve.x,
            approve.y,
            approve.width,
            approve.height,
            approve_bg,
        );
        stroke_rect(
            canvas,
            approve.x,
            approve.y,
            approve.width,
            approve.height,
            border,
        );
        fill_rect(
            canvas,
            reject.x,
            reject.y,
            reject.width,
            reject.height,
            reject_bg,
        );
        stroke_rect(
            canvas,
            reject.x,
            reject.y,
            reject.width,
            reject.height,
            border,
        );
        draw_button_label(canvas, "APPROVE", approve);
        draw_button_label(canvas, "REJECT", reject);
    }
}

fn draw_button_label(canvas: &mut RgbaImage, label: &str, rect: WidgetRect) {
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    let base_w = text_width(label, 1).max(1);
    let scale_w = (rect.width.saturating_sub(4) / base_w).max(1);
    let scale_h = (rect.height.saturating_sub(4) / 7).max(1);
    let scale = scale_w.min(scale_h).clamp(1, 2);
    let text_w = text_width(label, scale) as i32;
    let text_h = (7 * scale) as i32;
    let x = rect.x + ((rect.width as i32 - text_w) / 2).max(0);
    let y = rect.y + ((rect.height as i32 - text_h) / 2).max(0);
    draw_text(canvas, label, x, y, scale, [240, 246, 252, 255]);
}
