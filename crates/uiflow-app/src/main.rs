use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "formadeck", version, about = "FormaDeck unified workspace CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Print workspace contract version information.
    Version,
    /// Inspect detected adapters and contract health.
    Doctor,
    /// Output JSON runtime status.
    Status,
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    match cli.command {
        Commands::Version => {
            println!(
                "FormaDeck v{} (schemas v{})",
                env!("CARGO_PKG_VERSION"),
                uiflow_core::SCHEMA_VERSION_V1
            );
        }
        Commands::Doctor => {
            let status = uiflow_app::workspace_status();
            println!("FormaDeck Doctor: OK\n{}", serde_json::to_string_pretty(&status).unwrap());
        }
        Commands::Status => {
            let status = uiflow_app::workspace_status();
            println!("{}", serde_json::to_string_pretty(&status).unwrap());
        }
    }
}
