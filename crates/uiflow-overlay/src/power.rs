//! Zero-idle power management.
//!
//! When coding windows are unfocused or minimized, [`PowerManager::set_suspended`]
//! halts every frame timer: the winit event loop waits indefinitely
//! (`ControlFlow::Wait`) and the controller stops producing frames, keeping
//! GPU/CPU usage at 0% until a workspace window regains focus.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use winit::event_loop::ControlFlow;

/// Activity state reported for a coding window (terminal/editor/agent window).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowActivity {
    Focused,
    VisibleUnfocused,
    Minimized,
    Closed,
}

/// Tracks workspace windows and decides when the overlay may idle.
#[derive(Debug, Clone, Default)]
pub struct CodingWindowTracker {
    windows: BTreeMap<String, WindowActivity>,
}

impl CodingWindowTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn report(&mut self, window_id: impl Into<String>, activity: WindowActivity) {
        let id = window_id.into();
        if activity == WindowActivity::Closed {
            self.windows.remove(&id);
        } else {
            self.windows.insert(id, activity);
        }
    }

    pub fn remove(&mut self, window_id: &str) {
        self.windows.remove(window_id);
    }

    pub fn activity_of(&self, window_id: &str) -> Option<WindowActivity> {
        self.windows.get(window_id).copied()
    }

    pub fn focused_count(&self) -> usize {
        self.windows
            .values()
            .filter(|activity| **activity == WindowActivity::Focused)
            .count()
    }

    pub fn active_count(&self) -> usize {
        self.windows.len()
    }

    /// True when no coding window is focused (all unfocused/minimized/closed).
    pub fn should_suspend(&self) -> bool {
        self.focused_count() == 0
    }
}

/// Frame timer / zero-idle state machine shared by the overlay runtime.
#[derive(Debug, Clone)]
pub struct PowerManager {
    suspended: bool,
    frame_interval: Duration,
    next_deadline: Option<Instant>,
}

impl Default for PowerManager {
    fn default() -> Self {
        Self::new(16)
    }
}

impl PowerManager {
    pub fn new(frame_interval_ms: u32) -> Self {
        Self {
            suspended: false,
            frame_interval: Duration::from_millis(frame_interval_ms.max(1) as u64),
            next_deadline: None,
        }
    }

    /// Suspend or resume frame timers. Returns `true` if the state changed.
    /// Suspend halts every timer immediately (`ControlFlow::Wait`).
    pub fn set_suspended(&mut self, suspended: bool) -> bool {
        if self.suspended == suspended {
            return false;
        }
        self.suspended = suspended;
        if suspended {
            self.next_deadline = None;
        }
        true
    }

    pub fn is_suspended(&self) -> bool {
        self.suspended
    }

    pub fn frame_interval(&self) -> Duration {
        self.frame_interval
    }

    pub fn set_frame_interval_ms(&mut self, frame_interval_ms: u32) {
        self.frame_interval = Duration::from_millis(frame_interval_ms.max(1) as u64);
    }

    /// Apply workspace focus tracking: suspend whenever no coding window is focused.
    pub fn apply_workspace_tracker(&mut self, tracker: &CodingWindowTracker) -> bool {
        self.set_suspended(tracker.should_suspend())
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.next_deadline
    }

    /// Schedule the next frame deadline after presenting a frame.
    pub fn record_frame(&mut self, now: Instant, frame_duration: Duration) {
        if self.suspended {
            self.next_deadline = None;
        } else {
            let duration = if frame_duration.is_zero() {
                self.frame_interval
            } else {
                frame_duration
            };
            self.next_deadline = Some(now + duration);
        }
    }

    pub fn schedule_next(&mut self, now: Instant) {
        if self.suspended {
            self.next_deadline = None;
        } else {
            self.next_deadline = Some(now + self.frame_interval);
        }
    }

    /// Wake the loop for a one-shot event (e.g. escalation arrival).
    pub fn request_immediate_frame(&mut self) {
        if !self.suspended {
            self.next_deadline = None;
        }
    }

    pub fn clear_deadline(&mut self) {
        self.next_deadline = None;
    }

    /// True if a frame should be rendered now. Always false while suspended.
    pub fn should_render(&self, now: Instant) -> bool {
        if self.suspended {
            return false;
        }
        match self.next_deadline {
            Some(deadline) => now >= deadline,
            None => true,
        }
    }

    /// Event loop control flow: `Wait` while suspended (zero idle wakeups),
    /// `WaitUntil(deadline)` while actively animating.
    pub fn control_flow(&self, now: Instant) -> ControlFlow {
        if self.suspended {
            ControlFlow::Wait
        } else {
            ControlFlow::WaitUntil(self.next_deadline.unwrap_or(now))
        }
    }
}
