//! `uiflow` CLI definition (clap v4) and command dispatch.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use uiflow_control::audit::AuditService;
use uiflow_control::util::now_rfc3339;
use uiflow_control::{verify_chain, ControlPlane, EscalationBroker, McpServer, WrapOptions};
use uiflow_core::{CoreError, CoreResult};
use uiflow_engine::{
    parse_target, ConfigPatcher, ProjectOptions, SkillCompiler, TargetAgent,
};

use crate::apply::{
    apply_pack_with, cli_actor, diff_pack, undo_transaction, ApplyOptions, ApplyReport, UndoReport,
};
use crate::daemon::daemon_status_snapshot;
use crate::export::{create_encrypted_export, decrypt_export, export_summary};
use crate::hub;
use crate::ipc::{ipc_call, IpcError, DEFAULT_CALL_TIMEOUT};
use crate::modes::switch_mode;
use crate::paths::{RuntimeEnv, DEFAULT_CONTROL_FALLBACK};
use crate::policy::PolicyGate;
use crate::state::{
    avatar_state_label, parse_avatar_state, read_daemon_state,
};

/// FormaDeck workspace CLI.
#[derive(Debug, Parser)]
#[command(
    name = "uiflow",
    version,
    about = "FormaDeck workspace CLI: packs, modes, skills, hub, MCP, audit, export, daemon"
)]
pub struct Cli {
    /// Override the FormaDeck home directory (default: $UIFLOW_HOME or ~/.uiflow)
    #[arg(long, global = true, value_name = "DIR")]
    pub home: Option<PathBuf>,
    /// Emit machine-readable JSON
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check adapters, packs, policy, audit chain, and daemon reachability
    Doctor,
    /// Preview the changes a pack would make (no writes)
    Diff {
        /// Pack id, pack directory, or .zip archive
        pack: String,
    },
    /// Apply a pack to detected targets (policy-gated, all-or-nothing, undoable)
    Apply {
        /// Pack id, pack directory, or .zip archive
        pack: String,
        /// Preview without writing anything
        #[arg(long)]
        dry_run: bool,
        /// Skip coding-agent hook/statusline writes (terminals and editors still apply)
        #[arg(long)]
        headless: bool,
        /// Org policy URL or file path (verified Ed25519 JSON; fail-closed)
        #[arg(long, value_name = "URL|PATH")]
        policy: Option<String>,
    },
    /// Roll back the newest committed transaction or a specific transaction id
    Undo { tx_id: Option<String> },
    /// Switch the active workflow mode (policy-gated L2 action)
    Mode { name: String },
    /// Project canonical skills/commands into agent-native files
    Skills {
        #[command(subcommand)]
        command: SkillsCommand,
    },
    /// Search, install, or import packages
    Hub {
        #[command(subcommand)]
        command: HubCommand,
    },
    /// Run the agent-first MCP server over stdio
    Mcp {
        #[command(subcommand)]
        command: McpCommand,
    },
    /// Emit a companion avatar state (idle, thinking, working, success, warning, error, waiting_approval, sleeping)
    Emit { state: String },
    /// Run a command under the PTY wrapper and emit terminal events
    Wrap {
        /// Command and arguments after `--`
        #[arg(last = true, required = true, num_args = 1.., value_name = "CMD")]
        command: Vec<String>,
    },
    /// Audit ledger utilities
    Audit {
        #[command(subcommand)]
        command: AuditCommand,
    },
    /// Export workspace state (ChaCha20-Poly1305 encrypted)
    Export {
        /// Required: encrypt the export with a passphrase-derived key
        #[arg(long)]
        encrypted: bool,
        /// Write the encrypted envelope to this path instead of <uiflow_home>/exports/
        #[arg(long, value_name = "PATH")]
        output: Option<PathBuf>,
        /// Environment variable holding the export passphrase
        #[arg(long, value_name = "ENV", default_value = "UIFLOW_EXPORT_PASSPHRASE")]
        passphrase_env: String,
    },
    /// Manage the background daemon (`uiflowd`)
    Daemon {
        #[command(subcommand)]
        command: DaemonCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum SkillsCommand {
    /// Compile and write skills/commands to agent targets
    Sync {
        /// Target agent (repeatable; default: claude-code, opencode, codex-cli, gemini-cli, freebuff)
        #[arg(long = "target", value_name = "TARGET")]
        targets: Vec<String>,
        /// Overwrite managed files whose payload was edited after the last write
        #[arg(long)]
        allow_modified_overwrite: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum HubCommand {
    /// Search registered package indices
    Search {
        query: String,
        /// Maximum number of results
        #[arg(long)]
        limit: Option<usize>,
        /// Registry index URL (default: $UIFLOW_REGISTRY_URL or the community index)
        #[arg(long, value_name = "URL")]
        registry_url: Option<String>,
    },
    /// Download, signature-verify, and install a package
    Install {
        package: String,
        /// Pin a specific package version
        #[arg(long)]
        version: Option<String>,
        /// Registry index URL (default: $UIFLOW_REGISTRY_URL or the community index)
        #[arg(long, value_name = "URL")]
        registry_url: Option<String>,
    },
    /// Import a local pack directory, manifest file (JSON/tinted YAML), or .zip archive
    Import { path: String },
}

#[derive(Debug, Subcommand)]
pub enum McpCommand {
    /// Serve MCP over stdin/stdout (JSON-RPC, newline-delimited)
    Serve,
}

#[derive(Debug, Subcommand)]
pub enum AuditCommand {
    /// Verify the SHA-256 hash chain of the audit ledger
    Verify {
        /// Ledger file (default: <uiflow_home>/audit/ledger.jsonl)
        #[arg(long, value_name = "FILE")]
        path: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum DaemonCommand {
    /// Start `uiflowd` in the background and wait until it answers IPC
    Start {
        /// Run without the desktop overlay
        #[arg(long)]
        headless: bool,
        /// Org policy URL or file path passed to the daemon
        #[arg(long, value_name = "URL|PATH")]
        policy: Option<String>,
        /// Loopback control API listen address (default 127.0.0.1:17777)
        #[arg(long, value_name = "ADDR")]
        control_addr: Option<String>,
        /// Disable the polling filesystem watcher
        #[arg(long)]
        no_watch: bool,
    },
    /// Ask the running daemon to shut down
    Stop,
    /// Show daemon status (via IPC, falling back to the state file)
    Status,
}

struct CommandOutput {
    value: Value,
    human: String,
    exit_code: i32,
}

impl CommandOutput {
    fn ok(value: Value, human: impl Into<String>) -> Self {
        Self {
            value,
            human: human.into(),
            exit_code: 0,
        }
    }
}

fn print_output(json_mode: bool, output: &CommandOutput) {
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&output.value)
                .unwrap_or_else(|_| output.value.to_string())
        );
    } else if !output.human.is_empty() {
        println!("{}", output.human);
    }
}

fn print_error(json_mode: bool, err: &CoreError) {
    if json_mode {
        let value = json!({ "ok": false, "error": err.to_string() });
        println!(
            "{}",
            serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
        );
    } else {
        eprintln!("error: {err}");
    }
}

/// Run the parsed CLI and return the process exit code.
pub async fn run(cli: Cli) -> i32 {
    let json_mode = cli.json;
    match dispatch(cli).await {
        Ok(output) => {
            print_output(json_mode, &output);
            output.exit_code
        }
        Err(err) => {
            print_error(json_mode, &err);
            1
        }
    }
}

fn ipc_to_core(err: IpcError) -> CoreError {
    match err {
        IpcError::Remote(rpc) => match rpc.code {
            crate::ipc::POLICY_DENIED => CoreError::PolicyDenied(rpc.message),
            crate::ipc::NOT_FOUND => CoreError::NotFound(rpc.message),
            crate::ipc::INVALID_PARAMS => CoreError::Validation(rpc.message),
            _ => CoreError::Internal(format!("daemon error: {}", rpc.message)),
        },
        IpcError::Unavailable(message) => {
            CoreError::Internal(format!("daemon unavailable: {message}"))
        }
        IpcError::Protocol(message) => CoreError::Internal(format!("IPC protocol error: {message}")),
    }
}

fn count_array(value: &Value, pointer: &str) -> usize {
    value
        .pointer(pointer)
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0)
}

async fn dispatch(cli: Cli) -> CoreResult<CommandOutput> {
    let json_mode = cli.json;
    let home = cli.home.clone();
    let env = RuntimeEnv::discover(home.as_deref(), None, None)?;
    match cli.command {
        Command::Doctor => {
            let value = crate::doctor::run_doctor(&env).await?;
            let ok = value["ok"].as_bool().unwrap_or(false);
            let daemon_running = value["daemon"]["running"].as_bool().unwrap_or(false);
            let human = format!(
                "FormaDeck doctor: {}\n  home: {}\n  adapters detected: {}/{}\n  packs: {}\n  policy: {}\n  audit: {} entries\n  daemon: {}",
                if ok { "OK" } else { "ATTENTION" },
                value["uiflow_home"].as_str().unwrap_or(""),
                value["adapters"]["detected"].as_u64().unwrap_or(0),
                value["adapters"]["total"].as_u64().unwrap_or(0),
                count_array(&value, "/packs"),
                value["policy"]["state"].as_str().unwrap_or("unknown"),
                value["audit"]["entries"].as_u64().unwrap_or(0),
                if daemon_running { "running" } else { "stopped" },
            );
            Ok(CommandOutput::ok(value, human))
        }
        Command::Diff { pack } => {
            let value = diff_pack(&env, &pack).await?;
            let mut lines = vec![format!(
                "Diff for pack '{}' ({}) — no files written",
                value["pack"]["id"].as_str().unwrap_or(&pack),
                value["pack"]["name"].as_str().unwrap_or("")
            )];
            let targets = value["targets"].as_array().cloned().unwrap_or_default();
            let mut detected = 0usize;
            for target in &targets {
                let status = target["status"].as_str().unwrap_or("");
                if status == "not_detected" {
                    continue;
                }
                detected += 1;
                lines.push(format!(
                    "  [{}] {} ({})",
                    status,
                    target["adapter_id"].as_str().unwrap_or(""),
                    target["kind"].as_str().unwrap_or("")
                ));
                if let Some(preview) = target["preview"].as_str() {
                    for line in preview.lines().take(40) {
                        lines.push(format!("      {line}"));
                    }
                }
                if let Some(note) = target["note"].as_str() {
                    lines.push(format!("      note: {note}"));
                }
            }
            if detected == 0 {
                lines.push(
                    "  no supported terminal, editor, or agent target was detected".to_string(),
                );
            }
            Ok(CommandOutput::ok(value, lines.join("\n")))
        }
        Command::Apply {
            pack,
            dry_run,
            headless,
            policy,
        } => {
            let gate = PolicyGate::load_resolved(policy.as_deref(), &env.paths);
            let patcher = ConfigPatcher::new(env.paths.uiflow_home());
            let audit = AuditService::with_ledger(env.paths.audit_ledger())?;
            let options = ApplyOptions {
                dry_run,
                headless,
                target_filter: None,
            };
            let report: ApplyReport =
                apply_pack_with(&env, &pack, &options, &gate, &audit, &patcher, &cli_actor())
                    .await?;
            if !dry_run && report.changed {
                // Let a running daemon refresh its overlay and watcher targets.
                let _ = ipc_call(
                    &env.endpoint,
                    "daemon.reload",
                    json!({}),
                    Duration::from_millis(700),
                )
                .await;
            }
            let value = serde_json::to_value(&report)?;
            let mut lines = Vec::new();
            if report.dry_run {
                lines.push(format!(
                    "Dry run for pack '{}' ({}) — no files written",
                    report.pack_id, report.pack_name
                ));
            } else if report.changed {
                lines.push(format!(
                    "Applied pack '{}' ({}) in transaction {}",
                    report.pack_id,
                    report.pack_name,
                    report.tx_id.clone().unwrap_or_default()
                ));
            } else {
                lines.push(format!(
                    "Pack '{}' ({}) is already up to date — nothing to do",
                    report.pack_id, report.pack_name
                ));
            }
            for target in &report.targets {
                if target.status == "not_detected" {
                    continue;
                }
                lines.push(format!(
                    "  [{}] {} — {}",
                    target.status, target.adapter_id, target.display_name
                ));
                if target.status != "unchanged" {
                    if let Some(note) = &target.note {
                        lines.push(format!("      {note}"));
                    }
                }
                if report.dry_run {
                    if let Some(preview) = &target.preview {
                        for line in preview.lines().take(25) {
                            lines.push(format!("      {line}"));
                        }
                    }
                }
            }
            if !report.files_written.is_empty() {
                lines.push(format!(
                    "  files written: {}",
                    report.files_written.join(", ")
                ));
            }
            if !report.files_removed.is_empty() {
                lines.push(format!(
                    "  files removed: {}",
                    report.files_removed.join(", ")
                ));
            }
            Ok(CommandOutput::ok(value, lines.join("\n")))
        }
        Command::Undo { tx_id } => {
            let value = match ipc_call(
                &env.endpoint,
                "daemon.undo",
                json!({ "tx_id": tx_id }),
                DEFAULT_CALL_TIMEOUT,
            )
            .await
            {
                Ok(value) => value,
                Err(IpcError::Unavailable(_)) => {
                    let audit = AuditService::with_ledger(env.paths.audit_ledger())?;
                    let report: UndoReport =
                        undo_transaction(&env, Some(&audit), &cli_actor(), tx_id.as_deref())
                            .await?;
                    let _ = ipc_call(
                        &env.endpoint,
                        "daemon.reload",
                        json!({}),
                        Duration::from_millis(500),
                    )
                    .await;
                    serde_json::to_value(report)?
                }
                Err(other) => return Err(ipc_to_core(other)),
            };
            let human = format!(
                "Undid transaction {} (restored {}, removed {}, restored agent files {}){}",
                value["tx_id"].as_str().unwrap_or(""),
                count_array(&value, "/restored"),
                count_array(&value, "/removed"),
                count_array(&value, "/agent_restored"),
                if value["already_rolled_back"].as_bool().unwrap_or(false) {
                    " [already rolled back]"
                } else {
                    ""
                }
            );
            Ok(CommandOutput::ok(value, human))
        }
        Command::Mode { name } => {
            let value = match ipc_call(
                &env.endpoint,
                "mode.switch",
                json!({ "mode": name }),
                DEFAULT_CALL_TIMEOUT,
            )
            .await
            {
                Ok(value) => value,
                Err(IpcError::Unavailable(_)) => {
                    let gate = PolicyGate::load_resolved(None, &env.paths);
                    let audit = AuditService::with_ledger(env.paths.audit_ledger())?;
                    let value = switch_mode(&env, &gate, &audit, &cli_actor(), &name).await?;
                    let _ = ipc_call(
                        &env.endpoint,
                        "daemon.reload",
                        json!({}),
                        Duration::from_millis(500),
                    )
                    .await;
                    value
                }
                Err(other) => return Err(ipc_to_core(other)),
            };
            let human = format!(
                "Mode switched to '{}'{} (theme: {})",
                value["mode_id"].as_str().unwrap_or(&name),
                value["from"]
                    .as_str()
                    .map(|from| format!(" from '{from}'"))
                    .unwrap_or_default(),
                value["theme_id"].as_str().unwrap_or("unchanged")
            );
            Ok(CommandOutput::ok(value, human))
        }
        Command::Skills {
            command:
                SkillsCommand::Sync {
                    targets,
                    allow_modified_overwrite,
                },
        } => {
            let target_list: Vec<TargetAgent> = if targets.is_empty() {
                TargetAgent::DEFAULT_TARGETS.to_vec()
            } else {
                let mut list = Vec::new();
                for raw in &targets {
                    let target = parse_target(raw)?;
                    if !list.contains(&target) {
                        list.push(target);
                    }
                }
                list
            };
            let compiler = SkillCompiler::new(env.paths.user_home());
            let options = ProjectOptions::new()
                .with_allow_modified_overwrite(allow_modified_overwrite);
            let reports = compiler.project_all(&target_list, &options)?;
            let mut written = 0usize;
            let mut unchanged = 0usize;
            let mut skipped = 0usize;
            let mut report_values = Vec::new();
            for report in &reports {
                written += report.written.len();
                unchanged += report.unchanged.len();
                skipped += report.skipped.len();
                report_values.push(json!({
                    "target": report.target.as_str(),
                    "written": report.written.iter().map(|file| json!({
                        "id": file.id,
                        "path": file.path.display().to_string(),
                        "sha256": file.sha256,
                    })).collect::<Vec<_>>(),
                    "unchanged": report.unchanged.len(),
                    "skipped": report.skipped.iter().map(|conflict| json!({
                        "filename": conflict.filename,
                        "path": conflict.path.display().to_string(),
                        "reason": conflict.reason,
                    })).collect::<Vec<_>>(),
                    "tx_id": report.tx_id,
                    "backup_dir": report.backup_dir.as_ref().map(|path| path.display().to_string()),
                }));
            }
            let value = json!({
                "uiflow_dir": compiler.uiflow_dir().display().to_string(),
                "targets": report_values,
                "written": written,
                "unchanged": unchanged,
                "skipped": skipped,
            });
            let human = format!(
                "Skills sync: {} written, {} unchanged, {} skipped across {} target(s)",
                written,
                unchanged,
                skipped,
                reports.len()
            );
            Ok(CommandOutput::ok(value, human))
        }
        Command::Hub { command } => match command {
            HubCommand::Search {
                query,
                limit,
                registry_url,
            } => {
                let value = hub::search(registry_url.as_deref(), &query, limit).await?;
                let lines: Vec<String> = value["packages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|package| {
                        format!(
                            "{} {} — {} [{}]",
                            package["id"].as_str().unwrap_or(""),
                            package["version"].as_str().unwrap_or(""),
                            package["name"].as_str().unwrap_or(""),
                            package["kind"].as_str().unwrap_or("")
                        )
                    })
                    .collect();
                let human = if lines.is_empty() {
                    format!("No packages matched '{query}'")
                } else {
                    lines.join("\n")
                };
                Ok(CommandOutput::ok(value, human))
            }
            HubCommand::Install {
                package,
                version,
                registry_url,
            } => {
                let value = hub::install(
                    registry_url.as_deref(),
                    &env.paths,
                    &package,
                    version.as_deref(),
                )
                .await?;
                let human = format!(
                    "Installed {} {} -> {}",
                    value["package_id"].as_str().unwrap_or(&package),
                    value["version"].as_str().unwrap_or(""),
                    value["installed"]["path"].as_str().unwrap_or("")
                );
                Ok(CommandOutput::ok(value, human))
            }
            HubCommand::Import { path } => {
                let value = hub::import(&env.paths, &path)?;
                let human = format!(
                    "Imported {} '{}' -> {}",
                    value["kind"].as_str().unwrap_or("package"),
                    value["id"].as_str().unwrap_or(""),
                    value["path"].as_str().unwrap_or("")
                );
                Ok(CommandOutput::ok(value, human))
            }
        },
        Command::Mcp {
            command: McpCommand::Serve,
        } => {
            let gate = PolicyGate::load_resolved(None, &env.paths);
            let audit = AuditService::with_ledger(env.paths.audit_ledger())?;
            let workspace_root = env::current_dir()?;
            let plane = Arc::new(ControlPlane::new(
                workspace_root,
                gate.evaluator(),
                audit,
                EscalationBroker::new(),
            ));
            let server = Arc::new(McpServer::new(plane));
            server.serve_stdio().await?;
            Ok(CommandOutput::ok(json!({ "ok": true }), String::new()))
        }
        Command::Emit { state } => {
            let value = cmd_emit(&env, &state).await?;
            let human = format!(
                "Emitted avatar state '{}' via {}",
                value["state"].as_str().unwrap_or(&state),
                value["delivered"].as_str().unwrap_or("unknown")
            );
            Ok(CommandOutput::ok(value, human))
        }
        Command::Wrap { command } => {
            let mut parts = command;
            if parts.is_empty() {
                return Err(CoreError::Validation(
                    "wrap requires a command after `--`".into(),
                ));
            }
            let program = parts.remove(0);
            let options =
                WrapOptions::from_command_line(&program, &parts).with_echo_stdout(!json_mode);
            let exit = tokio::task::spawn_blocking(move || uiflow_control::wrap(options))
                .await
                .map_err(|err| CoreError::Internal(format!("wrap task join error: {err}")))??;
            let exit_code = exit.exit_code;
            let value = json!({
                "session_id": exit.session_id,
                "exit_code": exit.exit_code,
                "success": exit.success,
                "event_count": exit.event_count,
                "session_log": exit.session_log.as_ref().map(|path| path.display().to_string()),
            });
            let human = format!(
                "wrap: session {} exited with code {} ({} events)",
                exit.session_id, exit.exit_code, exit.event_count
            );
            Ok(CommandOutput {
                value,
                human,
                exit_code,
            })
        }
        Command::Audit {
            command: AuditCommand::Verify { path },
        } => {
            let ledger = path.unwrap_or_else(|| env.paths.audit_ledger());
            match verify_chain(&ledger) {
                Ok(status) => {
                    let value = json!({
                        "ok": true,
                        "entries": status.entries,
                        "head_hash": status.head_hash,
                        "ledger": ledger.display().to_string(),
                    });
                    let human = format!(
                        "Audit chain OK: {} entries, head {}",
                        status.entries, status.head_hash
                    );
                    Ok(CommandOutput::ok(value, human))
                }
                Err(err) => {
                    let value = json!({
                        "ok": false,
                        "error": err.to_string(),
                        "ledger": ledger.display().to_string(),
                    });
                    let human = format!("Audit chain INVALID: {err}");
                    Ok(CommandOutput {
                        value,
                        human,
                        exit_code: 1,
                    })
                }
            }
        }
        Command::Export {
            encrypted,
            output,
            passphrase_env,
        } => {
            if !encrypted {
                return Err(CoreError::Validation(
                    "only encrypted exports are supported; pass --encrypted".into(),
                ));
            }
            let passphrase = env::var(&passphrase_env).map_err(|_| {
                CoreError::Validation(format!(
                    "export passphrase environment variable {passphrase_env} is not set"
                ))
            })?;
            let (default_output, envelope) = create_encrypted_export(&env.paths, &passphrase)?;
            let final_output = match output {
                Some(custom) => {
                    let mut bytes = serde_json::to_vec_pretty(&envelope)?;
                    bytes.push(b'\n');
                    uiflow_engine::atomic_write(&custom, &bytes, 8, 15)?;
                    let _ = fs::remove_file(&default_output);
                    custom
                }
                None => default_output,
            };
            let payload = decrypt_export(&envelope, &passphrase)?;
            let value = export_summary(&final_output, &envelope, &payload);
            let human = format!(
                "Exported {} file(s) to {} ({}, {})",
                envelope.file_count,
                final_output.display(),
                envelope.algorithm,
                envelope.kdf
            );
            Ok(CommandOutput::ok(value, human))
        }
        Command::Daemon { command } => match command {
            DaemonCommand::Start {
                headless,
                policy,
                control_addr,
                no_watch,
            } => {
                let value = daemon_start(
                    &env,
                    home.as_deref(),
                    headless,
                    policy.as_deref(),
                    control_addr.as_deref(),
                    no_watch,
                )
                .await?;
                let human = format!(
                    "Started uiflowd (pid {}) at {} (log: {})",
                    value["pid"].as_u64().unwrap_or(0),
                    value["endpoint"].as_str().unwrap_or(""),
                    value["log"].as_str().unwrap_or("")
                );
                Ok(CommandOutput::ok(value, human))
            }
            DaemonCommand::Stop => {
                let value = daemon_stop(&env).await?;
                let human = if value["stopped"].as_bool().unwrap_or(false) {
                    format!("Stopped uiflowd at {}", env.endpoint)
                } else {
                    format!("uiflowd is not running at {}", env.endpoint)
                };
                Ok(CommandOutput::ok(value, human))
            }
            DaemonCommand::Status => {
                let value = daemon_status_snapshot(&env).await;
                let human = if value["running"].as_bool().unwrap_or(false) {
                    format!(
                        "uiflowd running (pid {}, headless: {}, pack: {}, mode: {}, paused: {})",
                        value["pid"].as_u64().unwrap_or(0),
                        value["headless"].as_bool().unwrap_or(false),
                        value["pack_id"].as_str().unwrap_or("none"),
                        value["mode_id"].as_str().unwrap_or("none"),
                        value["paused"].as_bool().unwrap_or(false)
                    )
                } else {
                    format!("uiflowd is not running at {}", env.endpoint)
                };
                Ok(CommandOutput::ok(value, human))
            }
        },
    }
}

/// Discover the loopback control API base URL and bearer token for HTTP emit fallback.
fn discover_control_api(env: &RuntimeEnv) -> Option<(String, String)> {
    let token = fs::read_to_string(env.paths.token_path()).ok()?;
    let token = token.trim().to_string();
    if token.len() < 32 {
        return None;
    }
    let base = read_daemon_state(&env.paths)
        .ok()
        .flatten()
        .and_then(|state| state.control_api)
        .unwrap_or_else(|| format!("http://{DEFAULT_CONTROL_FALLBACK}"));
    Some((base, token))
}

async fn cmd_emit(env: &RuntimeEnv, raw_state: &str) -> CoreResult<Value> {
    let state = parse_avatar_state(raw_state)?;
    let label = avatar_state_label(state);

    // 1. Local daemon IPC (authoritative when running).
    match ipc_call(
        &env.endpoint,
        "event.emit",
        json!({ "state": label, "source": "uiflow-cli" }),
        Duration::from_millis(900),
    )
    .await
    {
        Ok(value) => {
            return Ok(json!({ "delivered": "ipc", "state": label, "daemon": value }));
        }
        Err(IpcError::Remote(rpc)) => return Err(ipc_to_core(IpcError::Remote(rpc))),
        Err(IpcError::Protocol(message)) => {
            return Err(CoreError::Internal(format!("IPC protocol error: {message}")));
        }
        Err(IpcError::Unavailable(_)) => {}
    }

    // 2. Loopback control API event ingestion.
    if let Some((base_url, token)) = discover_control_api(env) {
        let url = format!("{base_url}/v1/event");
        let body = serde_json::to_vec(&json!({
            "kind": "avatar.state",
            "source": "uiflow-cli",
            "payload": { "state": label },
        }))?;
        let headers = vec![
            ("authorization".to_string(), format!("Bearer {token}")),
            ("content-type".to_string(), "application/json".to_string()),
        ];
        match uiflow_control::util::http_request(
            "POST",
            &url,
            &headers,
            &body,
            Duration::from_secs(2),
        )
        .await
        {
            Ok(response) if (200..300).contains(&response.status) => {
                return Ok(json!({
                    "delivered": "http",
                    "state": label,
                    "endpoint": url,
                    "status": response.status,
                }));
            }
            Ok(response) => {
                tracing::debug!("control API emit returned HTTP {}", response.status);
            }
            Err(err) => {
                tracing::debug!("control API emit failed: {err}");
            }
        }
    }

    // 3. Offline queue drained by the next daemon/control-plane consumer.
    let event = json!({
        "id": format!("cli-{}", now_rfc3339()),
        "kind": "avatar.state",
        "source": "uiflow-cli",
        "severity": "info",
        "timestamp_rfc3339": now_rfc3339(),
        "payload": { "state": label },
    });
    let queue_path = env.paths.offline_events_file();
    if let Some(parent) = queue_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&queue_path)?;
    writeln!(file, "{}", serde_json::to_string(&event)?)?;
    Ok(json!({
        "delivered": "queued",
        "state": label,
        "queue": queue_path.display().to_string(),
        "event": event,
    }))
}

