//! FormaDeck Control Plane (`uiflow-control`) — owned by Agent E in Wave 1.
//!
//! Provides:
//! - `events`: authenticated loopback HTTP event ingestion (`axum` on
//!   `127.0.0.1:17777`), PTY wrapper (`uiflow wrap`) with an OSC 133 / spinner
//!   state machine, and a JSONL session tailer.
//! - `mcp`: agent-first MCP server over stdio and Streamable HTTP with
//!   `uiflow://` resources and swarm/lease/skill/escalation/visual tools.
//! - `policy`: Ed25519-verified `org-policy.v1.json` evaluator.
//! - `escalation`: local IPC broker + HMAC-signed webhook transports.
//! - `audit`: append-only SHA-256 hash-chained `ledger.jsonl`, tamper
//!   verification, and non-blocking bounded-ring-buffer OTLP/HTTP export.
//!
//! This crate has zero GUI dependencies and builds on headless Linux.

pub mod api;
pub mod audit;
pub mod escalation;
pub mod events;
pub mod mcp;
pub mod policy;
pub mod util;

pub use api::{
    build_control_router, serve_control_api, serve_default_control_api, ControlApiHandle,
    DEFAULT_CONTROL_ADDR,
};
pub use audit::{
    pending_entry, verify_chain, AuditService, ChainStatus, HashChainedLedger, OtelConfig,
    OtelExporter, OtelStats,
};
pub use escalation::{
    build_signed_headers, escalation_secret_env_name, render_webhook_payload,
    select_escalation_channel, sign_webhook_body, verify_webhook_signature, webhook_secret_for_channel,
    EscalationBroker, EscalationDispatcher, LocalEscalationStub, LocalIpcEscalationTransport,
    PendingEscalationView, WebhookEscalationTransport, WebhookProvider,
};
pub use events::{
    build_event_router, load_or_create_token, record_to_event, run_wrap, wrap, wrap_with_events,
    EventBus, EventServer, EventServerConfig, EventServerHandle, JsonlSessionTailer, SessionRecord,
    TerminalPhase, TerminalSignal, TerminalStateMachine, WrapExit, WrapOptions, WrappedEvent,
    DEFAULT_EVENT_ADDR, MAX_EVENT_BODY_BYTES,
};
pub use mcp::{
    http_router as build_mcp_http_router, McpServer, PathLease, PathLeaseManager, SkillRegistry,
    SwarmRegistry, VisualSignal, ControlPlane, MCP_HTTP_PATH, MCP_SESSION_HEADER,
};
pub use policy::{PolicyEvaluation, PolicyVerdict, SignedPolicyEvaluator};
