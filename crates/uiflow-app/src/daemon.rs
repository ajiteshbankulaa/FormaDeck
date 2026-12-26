//! `uiflowd` daemon: IPC server, loopback control API, FS watcher with
//! self-write suppression, policy gate, workflow dispatch, and overlay bridge.

use std::env;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use tokio::task::JoinHandle;
use uiflow_assets::StarterPack;
use uiflow_control::audit::{pending_entry, AuditService};
use uiflow_control::escalation::EscalationBroker;
use uiflow_control::mcp::state::VisualSignal;
use uiflow_control::util::{now_rfc3339, random_hex};
use uiflow_control::{
    load_or_create_token, serve_control_api, verify_chain, ControlApiHandle, ControlPlane,
};
use uiflow_core::{
    AuditActor, AuditActorKind, AuditDecision, AvatarState, CapabilityTier, CoreError, CoreResult,
    EscalationRequest, Event, EventSeverity, PolicyEvaluator, ThemeManifest,
};
use uiflow_engine::skills::TrustStore;
use uiflow_engine::{ConfigPatcher, TxStatus, WorkflowRunner, WorkspaceState};

use crate::apply::{
    apply_pack_with, daemon_actor, diff_pack_with, resolve_display_path, undo_transaction,
    watch_paths_for_theme, ApplyOptions,
};
use crate::ipc::{
    ipc_call, start_ipc_server, IpcServer, RpcError, RpcHandlerFn, RpcResult, ShutdownSignal,
};
use crate::modes::{list_modes, switch_mode};
use crate::packs::{load_available_packs, pack_summary};
use crate::paths::{AppPaths, RuntimeEnv};
use crate::policy::PolicyGate;
use crate::state::{
    avatar_state_label, parse_avatar_state, read_active_pack, read_daemon_state,
    read_workspace_state, write_daemon_state, write_workspace_state, DaemonStateFile,
    WorkspaceStateFile, DAEMON_STATE_SCHEMA, WORKSPACE_STATE_SCHEMA,
};
use crate::tray::{tray_menu, TrayAction, TrayInvocation};
use crate::watcher::{FsChange, FsWatcher, SelfWriteTable};

/// Bridge to the optional desktop overlay (no-op in headless builds).
#[derive(Clone, Default)]
pub struct OverlayBridge {
    #[cfg(feature = "desktop")]
    handle: Option<uiflow_overlay::OverlayHandle>,
}

/// Alias kept for API symmetry.
pub type DaemonOverlay = OverlayBridge;

impl OverlayBridge {
    pub fn none() -> Self {
        Self::default()
    }

    #[cfg(feature = "desktop")]
    pub fn from_handle(handle: uiflow_overlay::OverlayHandle) -> Self {
        Self {
            handle: Some(handle),
        }
    }

    pub fn is_available(&self) -> bool {
        #[cfg(feature = "desktop")]
        {
            self.handle.is_some()
        }
        #[cfg(not(feature = "desktop"))]
        {
            false
        }
    }

    pub fn set_state(&self, state: AvatarState) -> bool {
        #[cfg(feature = "desktop")]
        if let Some(handle) = &self.handle {
            return match handle.set_state(state) {
                Ok(()) => true,
                Err(err) => {
                    tracing::warn!("overlay set_state failed: {err}");
                    false
                }
            };
        }
        let _ = state;
        false
    }

    pub fn set_suspended(&self, suspended: bool) -> bool {
        #[cfg(feature = "desktop")]
        if let Some(handle) = &self.handle {
            return match handle.set_suspended(suspended) {
                Ok(()) => true,
                Err(err) => {
                    tracing::warn!("overlay set_suspended failed: {err}");
                    false
                }
            };
        }
        let _ = suspended;
        false
    }

    pub fn load_avatar(&self, manifest: uiflow_core::AvatarManifest, asset_root: PathBuf) -> bool {
        #[cfg(feature = "desktop")]
        if let Some(handle) = &self.handle {
            return match handle.load_avatar(manifest, asset_root) {
                Ok(()) => true,
                Err(err) => {
                    tracing::warn!("overlay load_avatar failed: {err}");
                    false
                }
            };
        }
        let _ = (manifest, asset_root);
        false
    }

    pub fn show_escalation(&self, request: EscalationRequest) -> bool {
        #[cfg(feature = "desktop")]
        if let Some(handle) = &self.handle {
            return match handle.show_escalation(request) {
                Ok(()) => true,
                Err(err) => {
                    tracing::warn!("overlay show_escalation failed: {err}");
                    false
                }
            };
        }
        let _ = request;
        false
    }

    pub fn shutdown(&self) -> bool {
        #[cfg(feature = "desktop")]
        if let Some(handle) = &self.handle {
            return match handle.shutdown() {
                Ok(()) => true,
                Err(err) => {
                    tracing::warn!("overlay shutdown failed: {err}");
                    false
                }
            };
        }
        false
    }
}

/// Configuration for one daemon instance.
#[derive(Debug, Clone)]
pub struct DaemonOptions {
    pub headless: bool,
    pub env: RuntimeEnv,
    pub control_addr: SocketAddr,
    pub policy_override: Option<String>,
    pub workspace_root: PathBuf,
    pub watch_interval: Duration,
    pub watch_enabled: bool,
}

impl DaemonOptions {
    /// Build options from CLI flags and the process environment.
    pub fn discover(
        headless: bool,
        home_override: Option<PathBuf>,
        ipc_override: Option<String>,
        packs_override: Option<PathBuf>,
    ) -> CoreResult<Self> {
        let env = RuntimeEnv::discover(
            home_override.as_deref(),
            ipc_override.as_deref(),
            packs_override.as_deref(),
        )?;
        let control_addr = SocketAddr::from_str(uiflow_control::DEFAULT_CONTROL_ADDR).map_err(
            |err| CoreError::Internal(format!("invalid default control address: {err}")),
        )?;
        let workspace_root = env::current_dir()?;
        Ok(Self {
            headless,
            env,
            control_addr,
            policy_override: None,
            workspace_root,
            watch_interval: Duration::from_millis(250),
            watch_enabled: true,
        })
    }

