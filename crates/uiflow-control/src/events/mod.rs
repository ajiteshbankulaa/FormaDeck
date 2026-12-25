//! Local event ingestion: authenticated loopback HTTP server, PTY wrapper
//! with an OSC 133 / spinner state machine, and a JSONL session tailer.

pub mod osc;
pub mod pty;
pub mod server;
pub mod tailer;

pub use osc::{TerminalPhase, TerminalSignal, TerminalStateMachine};
pub use pty::{
    run_wrap, signal_to_event, wrap, wrap_with_events, WrapExit, WrapOptions, WrappedEvent,
};
pub use server::{
    build_event_router, load_or_create_token, EventBus, EventServer, EventServerConfig,
    EventServerHandle, DEFAULT_EVENT_ADDR, MAX_EVENT_BODY_BYTES,
};
pub use tailer::{append_session_record, record_to_event, JsonlSessionTailer, SessionRecord};
