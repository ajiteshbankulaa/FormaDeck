//! Windows named-pipe transport for the local JSON-RPC IPC server and client.

use std::time::Duration;

use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use uiflow_core::{CoreError, CoreResult};

use super::{serve_connection, wait_shutdown, RpcHandlerFn};

pub(crate) type ClientStream = NamedPipeClient;

const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_PIPE_BUSY: i32 = 231;
const CLIENT_CONNECT_RETRIES: u32 = 8;
const CLIENT_RETRY_DELAY: Duration = Duration::from_millis(20);

/// Open a named-pipe client, retrying briefly while every server instance is busy.
pub(crate) async fn connect(endpoint: &str) -> std::io::Result<NamedPipeClient> {
    let mut attempt = 0;
    loop {
        match ClientOptions::new().open(endpoint) {
            Ok(client) => return Ok(client),
            Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempt < CLIENT_CONNECT_RETRIES => {
                attempt += 1;
                tokio::time::sleep(CLIENT_RETRY_DELAY).await;
            }
            Err(err) => return Err(err),
        }
    }
}

fn create_first(endpoint: &str) -> std::io::Result<NamedPipeServer> {
    ServerOptions::new()
        .first_pipe_instance(true)
        .create(endpoint)
}

fn create_next(endpoint: &str) -> std::io::Result<NamedPipeServer> {
    ServerOptions::new().create(endpoint)
}

/// Create the first pipe instance and spawn the accept loop.
pub(crate) async fn spawn_server(
    endpoint: String,
    handler: RpcHandlerFn,
    mut stop: watch::Receiver<bool>,
    mut external: watch::Receiver<bool>,
) -> CoreResult<JoinHandle<()>> {
    if !endpoint.starts_with(r"\\.\pipe\") {
        return Err(CoreError::Validation(format!(
            "Windows IPC endpoint must start with \\\\.\\pipe\\, got '{endpoint}'"
        )));
    }
    let first = create_first(&endpoint).map_err(|err| {
        CoreError::Io(std::io::Error::new(
            err.kind(),
            format!("cannot create named pipe '{endpoint}': {err}"),
        ))
    })?;

    let join = tokio::spawn(async move {
        let mut pending = Some(first);
        loop {
            let server = match pending.take() {
                Some(server) => server,
                None => match create_next(&endpoint) {
                    Ok(server) => server,
                    Err(err) => {
                        tracing::warn!("uiflowd IPC pipe create failed: {err}");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                },
            };
            tokio::select! {
                _ = wait_shutdown(&mut stop) => break,
                _ = wait_shutdown(&mut external) => break,
                connected = server.connect() => {
                    match connected {
                        Ok(()) => {
                            tokio::spawn(serve_connection(server, handler.clone()));
                        }
                        Err(err) => {
                            tracing::warn!("uiflowd IPC pipe connect failed: {err}");
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                    }
                }
            }
        }
    });
    Ok(join)
}

#[allow(dead_code)]
fn _assert_raw_os_error(err: &std::io::Error) -> Option<i32> {
    if err.raw_os_error() == Some(ERROR_FILE_NOT_FOUND) {
        None
    } else {
        err.raw_os_error()
    }
}
