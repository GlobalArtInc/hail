use std::path::PathBuf;
use std::time::Duration;

const DEFAULT_WAIT_SECONDS: u64 = 30;

#[derive(Clone, Debug)]
pub struct Settings {
    pub port: u16,
    pub issuer: String,
    pub server_container: String,
    pub pbx_container: String,
    pub network: String,
    pub cli_volume: String,
    pub cli_path: String,
    pub image: String,
    pub sipp_image: String,
    pub ca: PathBuf,
    pub scenarios: PathBuf,
    pub secrets_dir: PathBuf,
    pub report_dir: PathBuf,
    pub admin_email: String,
    pub wait: Duration,
}

fn required(name: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => value,
        _ => panic!("{name} is not set: run this suite through scripts/e2e-tests.sh"),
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
        let wait = optional("HAIL_E2E_WAIT_SECONDS", &DEFAULT_WAIT_SECONDS.to_string())
            .parse()
            .expect("HAIL_E2E_WAIT_SECONDS is not a number of seconds");
        Settings {
            port: required("HAIL_E2E_PORT")
                .parse()
                .expect("HAIL_E2E_PORT is not a port"),
            issuer: required("HAIL_E2E_ISSUER"),
            server_container: required("HAIL_E2E_SERVER_CONTAINER"),
            pbx_container: optional("HAIL_E2E_PBX_CONTAINER", "hail-interop-asterisk"),
            network: optional("HAIL_E2E_NETWORK", "hail-interop_lab"),
            cli_volume: required("HAIL_E2E_CLI_VOLUME"),
            cli_path: required("HAIL_E2E_CLI_PATH"),
            image: required("HAIL_E2E_IMAGE"),
            sipp_image: required("HAIL_E2E_SIPP_IMAGE"),
            ca: PathBuf::from(required("HAIL_E2E_CA")),
            scenarios: PathBuf::from(required("HAIL_E2E_SCENARIOS")),
            secrets_dir: PathBuf::from(required("HAIL_E2E_SECRETS_DIR")),
            report_dir: PathBuf::from(required("HAIL_E2E_REPORT_DIR")),
            admin_email: required("HAIL_E2E_ADMIN_EMAIL"),
            wait: Duration::from_secs(wait),
        }
    }

    pub fn secret(&self, name: &str) -> String {
        std::fs::read_to_string(self.secrets_dir.join(name))
            .unwrap_or_else(|error| panic!("cannot read the secret file {name}: {error}"))
            .trim_end_matches(['\r', '\n'])
            .to_owned()
    }
}

pub fn random_hex(bytes: usize) -> String {
    use std::io::Read;
    let mut buffer = vec![0u8; bytes];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut buffer))
        .expect("read /dev/urandom");
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
}
