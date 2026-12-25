//! `portable-pty` wrapper behind `uiflow wrap`: spawns a command in a PTY,
//! parses OSC 133 / spinner signals, forwards bytes to stdout, writes a JSONL
//! session log, and emits normalized [`Event`] values.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, CommandBuilder, ExitStatus, PtySize};
use serde_json::{json, Value};
use tokio::sync::mpsc as tokio_mpsc;
use uiflow_core::{CoreError, CoreResult, Event, EventSeverity};

use crate::events::osc::{TerminalSignal, TerminalStateMachine};
use crate::events::tailer::{append_session_record, SessionRecord};
use crate::util::{now_rfc3339, random_hex, uiflow_home};

/// Options for a wrapped PTY session.
#[derive(Debug, Clone)]
pub struct WrapOptions {
    pub command: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
    pub session_id: Option<String>,
    pub session_log: Option<PathBuf>,
    /// Mirror PTY output to this process's stdout (default `true`).
    pub echo_stdout: bool,
    pub spinner_idle_ms: u64,
}

impl WrapOptions {
    pub fn new(command: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            command: command.into(),
            args,
            cwd: None,
            env: Vec::new(),
            cols: 120,
            rows: 32,
            session_id: None,
            session_log: None,
            echo_stdout: true,
            spinner_idle_ms: 1500,
        }
    }

    /// Build options from an `uiflow wrap -- <program> [args...]` command line.
    pub fn from_command_line(program: &str, args: &[String]) -> Self {
        Self::new(program, args.to_vec())
    }

    pub fn with_cwd(mut self, cwd: impl Into<PathBuf>) -> Self {
        self.cwd = Some(cwd.into());
        self
    }

    pub fn with_session_log(mut self, path: impl Into<PathBuf>) -> Self {
        self.session_log = Some(path.into());
        self
    }

    pub fn with_session_id(mut self, session_id: impl Into<String>) -> Self {
        self.session_id = Some(session_id.into());
        self
    }

    pub fn with_echo_stdout(mut self, echo: bool) -> Self {
        self.echo_stdout = echo;
        self
    }

    pub fn with_spinner_idle_ms(mut self, spinner_idle_ms: u64) -> Self {
        self.spinner_idle_ms = spinner_idle_ms;
        self
    }

    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// Default log location: `~/.uiflow/state/sessions/<session_id>.jsonl`.
    pub fn default_log_path_for(session_id: &str) -> Option<PathBuf> {
        uiflow_home()
            .ok()
            .map(|home| {
                home.join("state")
                    .join("sessions")
                    .join(format!("{session_id}.jsonl"))
            })
    }
}

/// A terminal signal converted into an event for the control-plane bus.
#[derive(Debug, Clone)]
pub struct WrappedEvent {
    pub session_id: String,
    pub timestamp_rfc3339: String,
    pub signal: TerminalSignal,
    pub event: Event,
}

/// Outcome of a wrapped PTY session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrapExit {
    pub session_id: String,
    pub exit_code: i32,
    pub success: bool,
    pub session_log: Option<PathBuf>,
    pub event_count: usize,
}

/// Convert a terminal signal into a normalized workspace event.
pub fn signal_to_event(session_id: &str, signal: &TerminalSignal) -> Event {
    let kind = match signal {
        TerminalSignal::PromptReady => "terminal.prompt_ready",
        TerminalSignal::CommandStart { .. } => "terminal.command_start",
        TerminalSignal::CommandFinished { .. } => "terminal.command_finished",
        TerminalSignal::SpinnerActive { .. } => "terminal.spinner_active",
        TerminalSignal::SpinnerIdle => "terminal.spinner_idle",
        TerminalSignal::TitleChanged { .. } => "terminal.title_changed",
    }
    .to_string();
    let severity = match signal {
        TerminalSignal::CommandFinished {
            exit_code: Some(code),
        } if *code != 0 => EventSeverity::Error,
        _ => EventSeverity::Info,
    };
    Event {
        id: format!("evt-{}", random_hex(8)),
        kind,
        source: format!("pty:{session_id}"),
        severity,
        timestamp_rfc3339: now_rfc3339(),
        payload: json!({
            "session_id": session_id,
            "signal": signal
        }),
    }
}

struct WrapEmitter {
    session_id: String,
    log_path: Option<PathBuf>,
    callback: Option<Box<dyn FnMut(WrappedEvent) + Send>>,
    event_count: usize,
}

impl WrapEmitter {
    fn record(&self, kind: &str, payload: Value) {
        let Some(path) = &self.log_path else {
            return;
        };
        let record = SessionRecord {
            session_id: self.session_id.clone(),
            timestamp_rfc3339: now_rfc3339(),
            kind: kind.to_string(),
            payload,
        };
        if let Err(err) = append_session_record(path, &record) {
            tracing::warn!("failed to append PTY session log: {err}");
        }
    }

    fn signals(&mut self, signals: Vec<TerminalSignal>) {
        for signal in signals {
            self.event_count += 1;
            let timestamp_rfc3339 = now_rfc3339();
            let event = signal_to_event(&self.session_id, &signal);
            let record = SessionRecord {
                session_id: self.session_id.clone(),
                timestamp_rfc3339: timestamp_rfc3339.clone(),
                kind: "terminal.signal".to_string(),
                payload: json!({
                    "event_kind": event.kind,
                    "signal": signal
                }),
            };
            if let Some(path) = &self.log_path {
                if let Err(err) = append_session_record(path, &record) {
                    tracing::warn!("failed to append PTY session log: {err}");
                }
            }
            if let Some(callback) = self.callback.as_mut() {
                callback(WrappedEvent {
                    session_id: self.session_id.clone(),
                    timestamp_rfc3339,
                    signal,
                    event,
                });
            }
        }
    }
}

