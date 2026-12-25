//! Incremental terminal state machine for OSC 133 shell-integration markers
//! (`A`=prompt start, `B`=input start, `C`=command executed, `D[;code]`=done)
//! and spinner detection (braille glyphs or repeated CR-rewritten ASCII glyphs).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Normalized signals emitted by [`TerminalStateMachine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "signal", rename_all = "snake_case")]
pub enum TerminalSignal {
    PromptReady,
    CommandStart { command: Option<String> },
    CommandFinished { exit_code: Option<i32> },
    SpinnerActive { label: Option<String> },
    SpinnerIdle,
    TitleChanged { title: String },
}

/// High-level terminal phase tracked by the state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalPhase {
    Idle,
    Prompt,
    Running,
    Spinning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseState {
    Ground,
    Esc,
    Csi,
    Osc,
    OscEsc,
}

/// Stateful OSC 133 + spinner parser. Feed raw PTY bytes with a monotonic
/// millisecond timestamp; call [`tick`](Self::tick) periodically so stale
/// spinners emit [`TerminalSignal::SpinnerIdle`].
#[derive(Debug, Clone)]
pub struct TerminalStateMachine {
    phase: TerminalPhase,
    spinner_idle_ms: u64,
    spinner_active: bool,
    last_spinner_ms: Option<u64>,
    ascii_spin_recent: Vec<(u64, u8)>,
    parse: ParseState,
    osc_buf: Vec<u8>,
    collecting_command: bool,
    command_buf: Vec<u8>,
    command_running: bool,
    saw_prompt: bool,
    window: [u8; 3],
    window_len: usize,
    prev_ground_byte: u8,
}

impl Default for TerminalStateMachine {
    fn default() -> Self {
        Self::new(1500)
    }
}

impl TerminalStateMachine {
    /// Create a state machine that marks a spinner idle after `spinner_idle_ms`
    /// without a new spinner glyph.
    pub fn new(spinner_idle_ms: u64) -> Self {
        Self {
            phase: TerminalPhase::Idle,
            spinner_idle_ms: spinner_idle_ms.max(1),
            spinner_active: false,
            last_spinner_ms: None,
            ascii_spin_recent: Vec::new(),
            parse: ParseState::Ground,
            osc_buf: Vec::new(),
            collecting_command: false,
            command_buf: Vec::new(),
            command_running: false,
            saw_prompt: false,
            window: [0; 3],
            window_len: 0,
            prev_ground_byte: 0,
        }
    }

    pub fn phase(&self) -> TerminalPhase {
        self.phase
    }

    pub fn is_spinning(&self) -> bool {
        self.spinner_active
    }

    pub fn saw_prompt(&self) -> bool {
        self.saw_prompt
    }

    /// Feed raw terminal bytes and return signals produced in order.
    pub fn feed(&mut self, bytes: &[u8], now_ms: u64) -> Vec<TerminalSignal> {
        let mut signals = Vec::new();
        for &b in bytes {
            match self.parse {
                ParseState::Ground => {
                    if b == 0x1b {
                        self.parse = ParseState::Esc;
                    } else {
                        self.handle_ground_byte(b, now_ms, &mut signals);
                    }
                }
                ParseState::Esc => match b {
                    b']' => {
                        self.osc_buf.clear();
                        self.parse = ParseState::Osc;
                    }
                    b'[' => self.parse = ParseState::Csi,
                    0x1b => {}
                    _ => self.parse = ParseState::Ground,
                },
                ParseState::Csi => {
                    if (0x40..=0x7e).contains(&b) {
                        self.parse = ParseState::Ground;
                    }
                }
                ParseState::Osc => match b {
                    0x07 => {
                        self.finish_osc(&mut signals);
                        self.parse = ParseState::Ground;
                    }
                    0x1b => self.parse = ParseState::OscEsc,
                    _ => {
                        if self.osc_buf.len() < 4096 {
                            self.osc_buf.push(b);
                        }
                    }
                },
                ParseState::OscEsc => match b {
                    b'\\' => {
                        self.finish_osc(&mut signals);
                        self.parse = ParseState::Ground;
                    }
                    0x1b => {}
                    _ => self.parse = ParseState::Ground,
                },
            }
        }
        signals
    }

