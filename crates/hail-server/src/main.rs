use std::process::ExitCode;

use clap::Parser;
use hail_server::cli::{self, Cli};

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli::run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {}", cli::render_error(&error));
            ExitCode::FAILURE
        }
    }
}
