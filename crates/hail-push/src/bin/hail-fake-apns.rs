use std::net::SocketAddr;
use std::process::ExitCode;

use hail_push::fake::{FakeAnswer, FakeApns};

const USAGE: &str = "usage: hail-fake-apns [--listen ADDRESS] [--status CODE [--reason TEXT]]\n\
\n\
Answers APNs pushes over HTTP/1.1 or HTTP/2 without TLS (h2c with prior knowledge) and records them.\n\
GET /fake/pushes lists the recorded pushes without their authorization header.\n\
PUT /fake/answer with {\"status\": 410, \"reason\": \"Unregistered\"} changes the answer to later pushes.";

struct Options {
    listen: SocketAddr,
    answer: Option<FakeAnswer>,
}

fn parse(arguments: Vec<String>) -> Result<Options, String> {
    let mut listen = SocketAddr::from(([127, 0, 0, 1], 2197));
    let mut status = None;
    let mut reason = None;
    let mut arguments = arguments.into_iter();
    while let Some(flag) = arguments.next() {
        let mut value = || {
            arguments
                .next()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--listen" => {
                listen = value()?
                    .parse()
                    .map_err(|_| "--listen must be an address like 127.0.0.1:2197".to_owned())?;
            }
            "--status" => {
                let code: u16 = value()?
                    .parse()
                    .map_err(|_| "--status must be an HTTP status code".to_owned())?;
                if !(100..=599).contains(&code) {
                    return Err("--status must be an HTTP status code".to_owned());
                }
                status = Some(code);
            }
            "--reason" => reason = Some(value()?),
            "--help" | "-h" => return Err(String::new()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let answer = match (status, reason) {
        (Some(status), reason) => Some(FakeAnswer { status, reason }),
        (None, Some(_)) => return Err("--reason needs --status".to_owned()),
        (None, None) => None,
    };
    Ok(Options { listen, answer })
}

#[tokio::main]
async fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1).collect()) {
        Ok(options) => options,
        Err(message) => {
            if !message.is_empty() {
                eprintln!("error: {message}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let fake = match FakeApns::start(options.listen).await {
        Ok(fake) => fake,
        Err(error) => {
            eprintln!("error: cannot listen on {}: {error}", options.listen);
            return ExitCode::FAILURE;
        }
    };
    if let Some(answer) = options.answer {
        fake.answer_always(answer);
    }
    fake.log_to_stdout(true);
    println!("fake APNs listening on {}", fake.base_url());
    if let Err(error) = stopped().await {
        eprintln!("error: cannot wait for a stop signal: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(unix)]
async fn stopped() -> std::io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};

    let mut terminate = signal(SignalKind::terminate())?;
    tokio::select! {
        interrupted = tokio::signal::ctrl_c() => interrupted,
        _ = terminate.recv() => Ok(()),
    }
}

#[cfg(not(unix))]
async fn stopped() -> std::io::Result<()> {
    tokio::signal::ctrl_c().await
}