    /// Hermetic options for tests (loopback control API on `control_addr`, e.g. port 0).
    pub fn for_tests(env: RuntimeEnv, control_addr: SocketAddr) -> Self {
        Self {
            headless: true,
            workspace_root: env.paths.user_home().to_path_buf(),
            env,
            control_addr,
            policy_override: None,
            watch_interval: Duration::from_millis(40),
            watch_enabled: true,
        }
    }
}

/// Running `uiflowd` daemon.
pub struct Daemon {
    opts: DaemonOptions,
    gate: PolicyGate,
    patcher: ConfigPatcher,
    plane: Arc<ControlPlane>,
    runner: WorkflowRunner,
    suppression: Arc<SelfWriteTable>,
    watcher: Mutex<FsWatcher>,
    overlay: OverlayBridge,
    shutdown: ShutdownSignal,
    paused: AtomicBool,
    control: tokio::sync::Mutex<Option<ControlApiHandle>>,
    ipc: tokio::sync::Mutex<Option<IpcServer>>,
    state_lock: tokio::sync::Mutex<()>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    events_handled: AtomicU64,
    fs_events: AtomicU64,
    fs_suppressed: AtomicU64,
    started_at: String,
    started_instant: Instant,
}

impl Daemon {
    pub fn paths(&self) -> &AppPaths {
        &self.opts.env.paths
    }

    pub fn env(&self) -> &RuntimeEnv {
        &self.opts.env
    }

    pub fn gate(&self) -> &PolicyGate {
        &self.gate
    }

    pub fn suppression(&self) -> &Arc<SelfWriteTable> {
        &self.suppression
    }

    pub fn is_headless(&self) -> bool {
        self.opts.headless
    }

    /// Start control API, state bootstrap, IPC listener, and background tasks.
    pub async fn start(
        opts: DaemonOptions,
        overlay: OverlayBridge,
        shutdown: ShutdownSignal,
    ) -> CoreResult<Arc<Daemon>> {
        let paths = opts.env.paths.clone();
        fs::create_dir_all(paths.state_dir())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(paths.state_dir(), fs::Permissions::from_mode(0o700));
        }

        let gate = PolicyGate::load_resolved(opts.policy_override.as_deref(), &paths);
        if let Some(err) = gate.load_error() {
            tracing::error!(
                "org policy failed to load; governed actions will be denied: {err}"
            );
        }
        let patcher = ConfigPatcher::new(paths.uiflow_home());
        match patcher.recover_incomplete() {
            Ok(recovered) if !recovered.is_empty() => {
                tracing::warn!(
                    "recovered {} incomplete transaction(s) from a previous run",
                    recovered.len()
                );
            }
            Ok(_) => {}
            Err(err) => tracing::warn!("transaction recovery failed: {err}"),
        }
        let audit = AuditService::with_ledger(paths.audit_ledger())?;
        let broker = EscalationBroker::new();
        let plane = Arc::new(ControlPlane::new(
            opts.workspace_root.clone(),
            gate.evaluator(),
            audit,
            broker,
        ));

        let token = load_or_create_token(&paths.token_path())?;
        let admin_token = load_or_create_token(&paths.admin_token_path())?;
        let control_handle =
            serve_control_api(plane.clone(), &token, &admin_token, opts.control_addr).await?;

        let workspace = read_workspace_state(&paths).unwrap_or_default();
        let initial_state = WorkspaceState {
            active_theme_id: workspace.theme_id.clone(),
            active_mode_id: workspace.mode_id.clone(),
            avatar_state: workspace.avatar_state,
        };
        let trust = TrustStore::at_uiflow_home(paths.uiflow_home())
            .unwrap_or_else(|_| TrustStore::in_memory());
        let runner = WorkflowRunner::new()
            .with_policy(Arc::new(gate.clone()) as Arc<dyn PolicyEvaluator>)
            .with_trust_store(trust)
            .with_state(initial_state);

        let now = now_rfc3339();
        let daemon = Arc::new(Daemon {
            gate,
            patcher,
            plane,
            runner,
            suppression: Arc::new(SelfWriteTable::new()),
            watcher: Mutex::new(FsWatcher::new()),
            overlay,
            shutdown: shutdown.clone(),
            paused: AtomicBool::new(false),
            control: tokio::sync::Mutex::new(Some(control_handle)),
            ipc: tokio::sync::Mutex::new(None),
            state_lock: tokio::sync::Mutex::new(()),
            tasks: Mutex::new(Vec::new()),
            events_handled: AtomicU64::new(0),
            fs_events: AtomicU64::new(0),
            fs_suppressed: AtomicU64::new(0),
            started_at: now.clone(),
            started_instant: Instant::now(),
            opts,
        });
        daemon.after_state_change().await;