fn pty_error(message: String) -> CoreError {
    CoreError::Adapter {
        adapter: "portable-pty".to_string(),
        message,
    }
}

fn process_output(
    state: &mut TerminalStateMachine,
    emitter: &mut WrapEmitter,
    chunk: &[u8],
    now_ms: u64,
    echo_stdout: bool,
) {
    let signals = state.feed(chunk, now_ms);
    if echo_stdout {
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(chunk);
        let _ = stdout.flush();
    }
    emitter.signals(signals);
    emitter.signals(state.tick(now_ms));
}

/// Blocking PTY wrapper used by `uiflow wrap`. Runs until the child exits and
/// returns its exit status.
pub fn run_wrap(
    options: WrapOptions,
    on_event: Option<Box<dyn FnMut(WrappedEvent) + Send>>,
) -> CoreResult<WrapExit> {
    if options.command.trim().is_empty() {
        return Err(CoreError::Validation("pty command must not be empty".into()));
    }
    let session_id = options
        .session_id
        .clone()
        .unwrap_or_else(|| format!("sess-{}", random_hex(8)));
    let log_path = options
        .session_log
        .clone()
        .or_else(|| WrapOptions::default_log_path_for(&session_id));

    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: options.rows.max(1),
            cols: options.cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|err| pty_error(format!("openpty failed: {err}")))?;
    let master = pair.master;
    let slave = pair.slave;

    let mut command = CommandBuilder::new(&options.command);
    command.args(&options.args);
    if let Some(cwd) = &options.cwd {
        command.cwd(cwd);
    }
    for (key, value) in &options.env {
        command.env(key, value);
    }
    let mut child = slave
        .spawn_command(command)
        .map_err(|err| pty_error(format!("spawn '{}' failed: {err}", options.command)))?;
    drop(slave);

    let mut reader = master
        .try_clone_reader()
        .map_err(|err| pty_error(format!("clone PTY reader failed: {err}")))?;
    let _writer = master
        .take_writer()
        .map_err(|err| pty_error(format!("take PTY writer failed: {err}")))?;

    let (chunk_tx, chunk_rx) = mpsc::channel::<Vec<u8>>();
    let reader_handle = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if chunk_tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let mut state = TerminalStateMachine::new(options.spinner_idle_ms);
    let started = Instant::now();
    let mut emitter = WrapEmitter {
        session_id: session_id.clone(),
        log_path: log_path.clone(),
        callback: on_event,
        event_count: 0,
    };
    emitter.record(
        "session.start",
        json!({
            "command": options.command,
            "args": options.args,
            "cwd": options.cwd
        }),
    );

    // Poll the child so we never depend on the PTY reader reporting EOF first
    // (ConPTY on Windows keeps the pipe open until the master handle closes).
    let mut exit_status: Option<ExitStatus> = None;
    loop {
        match chunk_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(chunk) => {
                let now_ms = started.elapsed().as_millis() as u64;
                process_output(&mut state, &mut emitter, &chunk, now_ms, options.echo_stdout);
            }
            Err(RecvTimeoutError::Timeout) => {
                let now_ms = started.elapsed().as_millis() as u64;
                emitter.signals(state.tick(now_ms));
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_status = Some(status);
                break;
            }
            Ok(None) => {}
            Err(err) => {
                return Err(pty_error(format!("waiting for child failed: {err}")));
            }
        }
    }
    // Close the PTY master and drain any output buffered before exit.
    drop(_writer);
    drop(master);
    while let Ok(chunk) = chunk_rx.recv_timeout(Duration::from_millis(30)) {
        let now_ms = started.elapsed().as_millis() as u64;
        process_output(&mut state, &mut emitter, &chunk, now_ms, options.echo_stdout);
    }
    drop(reader_handle);
    let status = match exit_status {
        Some(status) => status,
        None => child
            .wait()
            .map_err(|err| pty_error(format!("waiting for child failed: {err}")))?,
    };
    let exit_code = status.exit_code() as i32;
    let success = status.success();
    let now_ms = started.elapsed().as_millis() as u64;
    emitter.signals(state.finish(Some(exit_code), now_ms));
    emitter.record(
        "session.end",
        json!({
            "exit_code": exit_code,
            "success": success,
            "signals_emitted": emitter.event_count
        }),
    );

    Ok(WrapExit {
        session_id,
        exit_code,
        success,
        session_log: log_path,
        event_count: emitter.event_count,
    })
}

/// Convenience wrapper for CLI use (`uiflow wrap -- <cmd>`).
pub fn wrap(options: WrapOptions) -> CoreResult<WrapExit> {
    run_wrap(options, None)
}

/// Run a wrapped PTY session on a blocking thread and forward normalized
/// events to `tx`.
pub async fn wrap_with_events(
    options: WrapOptions,
    tx: tokio_mpsc::UnboundedSender<Event>,
) -> CoreResult<WrapExit> {
    let join = tokio::task::spawn_blocking(move || {
        let callback: Box<dyn FnMut(WrappedEvent) + Send> = Box::new(move |wrapped| {
            let _ = tx.send(wrapped.event);
        });
        run_wrap(options, Some(callback))
    });
    join.await
        .map_err(|err| CoreError::Internal(format!("PTY task join error: {err}")))?
}
