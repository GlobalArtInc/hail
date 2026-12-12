use std::path::PathBuf;
use std::time::Duration;

const CLI_VOLUME: &str = "HAIL_INTEROP_CLI_VOLUME";
const CLI_PATH: &str = "HAIL_INTEROP_CLI_PATH";
const IMAGE: &str = "HAIL_INTEROP_IMAGE";
const NETWORK: &str = "HAIL_INTEROP_NETWORK";
const CA: &str = "HAIL_INTEROP_CA";
const REPORT_DIR: &str = "HAIL_INTEROP_REPORT_DIR";
const WAIT_SECONDS: &str = "HAIL_INTEROP_WAIT_SECONDS";
const DEFAULT_IMAGE: &str = "localhost/hail-interop-farend:local";
const DEFAULT_NETWORK: &str = "hail-interop_lab";
const DEFAULT_WAIT_SECONDS: u64 = 30;

#[derive(Clone, Debug)]
pub struct Settings {
    pub cli_volume: String,
    pub cli_path: String,
    pub image: String,
    pub network: String,
    pub ca: PathBuf,
    pub interop_dir: PathBuf,
    pub report_dir: PathBuf,
    pub wait: Duration,
}

fn required(name: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => value,
        _ => panic!("{name} is not set: run this suite through scripts/interop-tests.sh"),
    }
}

fn optional(name: &str, default: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => value,
        _ => default.to_owned(),
    }
}

impl Settings {
    pub fn load() -> Settings {
        let interop_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../interop");
        let generated = interop_dir.join(".generated");
        let wait = optional(WAIT_SECONDS, &DEFAULT_WAIT_SECONDS.to_string())
            .parse()
            .unwrap_or_else(|_| panic!("{WAIT_SECONDS} is not a number of seconds"));
        Settings {
            cli_volume: required(CLI_VOLUME),
            cli_path: required(CLI_PATH),
            image: optional(IMAGE, DEFAULT_IMAGE),
            network: optional(NETWORK, DEFAULT_NETWORK),
            ca: PathBuf::from(optional(CA, &generated.join("ca.pem").to_string_lossy())),
            report_dir: PathBuf::from(optional(
                REPORT_DIR,
                &generated.join("report").to_string_lossy(),
            )),
            interop_dir,
            wait: Duration::from_secs(wait),
        }
    }
}