        let control_api = daemon.control_api_url().await;
        let state = DaemonStateFile {
            schema_version: DAEMON_STATE_SCHEMA.to_string(),
            pid: std::process::id(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            headless: daemon.opts.headless,
            endpoint: daemon.opts.env.endpoint.clone(),
            control_api: control_api.clone(),
            started_at_rfc3339: now,
        };
        if let Err(err) = write_daemon_state(&paths, &state) {
            daemon.shutdown_services().await;
            return Err(err);
        }

        let weak = Arc::downgrade(&daemon);
        let handler: RpcHandlerFn = Arc::new(move |method, params| {
            let weak = weak.clone();
            Box::pin(async move {
                let Some(daemon) = weak.upgrade() else {
                    return Err(RpcError::unavailable("daemon is shutting down"));
                };
                daemon.handle_rpc(&method, params).await
            })
        });
        match start_ipc_server(&daemon.opts.env.endpoint, handler, shutdown.subscribe()).await {
            Ok(server) => {
                *daemon.ipc.lock().await = Some(server);
            }
            Err(err) => {
                daemon.shutdown_services().await;
                return Err(err);
            }
        }
        daemon.spawn_background_tasks();
        tracing::info!(
            pid = std::process::id(),
            endpoint = %daemon.opts.env.endpoint,
            control_api = %control_api.as_deref().unwrap_or("unavailable"),
            headless = daemon.opts.headless,
            policy_state = %daemon.gate.summary()["state"].as_str().unwrap_or("unknown"),
            "uiflowd ready"
        );
        Ok(daemon)
    }

    /// Start the daemon, wait for shutdown (IPC/`daemon.shutdown` or Ctrl-C),
    /// then stop services and the overlay.
    pub async fn run(
        opts: DaemonOptions,
        overlay: OverlayBridge,
        shutdown: ShutdownSignal,
    ) -> CoreResult<()> {
        let daemon = Daemon::start(opts, overlay, shutdown.clone()).await?;
        tokio::select! {
            _ = shutdown.wait() => {}
            _ = tokio::signal::ctrl_c() => {
                shutdown.shutdown();
            }
        }
        daemon.shutdown_services().await;
        daemon.overlay.shutdown();
        Ok(())
    }

    async fn control_api_url(&self) -> Option<String> {
        self.control.lock().await.as_ref().map(ControlApiHandle::base_url)
    }

    /// Stop IPC, control API, and background tasks; remove the daemon state file.
    pub async fn shutdown_services(&self) {
        tracing::info!("uiflowd shutting down");
        let ipc = self.ipc.lock().await.take();
        if let Some(server) = ipc {
            server.shutdown().await;
        }
        let control = self.control.lock().await.take();
        if let Some(handle) = control {
            handle.shutdown().await;
        }
        if let Ok(mut tasks) = self.tasks.lock() {
            for handle in tasks.drain(..) {
                handle.abort();
            }
        }
        let paths = &self.opts.env.paths;
        if let Ok(Some(state)) = read_daemon_state(paths) {
            if state.pid == std::process::id() {
                let _ = fs::remove_file(paths.daemon_state_file());
            }
        }
    }

