//! FormaDeck Application (`uiflow-app`).
//!
//! Wires `uiflow-engine`, `uiflow-adapters`, `uiflow-assets`, `uiflow-control`,
//! and (in desktop mode) `uiflow-overlay` into:
//!
//! * the `uiflowd` daemon binary — local JSON-RPC IPC server (Unix domain
//!   socket / Windows named pipe), loopback control API, self-write FS watcher
//!   suppression table, and optional companion overlay;
//! * the `uiflow` CLI binary — `doctor`, `diff`, `apply`, `undo`, `mode`,
//!   `skills sync`, `hub`, `mcp serve`, `emit`, `wrap`, `audit verify`,
//!   `export --encrypted`, and `daemon start|stop|status`.
//!
//! Headless builds (`--no-default-features`) contain zero GUI/tray/overlay code.

pub mod apply;
pub mod cli;
pub mod daemon;
pub mod doctor;
pub mod export;
pub mod hub;
pub mod ipc;
pub mod logging;
pub mod modes;
pub mod packs;
pub mod paths;
pub mod policy;
pub mod state;
pub mod tray;
pub mod watcher;

pub use apply::{
    apply_pack, apply_pack_with, cli_actor, daemon_actor, diff_pack, diff_pack_with,
    display_path, resolve_display_path, undo_transaction, watch_paths_for_theme, ApplyOptions,
    ApplyReport, TargetApplyReport, UndoReport,
};
pub use daemon::{
    daemon_status_snapshot, Daemon, DaemonOptions, DaemonOverlay, OverlayBridge,
};
pub use export::{
    collect_export_files, create_encrypted_export, decrypt_export, export_summary,
    read_encrypted_export, EncryptedExportEnvelope, ExportFile, ExportPayload, EXPORT_FORMAT,
};
pub use ipc::{
    handle_raw_line, handle_rpc_value, ipc_call, ipc_call_wait, start_ipc_server, IpcError,
    IpcServer, RpcError, RpcHandlerFn, RpcResult, ShutdownSignal, DEFAULT_CALL_TIMEOUT,
};
pub use modes::{list_modes, switch_mode};
pub use packs::{
    copy_pack_to, hub_install, hub_search, install_local_path, install_package_bytes,
    load_available_packs, pack_summary, resolve_pack,
};
pub use paths::{AppPaths, RuntimeEnv};
pub use policy::{resolve_policy_source, PolicyGate, PolicySource};
pub use state::{ActivePackState, DaemonStateFile, StatePreImage, WorkspaceStateFile};
pub use tray::{tray_menu, TrayAction, TrayInvocation, TrayMenu, TrayMenuItem};
pub use watcher::{FsChange, FsChangeKind, FsWatcher, SelfWriteTable, SELF_WRITE_TTL};

/// Return a concise status snapshot for CLI diagnostics (kept for compatibility).
pub fn workspace_status() -> serde_json::Value {
    let adapters = uiflow_adapters::AdapterBundle::discover_all();
    serde_json::json!({
        "product": "FormaDeck",
        "crate_namespace": "uiflow-*",
        "version": env!("CARGO_PKG_VERSION"),
        "schema_version": uiflow_core::SCHEMA_VERSION_V1,
        "adapters_detected": adapters.total_count()
    })
}
