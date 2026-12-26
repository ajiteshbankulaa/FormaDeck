//! `uiflowd` daemon binary.
//!
//! Headless builds (`--no-default-features`, or `--headless` at runtime) contain
//! zero GUI/overlay code. Desktop builds open the companion overlay on the main
//! thread and run the daemon on a worker thread; if the overlay cannot start,
//! the daemon falls back to headless mode.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;

use clap::Parser;
use uiflow_app::daemon::{Daemon, DaemonOptions, OverlayBridge};
use uiflow_app::ipc::ShutdownSignal;
use uiflow_app::logging;
use uiflow_core::{CoreError, CoreResult};

#[derive(Debug, Parser)]
#[command(
    name = "uiflowd",
    version,
    about = "FormaDeck background daemon: local JSON-RPC IPC, loopback control API, FS watcher, policy gate"
)]
struct Args {
    /// Run without the desktop overlay (no GUI/tray); lowest memory footprint
    #[arg(long)]
    headless: bool,
    /// Override the FormaDeck home directory (default: $UIFLOW_HOME or ~/.uiflow)
    #[arg(long, value_name = "DIR")]
    home: Option<PathBuf>,
    /// Override the IPC endpoint (Unix socket path or Windows named pipe)
    #[arg(long, value_name = "ENDPOINT")]
    ipc: Option<String>,
    /// Loopback control API listen address (default 127.0.0.1:17777)
    #[arg(long, value_name = "ADDR")]
    control_addr: Option<String>,
    /// Org policy URL or file path (verified Ed25519 JSON; fail-closed)
    #[arg(long, value_name = "URL|PATH")]
    policy: Option<String>,
    /// Directory containing starter packs (default: $UIFLOW_PACKS_DIR or bundled packs)
    #[arg(long, value_name = "DIR")]
    packs_dir: Option<PathBuf>,
    /// Workspace root reported through the control plane
    #[arg(long, value_name = "DIR")]
    workspace: Option<PathBuf>,
    /// Disable the polling filesystem watcher
    #[arg(long)]
    no_watch: bool,
}

fn main() -> ExitCode {
    logging::init_stderr_logging();
    let args = Args::parse();
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("uiflowd: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Args) -> CoreResult<()> {
    let mut opts = DaemonOptions::discover(args.headless, args.home, args.ipc, args.packs_dir)?;
    if let Some(addr) = args.control_addr.as_deref() {
        opts.control_addr = SocketAddr::from_str(addr).map_err(|err| {
            CoreError::Validation(format!("invalid --control-addr '{addr}': {err}"))
        })?;
    }
    opts.policy_override = args.policy;
    if let Some(workspace) = args.workspace {
        opts.workspace_root = workspace;
    }
    if args.no_watch {
        opts.watch_enabled = false;
    }
    let shutdown = ShutdownSignal::new();

    #[cfg(feature = "desktop")]
    {
        if !args.headless {
            return run_desktop(opts, shutdown);
        }
    }
    run_headless(opts, shutdown)
}

fn build_current_thread_runtime() -> CoreResult<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| CoreError::Internal(format!("cannot start async runtime: {err}")))
}

fn run_headless(opts: DaemonOptions, shutdown: ShutdownSignal) -> CoreResult<()> {
    let runtime = build_current_thread_runtime()?;
    runtime.block_on(Daemon::run(opts, OverlayBridge::none(), shutdown))
}

#[cfg(feature = "desktop")]
fn run_desktop(opts: DaemonOptions, shutdown: ShutdownSignal) -> CoreResult<()> {
    use uiflow_overlay::{CompanionController, OverlayRuntime, OverlayWindowConfig};

    let window = OverlayWindowConfig::default();
    let controller = CompanionController::new();
    let (runtime, handle) = match OverlayRuntime::new(window, controller) {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("uiflowd: overlay unavailable ({err}); falling back to headless mode");
            return run_headless(opts, shutdown);
        }
    };
    let overlay = OverlayBridge::from_handle(handle);
    let daemon_shutdown = shutdown.clone();
    let daemon_overlay = overlay.clone();
    let worker = std::thread::Builder::new()
        .name("uiflowd-daemon".to_string())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(2)
                .build()
            {
                Ok(runtime) => runtime,
                Err(err) => {
                    eprintln!("uiflowd: cannot start async runtime: {err}");
                    daemon_shutdown.shutdown();
                    return;
                }
            };
            if let Err(err) = runtime.block_on(Daemon::run(
                opts,
                daemon_overlay.clone(),
                daemon_shutdown.clone(),
            )) {
                eprintln!("uiflowd: {err}");
            }
            daemon_overlay.shutdown();
            daemon_shutdown.shutdown();
        })
        .map_err(|err| CoreError::Internal(format!("cannot spawn daemon thread: {err}")))?;

    let overlay_result = runtime.run();
    shutdown.shutdown();
    if worker.join().is_err() {
        eprintln!("uiflowd: daemon thread panicked");
    }
    overlay_result
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn arg_parser_is_valid() {
        Args::command().debug_assert();
    }

    #[test]
    fn parses_headless_invocation() {
        let args = Args::try_parse_from([
            "uiflowd",
            "--headless",
            "--home",
            "/tmp/uiflow",
            "--ipc",
            "uiflow-test.sock",
            "--control-addr",
            "127.0.0.1:0",
            "--policy",
            "https://example.com/org-policy.json",
            "--no-watch",
        ])
        .expect("parse args");
        assert!(args.headless);
        assert!(args.no_watch);
        assert_eq!(args.control_addr.as_deref(), Some("127.0.0.1:0"));
    }
}