    fn spawn_background_tasks(self: &Arc<Self>) {
        let mut tasks: Vec<JoinHandle<()>> = Vec::new();

        // Visual signal -> overlay state.
        {
            let mut visual_rx = self.plane.visual.subscribe();
            let overlay = self.overlay.clone();
            let signal = self.shutdown.clone();
            tasks.push(tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = signal.wait() => break,
                        changed = visual_rx.changed() => {
                            if changed.is_err() {
                                break;
                            }
                            let state = visual_rx.borrow_and_update().as_ref().map(|signal| signal.state);
                            if let Some(state) = state {
                                overlay.set_state(state);
                            }
                        }
                    }
                }
            }));
        }

        // Event bus -> workflow dispatch.
        {
            let mut events_rx = self.plane.event_bus.subscribe();
            let weak: Weak<Daemon> = Arc::downgrade(self);
            let signal = self.shutdown.clone();
            tasks.push(tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = signal.wait() => break,
                        received = events_rx.recv() => {
                            match received {
                                Ok(event) => {
                                    let Some(daemon) = weak.upgrade() else { break; };
                                    let _guard = daemon.state_lock.lock().await;
                                    if let Err(err) = daemon.handle_event_locked(&event).await {
                                        tracing::warn!("event dispatch failed for '{}': {err}", event.kind);
                                    }
                                }
                                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                                    tracing::warn!("event bus lagged; skipped {skipped} event(s)");
                                }
                                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                            }
                        }
                    }
                }
            }));
        }

        // Polling FS watcher with self-write suppression.
        if self.opts.watch_enabled {
            let weak: Weak<Daemon> = Arc::downgrade(self);
            let signal = self.shutdown.clone();
            let interval_duration = self.opts.watch_interval;
            tasks.push(tokio::spawn(async move {
                let mut interval = tokio::time::interval(interval_duration);
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    tokio::select! {
                        _ = signal.wait() => break,
                        _ = interval.tick() => {
                            let Some(daemon) = weak.upgrade() else { break; };
                            let changes = daemon.fs_tick();
                            if !changes.is_empty() {
                                for change in changes {
                                    let event = fs_change_event(&change);
                                    daemon.plane.event_bus.publish(event);
                                }
                            }
                        }
                    }
                }
            }));
        }

        if let Ok(mut guard) = self.tasks.lock() {
            guard.extend(tasks);
        }
    }

    /// Snapshot tracked files, absorb self-writes, and return external changes.
    pub fn fs_tick(&self) -> Vec<FsChange> {
        let now = Instant::now();
        let absorbed_before = self.suppression.absorbed();
        let changes = {
            let mut watcher = self
                .watcher
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            watcher.scan(&self.suppression, now)
        };
        let absorbed = self.suppression.absorbed().saturating_sub(absorbed_before);
        if absorbed > 0 {
            self.fs_suppressed.fetch_add(absorbed, Ordering::SeqCst);
        }
        if !changes.is_empty() {
            self.fs_events
                .fetch_add(changes.len() as u64, Ordering::SeqCst);
        }
        changes
    }

    /// Record self-writes/deletes in the suppression table (2 s TTL) and start
    /// tracking paths that are not tracked yet.
    pub fn register_self_writes(&self, paths: &[PathBuf]) {
        for path in paths {
            match fs::read(path) {
                Ok(bytes) => {
                    self.suppression.record_write(path, &bytes);
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    self.suppression.record_delete(path);
                }
                Err(err) => {
                    tracing::warn!("cannot read self-written file '{}': {err}", path.display());
                    continue;
                }
            }
            let mut watcher = self
                .watcher
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            watcher.track_if_absent(path.clone());
        }
    }

    async fn refresh_watch_targets(&self, theme: Option<&ThemeManifest>) {
        let paths = &self.opts.env.paths;
        let mut extra: Vec<PathBuf> = vec![
            paths.active_pack_file(),
            paths.workspace_state_file(),
            paths.trust_file(),
            paths.policy_file(),
        ];
        if let Some(theme) = theme {
            match watch_paths_for_theme(&self.opts.env, theme).await {
                Ok(mut planned) => extra.append(&mut planned),
                Err(err) => tracing::debug!("cannot compute watch targets: {err}"),
            }
        }
        let mut watcher = self
            .watcher
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for path in extra {
            watcher.track_if_absent(path);
        }
    }

    fn sync_runner_from_workspace(&self) {
        if let Ok(workspace) = read_workspace_state(&self.opts.env.paths) {
            let state = WorkspaceState {
                active_theme_id: workspace.theme_id,
                active_mode_id: workspace.mode_id,
                avatar_state: workspace.avatar_state,
            };
            if let Err(err) = self.runner.restore_state(state) {
                tracing::warn!("cannot sync workflow runner state: {err}");
            }
        }
    }

    fn set_avatar_state(&self, state: AvatarState) {
        let signal = VisualSignal {
            agent_id: "uiflowd".to_string(),
            state,
            label: None,
            updated_at_rfc3339: now_rfc3339(),
        };
        if let Err(err) = self.plane.visual.set(signal) {
            tracing::warn!("cannot publish visual signal: {err}");
        }
        self.overlay.set_state(state);
    }

    /// Reload active pack/workspace state into the overlay, watcher, and runner.
    pub async fn after_state_change(&self) {
        let paths = &self.opts.env.paths;
        let theme: Option<ThemeManifest> = match read_active_pack(paths) {
            Ok(Some(active)) => match StarterPack::load_dir(Path::new(&active.root)) {
                Ok(pack) => {
                    self.overlay.load_avatar(pack.avatar.clone(), pack.root.clone());
                    Some(pack.theme)
                }
                Err(err) => {
                    tracing::warn!("active pack root '{}' is invalid: {err}", active.root);
                    None
                }
            },
            _ => None,
        };
        self.refresh_watch_targets(theme.as_ref()).await;
        let workspace = read_workspace_state(paths).unwrap_or_default();
        self.set_avatar_state(workspace.avatar_state);
        self.sync_runner_from_workspace();
    }

    // -----------------------------------------------------------------------
    // RPC handling
    // -----------------------------------------------------------------------

    pub async fn handle_rpc(self: &Arc<Self>, method: &str, params: Value) -> RpcResult {
        let map = params_object(&params)?;
        match method {
            "daemon.ping" => Ok(json!({
                "pong": true,
                "pid": std::process::id(),
                "version": env!("CARGO_PKG_VERSION"),
                "headless": self.opts.headless,
                "started_at_rfc3339": self.started_at,
            })),
            "daemon.status" => self.status_json().await,
            "daemon.shutdown" => {
                let signal = self.shutdown.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    signal.shutdown();
                });
                Ok(json!({ "shutting_down": true }))
            }
            "daemon.undo" => self.rpc_undo(map).await,
            "daemon.pause" => self.rpc_pause(map),
            "daemon.reload" => {
                self.after_state_change().await;
                Ok(json!({ "reloaded": true, "status": self.status_json().await? }))
            }
            "packs.list" => {
                let packs: Vec<Value> = load_available_packs(
                    &self.opts.env.bundled_packs_dir,
                    &self.opts.env.paths.packs_dir(),
                )
                .iter()
                .map(pack_summary)
                .collect();
                let active = read_active_pack(&self.opts.env.paths)?;
                Ok(json!({ "packs": packs, "active_pack": active }))
            }
            "pack.diff" => {
                let pack = required_string(map, "pack")?;
                diff_pack_with(&self.opts.env, pack, &self.gate)
                    .await
                    .map_err(|err| RpcError::from_core(&err))
            }
            "pack.apply" => self.rpc_pack_apply(map).await,
            "mode.list" => list_modes(&self.opts.env).map_err(|err| RpcError::from_core(&err)),
            "mode.switch" => {
                let mode = required_string(map, "mode").or_else(|_| required_string(map, "name"))?;
                let _guard = self.state_lock.lock().await;
                self.mode_switch_locked(mode)
                    .await
                    .map_err(|err| RpcError::from_core(&err))
            }
            "overlay.status" => {
                let visual = self.plane.visual.current();
                Ok(json!({
                    "available": self.overlay.is_available(),
                    "paused": self.paused.load(Ordering::SeqCst),
                    "state": visual.as_ref().map(|signal| avatar_state_label(signal.state)),
                }))
            }
            "overlay.set_state" => self.rpc_overlay_set_state(map),
            "policy.status" => Ok(self.gate.summary()),
            "audit.verify" => match verify_chain(self.opts.env.paths.audit_ledger()) {
                Ok(status) => Ok(json!({
                    "ok": true,
                    "entries": status.entries,
                    "head_hash": status.head_hash,
                    "ledger": self.opts.env.paths.audit_ledger().display().to_string(),
                })),
                Err(err) => Ok(json!({
                    "ok": false,
                    "error": err.to_string(),
                    "ledger": self.opts.env.paths.audit_ledger().display().to_string(),
                })),
            },
            "event.emit" => self.rpc_event_emit(map).await,
            "fs.status" => {
                let tracked = {
                    let watcher = self
                        .watcher
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    watcher.tracked()
                };
                Ok(json!({
                    "enabled": self.opts.watch_enabled,
                    "interval_ms": self.opts.watch_interval.as_millis() as u64,
                    "tracked": tracked.len(),
                    "tracked_paths": tracked.iter().map(|path| path.display().to_string()).collect::<Vec<_>>(),
                    "events": self.fs_events.load(Ordering::SeqCst),
                    "suppressed": self.fs_suppressed.load(Ordering::SeqCst),
                    "pending_suppressions": self.suppression.len(),
                    "ttl_ms": crate::watcher::SELF_WRITE_TTL.as_millis() as u64,
                }))
            }
            "tray.menu" => self.tray_menu_json(),
            "tray.invoke" => self.rpc_tray_invoke(map).await,
            other => Err(RpcError::method_not_found(other)),
        }
    }

    async fn rpc_pack_apply(&self, map: &Map<String, Value>) -> RpcResult {
        let pack = required_string(map, "pack")?;
        let dry_run = optional_bool(map, "dry_run")?.unwrap_or(false);
        let _guard = self.state_lock.lock().await;
        let options = ApplyOptions {
            dry_run,
            headless: self.opts.headless,
            target_filter: None,
        };
        let report = apply_pack_with(
            &self.opts.env,
            pack,
            &options,
            &self.gate,
            &self.plane.audit,
            &self.patcher,
            &daemon_actor(),
        )
        .await
        .map_err(|err| RpcError::from_core(&err))?;
        if !dry_run && report.changed {
            let user_home = self.opts.env.paths.user_home();
            let mut changed: Vec<PathBuf> = report
                .files_written
                .iter()
                .map(|label| resolve_display_path(user_home, label))
                .collect();
            changed.extend(
                report
                    .files_removed
                    .iter()
                    .map(|label| resolve_display_path(user_home, label)),
            );
            self.register_self_writes(&changed);
            self.after_state_change().await;
        }
        Ok(serde_json::to_value(report)?)
    }

    async fn rpc_undo(&self, map: &Map<String, Value>) -> RpcResult {
        let tx_id = optional_string(map, "tx_id")?;
        let _guard = self.state_lock.lock().await;
        let report = undo_transaction(
            &self.opts.env,
            Some(&self.plane.audit),
            &daemon_actor(),
            tx_id,
        )
        .await
        .map_err(|err| RpcError::from_core(&err))?;
        let user_home = self.opts.env.paths.user_home();
        let mut changed: Vec<PathBuf> = report
            .restored
            .iter()
            .chain(report.removed.iter())
            .chain(report.agent_restored.iter())
            .map(|label| resolve_display_path(user_home, label))
            .collect();
        changed.push(self.opts.env.paths.active_pack_file());
        changed.push(self.opts.env.paths.workspace_state_file());
        self.register_self_writes(&changed);
        self.after_state_change().await;
        Ok(serde_json::to_value(report)?)
    }

    fn rpc_pause(&self, map: &Map<String, Value>) -> RpcResult {
        let requested = optional_bool(map, "paused")?;
        let next = match requested {
            Some(value) => value,
            None => !self.paused.load(Ordering::SeqCst),
        };
        self.paused.store(next, Ordering::SeqCst);
        let overlay_applied = self.overlay.set_suspended(next);
        Ok(json!({
            "paused": next,
            "overlay_available": self.overlay.is_available(),
            "overlay_applied": overlay_applied,
        }))
    }

    fn rpc_overlay_set_state(&self, map: &Map<String, Value>) -> RpcResult {
        let raw = required_string(map, "state")?;
        let state = parse_avatar_state(raw).map_err(|err| RpcError::from_core(&err))?;
        self.set_avatar_state(state);
        Ok(json!({
            "state": avatar_state_label(state),
            "overlay_available": self.overlay.is_available(),
        }))
    }

    async fn rpc_event_emit(&self, map: &Map<String, Value>) -> RpcResult {
        let state_raw = optional_string(map, "state")?;
        let kind_raw = optional_string(map, "kind")?;
        let source = optional_string(map, "source")?.unwrap_or("uiflow-cli").to_string();
        let mut payload = match map.get("payload") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(object)) => object.clone(),
            Some(_) => return Err(RpcError::invalid_params("'payload' must be an object")),
        };
        let kind = match (state_raw, kind_raw) {
            (Some(state), _) => {
                let parsed = parse_avatar_state(state).map_err(|err| RpcError::from_core(&err))?;
                payload.insert("state".to_string(), json!(avatar_state_label(parsed)));
                "avatar.state".to_string()
            }
            (None, Some(kind)) if !kind.trim().is_empty() => kind.trim().to_string(),
            _ => return Err(RpcError::invalid_params("either 'state' or 'kind' is required")),
        };
        let event = Event {
            id: random_hex(8),
            kind,
            source,
            severity: EventSeverity::Info,
            timestamp_rfc3339: now_rfc3339(),
            payload: Value::Object(payload),
        };
        let _guard = self.state_lock.lock().await;
        self.handle_event_locked(&event)
            .await
            .map_err(|err| RpcError::from_core(&err))
    }

    async fn mode_switch_locked(&self, mode: &str) -> CoreResult<Value> {
        let value = switch_mode(
            &self.opts.env,
            &self.gate,
            &self.plane.audit,
            &daemon_actor(),
            mode,
        )
        .await?;
        self.register_self_writes(&[self.opts.env.paths.workspace_state_file()]);
        if let Some(state) = value.get("avatar_state").and_then(Value::as_str) {
            if let Ok(parsed) = parse_avatar_state(state) {
                self.set_avatar_state(parsed);
            }
        }
        self.sync_runner_from_workspace();
        Ok(value)
    }

    /// Process one normalized event (already holding `state_lock`).
    async fn handle_event_locked(&self, event: &Event) -> CoreResult<Value> {
        self.events_handled.fetch_add(1, Ordering::SeqCst);
        let mut avatar_state: Option<AvatarState> = None;

        if event.kind == "avatar.state" {
            if let Some(raw) = event.payload.get("state").and_then(Value::as_str) {
                let state = parse_avatar_state(raw)?;
                self.set_avatar_state(state);
                avatar_state = Some(state);
                // Keep the workflow runner in step with the emitted avatar state so
                // mode-enter defaults (e.g. a resting mode's "sleeping") do not
                // override an explicit `emit`.
                let current = read_workspace_state(&self.opts.env.paths).unwrap_or_default();
                let synced = WorkspaceState {
                    active_theme_id: current.theme_id,
                    active_mode_id: current.mode_id,
                    avatar_state: state,
                };
                if let Err(err) = self.runner.restore_state(synced) {
                    tracing::warn!("cannot sync workflow runner state: {err}");
                }
            }
        }

        let active = read_active_pack(&self.opts.env.paths)?;
        let mut workflow_json: Option<Value> = None;
        if let Some(active) = active {
            match StarterPack::load_dir(Path::new(&active.root)) {
                Ok(pack) => {
                    let report = self.runner.dispatch_detailed(&pack.workflow, event).await?;
                    for notification in &report.notifications {
                        tracing::info!(
                            title = %notification.title,
                            message = %notification.message,
                            "workflow notification"
                        );
                    }
                    for request in &report.escalations {
                        self.audit_escalation(request, &pack.workflow.id).await;
                        self.overlay.show_escalation(request.clone());
                    }
                    for shim in &report.approved_shims {
                        tracing::warn!(
                            shim_id = %shim.shim_id,
                            "trusted L3 shim approved; uiflowd never executes shims automatically"
                        );
                        let mut metadata = Map::new();
                        metadata.insert("shim_id".to_string(), json!(shim.shim_id));
                        metadata.insert("digest".to_string(), json!(shim.digest));
                        metadata.insert("workflow_id".to_string(), json!(pack.workflow.id));
                        metadata.insert("executed".to_string(), json!(false));
                        let entry = pending_entry(
                            daemon_actor(),
                            "shim.execute",
                            format!("shim:{}", shim.shim_id),
                            CapabilityTier::L3Shim,
                            AuditDecision::Escalated,
                            self.gate
                                .active_policy()
                                .map(|policy| policy.policy_id.clone()),
                            "shim approved by trust + policy; host execution required (not executed by uiflowd)".to_string(),
                            metadata,
                        );
                        self.plane.audit.record(entry).await?;
                    }

                    let next_state = report.state.clone();
                    let workspace = read_workspace_state(&self.opts.env.paths)?;
                    let changed = workspace.theme_id != next_state.active_theme_id
                        || workspace.mode_id != next_state.active_mode_id
                        || workspace.avatar_state != next_state.avatar_state;
                    if changed || !report.matched_rules.is_empty() {
                        let updated = WorkspaceStateFile {
                            schema_version: WORKSPACE_STATE_SCHEMA.to_string(),
                            pack_id: workspace.pack_id.or(Some(pack.id.clone())),
                            mode_id: next_state.active_mode_id.clone(),
                            theme_id: next_state.active_theme_id.clone(),
                            avatar_state: next_state.avatar_state,
                            updated_at_rfc3339: now_rfc3339(),
                        };
                        write_workspace_state(&self.opts.env.paths, &updated)?;
                        self.register_self_writes(&[self.opts.env.paths.workspace_state_file()]);
                    }
                    self.set_avatar_state(next_state.avatar_state);
                    avatar_state = Some(next_state.avatar_state);
                    workflow_json = Some(json!({
                        "workflow_id": report.workflow_id,
                        "matched_rules": report.matched_rules,
                        "actions_executed": report.actions_executed(),
                        "notifications": report.notifications.iter().map(|notification| json!({
                            "rule_id": notification.rule_id,
                            "title": notification.title,
                            "message": notification.message,
                        })).collect::<Vec<_>>(),
                        "escalations": report.escalations.len(),
                        "approved_shims": report.approved_shims.len(),
                        "blocked_l3": report.blocked_l3,
                    }));
                }
                Err(err) => {
                    tracing::warn!(
                        "active pack root '{}' is invalid; event '{}' not dispatched: {err}",
                        active.root,
                        event.kind
                    );
                }
            }
        }

        Ok(json!({
            "event_id": event.id,
            "kind": event.kind,
            "handled": true,
            "workflow": workflow_json,
            "avatar_state": avatar_state.map(avatar_state_label),
        }))
    }

    async fn audit_escalation(&self, request: &EscalationRequest, workflow_id: &str) {
        let mut metadata = Map::new();
        metadata.insert("request_id".to_string(), json!(request.request_id));
        metadata.insert("workflow_id".to_string(), json!(workflow_id));
        metadata.insert("timeout_secs".to_string(), json!(request.timeout_secs));
        let actor = AuditActor {
            kind: AuditActorKind::Workflow,
            id: format!("workflow:{workflow_id}"),
            session_id: None,
        };
        let entry = pending_entry(
            actor,
            "escalation.requested",
            format!("{}:{}", request.action, request.target),
            request.capability_tier,
            AuditDecision::Escalated,
            self.gate
                .active_policy()
                .map(|policy| policy.policy_id.clone()),
            request.reason.clone(),
            metadata,
        );
        if let Err(err) = self.plane.audit.record(entry).await {
            tracing::warn!("cannot audit escalation request: {err}");
        }
    }

    async fn status_json(&self) -> RpcResult {
        let paths = &self.opts.env.paths;
        let active = read_active_pack(paths)?;
        let workspace = read_workspace_state(paths)?;
        let packs: Vec<Value> = load_available_packs(
            &self.opts.env.bundled_packs_dir,
            &paths.packs_dir(),
        )
        .iter()
        .map(|pack| json!({ "id": pack.id, "name": pack.theme.name, "version": pack.theme.version }))
        .collect();
        let audit = match verify_chain(paths.audit_ledger()) {
            Ok(status) => json!({
                "ok": true,
                "entries": status.entries,
                "head_hash": status.head_hash,
            }),
            Err(err) => json!({ "ok": false, "error": err.to_string() }),
        };
        let transactions = self.patcher.list_transactions().unwrap_or_default();
        let can_undo = transactions
            .iter()
            .any(|summary| summary.status == TxStatus::Committed);
        let tracked = self
            .watcher
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .tracked()
            .len();
        let visual = self.plane.visual.current();
        let control_api = self.control_api_url().await;
        let paused = self.paused.load(Ordering::SeqCst);
        let avatar_state = visual
            .as_ref()
            .map(|signal| signal.state)
            .unwrap_or(workspace.avatar_state);
        Ok(json!({
            "running": true,
            "pid": std::process::id(),
            "version": env!("CARGO_PKG_VERSION"),
            "headless": self.opts.headless,
            "ipc_endpoint": self.opts.env.endpoint,
            "control_api": control_api,
            "started_at_rfc3339": self.started_at,
            "uptime_secs": self.started_instant.elapsed().as_secs(),
            "pack_id": active.as_ref().map(|state| state.pack_id.clone()),
            "active_pack": active,
            "mode_id": workspace.mode_id,
            "theme_id": workspace.theme_id.clone().or_else(|| active.as_ref().map(|state| state.theme_id.clone())),
            "avatar_state": avatar_state_label(avatar_state),
            "paused": paused,
            "overlay": { "available": self.overlay.is_available(), "paused": paused },
            "policy": self.gate.summary(),
            "packs": packs,
            "audit": audit,
            "events_handled": self.events_handled.load(Ordering::SeqCst),
            "fs": {
                "enabled": self.opts.watch_enabled,
                "tracked": tracked,
                "events": self.fs_events.load(Ordering::SeqCst),
                "suppressed": self.fs_suppressed.load(Ordering::SeqCst),
                "pending_suppressions": self.suppression.len(),
            },
            "can_undo": can_undo,
            "transaction_count": transactions.len(),
        }))
    }

    fn tray_menu_json(&self) -> RpcResult {
        let paths = &self.opts.env.paths;
        let active = read_active_pack(paths)?;
        let workspace = read_workspace_state(paths)?;
        let mut mode_pair: Option<(String, String)> = None;
        if let Some(active) = &active {
            if let Ok(pack) = StarterPack::load_dir(Path::new(&active.root)) {
                let selected = workspace
                    .mode_id
                    .as_ref()
                    .and_then(|mode_id| pack.workflow.modes.iter().find(|mode| &mode.id == mode_id))
                    .or_else(|| pack.workflow.modes.first());
                if let Some(mode) = selected {
                    mode_pair = Some((mode.id.clone(), mode.label.clone()));
                }
            }
        }
        let can_undo = self
            .patcher
            .list_transactions()
            .map(|summaries| {
                summaries
                    .iter()
                    .any(|summary| summary.status == TxStatus::Committed)
            })
            .unwrap_or(false);
        let menu = tray_menu(
            self.paused.load(Ordering::SeqCst),
            mode_pair
                .as_ref()
                .map(|(id, label)| (id.as_str(), label.as_str())),
            can_undo,
        );
        Ok(serde_json::to_value(menu)?)
    }

    async fn rpc_tray_invoke(&self, map: &Map<String, Value>) -> RpcResult {
        let raw = required_string(map, "action")?;
        let action = TrayAction::parse(raw).ok_or_else(|| {
            RpcError::invalid_params(format!("unknown tray action '{raw}'"))
        })?;
        Ok(match action {
            TrayAction::PauseOverlay => {
                let paused = !self.paused.load(Ordering::SeqCst);
                self.paused.store(paused, Ordering::SeqCst);
                let applied = self.overlay.set_suspended(paused);
                TrayInvocation {
                    action: action.id().to_string(),
                    performed: true,
                    message: if paused {
                        "overlay paused".to_string()
                    } else {
                        "overlay resumed".to_string()
                    },
                    detail: json!({ "paused": paused, "overlay_available": self.overlay.is_available(), "overlay_applied": applied }),
                }
                .to_json()
            }
            TrayAction::SwitchMode => {
                let _guard = self.state_lock.lock().await;
                let paths = &self.opts.env.paths;
                let active = read_active_pack(paths)?;
                let Some(active) = active else {
                    return Ok(TrayInvocation {
                        action: action.id().to_string(),
                        performed: false,
                        message: "no active pack workflow".to_string(),
                        detail: json!({}),
                    }
                    .to_json());
                };
                let pack = StarterPack::load_dir(Path::new(&active.root)).map_err(|err| {
                    RpcError::from_core(&CoreError::Validation(format!(
                        "active pack at '{}' is invalid: {err}",
                        active.root
                    )))
                })?;
                let modes = &pack.workflow.modes;
                if modes.is_empty() {
                    return Ok(TrayInvocation {
                        action: action.id().to_string(),
                        performed: false,
                        message: "active workflow has no modes".to_string(),
                        detail: json!({}),
                    }
                    .to_json());
                }
                let workspace = read_workspace_state(paths)?;
                let next_index = match workspace.mode_id.as_deref().and_then(|current| {
                    modes.iter().position(|mode| mode.id == current)
                }) {
                    Some(index) => (index + 1) % modes.len(),
                    None => 0,
                };
                let next = modes.get(next_index).ok_or_else(|| {
                    RpcError::from_core(&CoreError::Internal("mode index out of range".into()))
                })?;
                let detail = self
                    .mode_switch_locked(&next.id)
                    .await
                    .map_err(|err| RpcError::from_core(&err))?;
                TrayInvocation {
                    action: action.id().to_string(),
                    performed: true,
                    message: format!("switched mode to '{}'", next.id),
                    detail,
                }
                .to_json()
            }
            TrayAction::OpenStudio => open_studio_invocation().to_json(),
            TrayAction::UndoLast => {
                let _guard = self.state_lock.lock().await;
                let report = undo_transaction(
                    &self.opts.env,
                    Some(&self.plane.audit),
                    &daemon_actor(),
                    None,
                )
                .await
                .map_err(|err| RpcError::from_core(&err))?;
                let user_home = self.opts.env.paths.user_home();
                let mut changed: Vec<PathBuf> = report
                    .restored
                    .iter()
                    .chain(report.removed.iter())
                    .chain(report.agent_restored.iter())
                    .map(|label| resolve_display_path(user_home, label))
                    .collect();
                changed.push(self.opts.env.paths.active_pack_file());
                changed.push(self.opts.env.paths.workspace_state_file());
                self.register_self_writes(&changed);
                self.after_state_change().await;
                TrayInvocation {
                    action: action.id().to_string(),
                    performed: true,
                    message: format!("rolled back transaction {}", report.tx_id),
                    detail: serde_json::to_value(&report)?,
                }
                .to_json()
            }
            TrayAction::Quit => {
                let signal = self.shutdown.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    signal.shutdown();
                });
                TrayInvocation {
                    action: action.id().to_string(),
                    performed: true,
                    message: "daemon shutting down".to_string(),
                    detail: json!({ "shutting_down": true }),
                }
                .to_json()
            }
        })
    }
}