    fn handle_ground_byte(&mut self, b: u8, now_ms: u64, signals: &mut Vec<TerminalSignal>) {
        self.window[0] = self.window[1];
        self.window[1] = self.window[2];
        self.window[2] = b;
        if self.window_len < 3 {
            self.window_len += 1;
        }
        let braille = self.window_len == 3
            && self.window[0] == 0xE2
            && (self.window[1] & 0xFC) == 0xA0
            && (self.window[2] & 0xC0) == 0x80;
        if braille {
            self.note_spinner(now_ms, signals);
        }

        let rewritten = self.prev_ground_byte == b'\r' || self.prev_ground_byte == 0x08;
        if rewritten && matches!(b, b'|' | b'/' | b'-' | b'\\') {
            self.ascii_spin_recent.push((now_ms, b));
            self.ascii_spin_recent
                .retain(|(t, _)| now_ms.saturating_sub(*t) <= 1000);
            let distinct: BTreeSet<u8> = self.ascii_spin_recent.iter().map(|(_, c)| *c).collect();
            if self.ascii_spin_recent.len() >= 3 && distinct.len() >= 2 {
                self.note_spinner(now_ms, signals);
            }
        }

        if self.collecting_command && b >= 0x20 && b != 0x7f && self.command_buf.len() < 256 {
            self.command_buf.push(b);
        }
        self.prev_ground_byte = b;
    }

    fn note_spinner(&mut self, now_ms: u64, signals: &mut Vec<TerminalSignal>) {
        self.last_spinner_ms = Some(now_ms);
        if !self.spinner_active {
            self.spinner_active = true;
            if !self.command_running {
                self.phase = TerminalPhase::Spinning;
            }
            signals.push(TerminalSignal::SpinnerActive {
                label: Some("working".to_string()),
            });
        }
    }

    fn finish_osc(&mut self, signals: &mut Vec<TerminalSignal>) {
        let text = String::from_utf8_lossy(&self.osc_buf).trim().to_string();
        self.osc_buf.clear();
        if let Some(rest) = text.strip_prefix("133;") {
            let mut parts = rest.split(';');
            let code = parts.next().unwrap_or_default();
            match code {
                "A" => {
                    self.saw_prompt = true;
                    if !self.command_running && !self.spinner_active {
                        self.phase = TerminalPhase::Prompt;
                    }
                    signals.push(TerminalSignal::PromptReady);
                }
                "B" => {
                    self.collecting_command = true;
                    self.command_buf.clear();
                }
                "C" => {
                    self.collecting_command = false;
                    let command = String::from_utf8_lossy(&self.command_buf).trim().to_string();
                    self.command_buf.clear();
                    self.command_running = true;
                    self.phase = TerminalPhase::Running;
                    signals.push(TerminalSignal::CommandStart {
                        command: if command.is_empty() { None } else { Some(command) },
                    });
                }
                "D" => {
                    self.collecting_command = false;
                    self.command_running = false;
                    self.phase = TerminalPhase::Idle;
                    let exit_code = parts.next().and_then(|p| p.trim().parse::<i32>().ok());
                    signals.push(TerminalSignal::CommandFinished { exit_code });
                    if self.spinner_active {
                        self.spinner_active = false;
                        self.last_spinner_ms = None;
                        signals.push(TerminalSignal::SpinnerIdle);
                    }
                }
                _ => {}
            }
        } else if let Some(title) = text
            .strip_prefix("0;")
            .or_else(|| text.strip_prefix("2;"))
        {
            signals.push(TerminalSignal::TitleChanged {
                title: title.to_string(),
            });
        }
    }

    /// Expire a spinner that has not produced a glyph within `spinner_idle_ms`.
    pub fn tick(&mut self, now_ms: u64) -> Vec<TerminalSignal> {
        let mut signals = Vec::new();
        self.ascii_spin_recent
            .retain(|(t, _)| now_ms.saturating_sub(*t) <= 1000);
        if self.spinner_active {
            if let Some(last) = self.last_spinner_ms {
                if now_ms.saturating_sub(last) >= self.spinner_idle_ms {
                    self.spinner_active = false;
                    self.last_spinner_ms = None;
                    self.phase = if self.command_running {
                        TerminalPhase::Running
                    } else {
                        TerminalPhase::Idle
                    };
                    signals.push(TerminalSignal::SpinnerIdle);
                }
            }
        }
        signals
    }

    /// Flush the session at process exit, closing any open command or spinner.
    pub fn finish(&mut self, exit_code: Option<i32>, now_ms: u64) -> Vec<TerminalSignal> {
        let mut signals = self.tick(now_ms.saturating_add(self.spinner_idle_ms));
        if self.command_running {
            self.command_running = false;
            self.phase = TerminalPhase::Idle;
            signals.push(TerminalSignal::CommandFinished { exit_code });
        }
        self.collecting_command = false;
        signals
    }
}
