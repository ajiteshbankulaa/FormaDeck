//! `uiflow` CLI entrypoint.

use clap::Parser;
use uiflow_app::cli::{run, Cli};

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let code = run(cli).await;
    std::process::exit(code);
}