fn fs_change_event(change: &FsChange) -> Event {
    Event {
        id: random_hex(8),
        kind: "fs.changed".to_string(),
        source: "fs-watcher".to_string(),
        severity: EventSeverity::Info,
        timestamp_rfc3339: now_rfc3339(),
        payload: json!({
            "path": change.path.display().to_string(),
            "change": change.kind,
            "sha256": change.sha256,
        }),
    }
}

/// Open FormaDeck Studio when `UIFLOW_STUDIO_BIN` or `UIFLOW_STUDIO_URL` is configured.
fn open_studio_invocation() -> TrayInvocation {
    let action = TrayAction::OpenStudio.id().to_string();
    if let Some(binary) = env::var_os("UIFLOW_STUDIO_BIN").filter(|value| !value.is_empty()) {
        return match std::process::Command::new(&binary).spawn() {
            Ok(child) => TrayInvocation {
                action,
                performed: true,
                message: format!("opened FormaDeck Studio (pid {})", child.id()),
                detail: json!({ "binary": PathBuf::from(&binary).display().to_string() }),
            },
            Err(err) => TrayInvocation {
                action,
                performed: false,
                message: format!("cannot start FormaDeck Studio: {err}"),
                detail: json!({ "binary": PathBuf::from(&binary).display().to_string() }),
            },
        };
    }
    if let Some(url) = env::var_os("UIFLOW_STUDIO_URL") {
        let url = url.to_string_lossy().trim().to_string();
        if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("uiflow://") {
            let spawn_result = if cfg!(target_os = "windows") {
                std::process::Command::new("cmd")
                    .args(["/C", "start", ""])
                    .arg(&url)
                    .spawn()
            } else if cfg!(target_os = "macos") {
                std::process::Command::new("open").arg(&url).spawn()
            } else {
                std::process::Command::new("xdg-open").arg(&url).spawn()
            };
            return match spawn_result {
                Ok(_) => TrayInvocation {
                    action,
                    performed: true,
                    message: format!("opened FormaDeck Studio at {url}"),
                    detail: json!({ "url": url }),
                },
                Err(err) => TrayInvocation {
                    action,
                    performed: false,
                    message: format!("cannot open FormaDeck Studio: {err}"),
                    detail: json!({ "url": url }),
                },
            };
        }
    }
    TrayInvocation {
        action,
        performed: false,
        message: "FormaDeck Studio is not configured (set UIFLOW_STUDIO_BIN or UIFLOW_STUDIO_URL)"
            .to_string(),
        detail: json!({}),
    }
}

