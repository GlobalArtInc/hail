use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::settings::Settings;

pub const PEER_USER: &str = "1006";

pub struct Sipp {
    name: String,
}

fn podman(args: &[&str]) -> std::process::Output {
    Command::new("podman")
        .args(args)
        .output()
        .expect("podman could not start")
}

impl Sipp {
    pub fn start(settings: &Settings, out: &Path) -> Sipp {
        let name = format!("hail-e2e-sipp-{}", std::process::id());
        let output = Command::new("podman")
            .args(["run", "--detach", "--name", &name])
            .args([
                "--network",
                &settings.network,
                "--network-alias",
                "sipp.lab",
            ])
            .arg("--volume")
            .arg(format!("{}:/scenarios:ro", settings.scenarios.display()))
            .arg("--volume")
            .arg(format!("{}:/out", out.display()))
            .args(["--workdir", "/out", &settings.sipp_image])
            .args(["-sf", "/scenarios/uas.xml", "-p", "5070", "-m", "1"])
            .args(["-nostdin", "-timeout", "120s", "-trace_msg", "-trace_err"])
            .output()
            .expect("podman run for SIPp");
        assert!(
            output.status.success(),
            "starting the SIPp peer failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        let peer = Sipp { name };
        sleep(Duration::from_secs(1));
        assert_eq!(
            peer.state().0,
            "running",
            "the SIPp peer is not running: {}",
            peer.log()
        );
        peer
    }

    fn state(&self) -> (String, i32) {
        let output = podman(&[
            "inspect",
            "--format",
            "{{.State.Status}} {{.State.ExitCode}}",
            &self.name,
        ]);
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let mut parts = text.split_whitespace();
        let status = parts.next().unwrap_or("missing").to_owned();
        let code = parts
            .next()
            .and_then(|code| code.parse().ok())
            .unwrap_or(-1);
        (status, code)
    }

    pub fn log(&self) -> String {
        let output = podman(&["logs", &self.name]);
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    }

    pub fn exit_code(&self, wait: Duration) -> i32 {
        let deadline = Instant::now() + wait;
        loop {
            let (status, code) = self.state();
            if status == "exited" || status == "stopped" {
                return code;
            }
            assert!(
                Instant::now() < deadline,
                "the SIPp peer did not finish within {wait:?}: {}",
                self.log()
            );
            sleep(Duration::from_millis(250));
        }
    }
}

impl Drop for Sipp {
    fn drop(&mut self) {
        podman(&["rm", "--force", "--time", "1", &self.name]);
    }
}
