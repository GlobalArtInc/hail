mod args;
mod browser;
mod config;
mod discover;
mod exit;
mod lines;
mod logging;
mod protocol;
mod run;

use std::io::{self, Write};
use std::process::ExitCode;

use args::{Command, USAGE};
use exit::Exit;
use tokio::runtime::Builder;

fn say(text: &str) -> Exit {
    match writeln!(io::stdout(), "{text}") {
        Ok(()) => Exit::Clean,
        Err(_) => Exit::Runtime,
    }
}

fn run_async(work: impl std::future::Future<Output = Exit>) -> Exit {
    let runtime = match Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("hail-cli: the async runtime did not start: {error}");
            return Exit::Runtime;
        }
    };
    let exit = runtime.block_on(work);
    runtime.shutdown_background();
    exit
}

fn main() -> ExitCode {
    let command = match args::parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(args::UsageError(message)) => {
            eprintln!("hail-cli: {message}\n{USAGE}");
            return Exit::Usage.into();
        }
    };
    let exit = match command {
        Command::Help => say(USAGE),
        Command::Version => say(&format!("hail-cli {}", config::VERSION)),
        Command::Discover {
            address,
            allow_loopback_http,
        } => {
            logging::init();
            run_async(discover::discover(&address, allow_loopback_http))
        }
        Command::Run(options) => match run::plan(options) {
            Ok(plan) => {
                logging::init();
                run_async(run::run(plan))
            }
            Err(args::UsageError(message)) => {
                eprintln!("hail-cli: {message}\n{USAGE}");
                Exit::Usage
            }
        },
    };
    exit.into()
}