fn params_object(params: &Value) -> Result<&Map<String, Value>, RpcError> {
    params
        .as_object()
        .ok_or_else(|| RpcError::invalid_params("params must be a JSON object"))
}

fn optional_string<'a>(
    map: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, RpcError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.as_str())),
        Some(_) => Err(RpcError::invalid_params(format!(
            "'{key}' must be a string"
        ))),
    }
}

fn required_string<'a>(map: &'a Map<String, Value>, key: &str) -> Result<&'a str, RpcError> {
    optional_string(map, key)?
        .ok_or_else(|| RpcError::invalid_params(format!("'{key}' string is required")))
}

fn optional_bool(map: &Map<String, Value>, key: &str) -> Result<Option<bool>, RpcError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(RpcError::invalid_params(format!(
            "'{key}' must be a boolean"
        ))),
    }
}

/// Status snapshot for `uiflow daemon status` and `uiflow doctor`.
pub async fn daemon_status_snapshot(env: &RuntimeEnv) -> Value {
    match ipc_call(
        &env.endpoint,
        "daemon.status",
        json!({}),
        Duration::from_millis(800),
    )
    .await
    {
        Ok(mut value) => {
            if let Some(object) = value.as_object_mut() {
                object.insert("running".to_string(), json!(true));
                object.insert("reachable".to_string(), json!(true));
            }
            value
        }
        Err(err) => {
            let state = read_daemon_state(&env.paths).ok().flatten();
            json!({
                "running": false,
                "reachable": false,
                "endpoint": env.endpoint,
                "error": err.to_string(),
                "state": state.map(|state| serde_json::to_value(state).unwrap_or(Value::Null)),
            })
        }
    }
}
