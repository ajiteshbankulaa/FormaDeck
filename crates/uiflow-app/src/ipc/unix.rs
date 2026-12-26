//! Unix domain socket transport for the local JSON-RPC IPC server and client.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use uiflow_core::{CoreError, CoreResult};

use super::{serve_connection, wait_shutdown, RpcHandlerFn};

pub(crate) type ClientStream = UnixStream;

/// Connect to a Unix domain socket endpoint.
pub(crate) async fn connect(endpoint: &str) -> std::io::Result<UnixStream> {
    UnixStream::connect(endpoint).await
}

/// Bind the socket (cleaning stale sockets) and spawn the accept loop.
pub(crate) async fn spawn_server(
    endpoint: String,
    handler: RpcHandlerFn,
    mut stop: watch::Receiver<bool>,
    mut external: watch::Receiver<bool>,
) -> CoreResult<JoinHandle<()>> {
    let path = PathBuf::from(&endpoint);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    if path.exists() {
        // A live listener means another daemon owns this socket; refuse to steal it.
        if std::os::unix::net::UnixStream::connect(&path).is_ok() {
            return Err(CoreError::Validation(format!(
                "another uiflowd instance is already listening on '{}'",
                path.display()
            )));
        }
        let _ = fs::remove_file(&path);
    }
    let listener = UnixListener::bind(&path).map_err(|err| {
        CoreError::Io(std::io::Error::new(
            err.kind(),
            format!("cannot bind IPC socket '{}': {err}", path.display()),
        ))
    })?;
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }

    let join = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = wait_shutdown(&mut stop) => break,
                _ = wait_shutdown(&mut external) => break,
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, _peer)) => {
                            tokio::spawn(serve_connection(stream, handler.clone()));
                        }
                        Err(err) => {
                            tracing::warn!("uiflowd IPC accept failed: {err}");
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                    }
                }
            }
        }
        let _ = fs::remove_file(&path);
    });
    Ok(join)
}