fn find_uiflowd_binary() -> CoreResult<PathBuf> {
    if let Some(path) = env::var_os("UIFLOWD_BIN").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let current = env::current_exe()?;
    let directory = current.parent().ok_or_else(|| {
        CoreError::Internal("cannot locate the current executable directory".into())
    })?;
    let name = if cfg!(windows) { "uiflowd.exe" } else { "uiflowd" };
    let candidate = directory.join(name);
    if candidate.is_file() {
        return Ok(candidate);
    }
    Err(CoreError::NotFound(format!(
        "uiflowd binary was not found next to '{}' (set UIFLOWD_BIN)",
        current.display()
    )))
}

async fn daemon_start(
    env: &RuntimeEnv,
    home: Option<&Path>,
    headless: bool,
    policy: Option<&str>,
    control_addr: Option<&str>,
    no_watch: bool,
) -> CoreResult<Value> {
    let binary = find_uiflowd_binary()?;
    let log_path = env.paths.state_dir().join("uiflowd.log");
    fs::create_dir_all(env.paths.state_dir())?;
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    let log_err = log.try_clone()?;

    let mut command = std::process::Command::new(&binary);
    if let Some(home) = home {
        command.arg("--home").arg(home);
    }
    if headless {
        command.arg("--headless");
    }
    if let Some(policy) = policy {
        command.arg("--policy").arg(policy);
    }
    if let Some(addr) = control_addr {
        command.arg("--control-addr").arg(addr);
    }
    if no_watch {
        command.arg("--no-watch");
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
    let mut child = command.spawn().map_err(|err| {
        CoreError::Internal(format!(
            "cannot start uiflowd '{}': {err}",
            binary.display()
        ))
    })?;

    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match ipc_call(
            &env.endpoint,
            "daemon.ping",
            json!({}),
            Duration::from_millis(600),
        )
        .await
        {
            Ok(_) => break,
            Err(IpcError::Unavailable(_)) => {
                if let Ok(Some(status)) = child.try_wait() {
                    return Err(CoreError::Internal(format!(
                        "uiflowd exited before becoming ready ({status}); see {}",
                        log_path.display()
                    )));
                }
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    return Err(CoreError::Internal(format!(
                        "uiflowd did not become ready within 8 seconds; see {}",
                        log_path.display()
                    )));
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
            Err(other) => return Err(ipc_to_core(other)),
        }
    }
    let status = daemon_status_snapshot(env).await;
    Ok(json!({
        "started": true,
        "pid": child.id(),
        "endpoint": env.endpoint,
        "log": log_path.display().to_string(),
        "status": status,
    }))
}

async fn daemon_stop(env: &RuntimeEnv) -> CoreResult<Value> {
    match ipc_call(
        &env.endpoint,
        "daemon.shutdown",
        json!({}),
        Duration::from_secs(3),
    )
    .await
    {
        Ok(response) => {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match ipc_call(
                    &env.endpoint,
                    "daemon.ping",
                    json!({}),
                    Duration::from_millis(300),
                )
                .await
                {
                    Err(IpcError::Unavailable(_)) => break,
                    _ => {
                        if Instant::now() >= deadline {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(80)).await;
                    }
                }
            }
            Ok(json!({
                "stopped": true,
                "running": false,
                "endpoint": env.endpoint,
                "response": response,
            }))
        }
        Err(IpcError::Unavailable(message)) => Ok(json!({
            "stopped": false,
            "running": false,
            "endpoint": env.endpoint,
            "reason": message,
        })),
        Err(other) => Err(ipc_to_core(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_all_contract_subcommands() {
        let cases: Vec<Vec<&str>> = vec![
            vec!["uiflow", "doctor"],
            vec!["uiflow", "diff", "minimal-ink"],
            vec!["uiflow", "apply", "minimal-ink", "--dry-run", "--headless", "--policy", "https://example.com/p.json"],
            vec!["uiflow", "undo"],
            vec!["uiflow", "undo", "tx-123"],
            vec!["uiflow", "mode", "writing"],
            vec!["uiflow", "skills", "sync"],
            vec!["uiflow", "skills", "sync", "--target", "claude-code", "--allow-modified-overwrite"],
            vec!["uiflow", "hub", "search", "slate"],
            vec!["uiflow", "hub", "install", "obsidian-slate", "--version", "1.0.0"],
            vec!["uiflow", "hub", "import", "/tmp/pack"],
            vec!["uiflow", "mcp", "serve"],
            vec!["uiflow", "emit", "thinking"],
            vec!["uiflow", "wrap", "--", "echo", "hi"],
            vec!["uiflow", "audit", "verify"],
            vec!["uiflow", "export", "--encrypted"],
            vec!["uiflow", "daemon", "start", "--headless"],
            vec!["uiflow", "daemon", "stop"],
            vec!["uiflow", "daemon", "status"],
            vec!["uiflow", "--json", "doctor"],
        ];
        for args in cases {
            Cli::try_parse_from(&args).unwrap_or_else(|err| panic!("failed to parse {args:?}: {err}"));
        }
    }

    #[test]
    fn wrap_command_keeps_arguments_after_double_dash() {
        let cli = Cli::try_parse_from(["uiflow", "wrap", "--", "echo", "-n", "hi"]).expect("parse wrap");
        match cli.command {
            Command::Wrap { command } => assert_eq!(command, vec!["echo", "-n", "hi"]),
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn wrap_requires_a_command() {
        assert!(Cli::try_parse_from(["uiflow", "wrap"]).is_err());
    }
}
