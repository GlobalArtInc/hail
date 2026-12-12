use std::process::Command;

pub fn remove(name: &str) {
    let _ = Command::new("podman")
        .args(["rm", "--force", "--time", "1", name])
        .output();
}

pub fn logs(name: &str) -> Result<(String, String), String> {
    let output = Command::new("podman")
        .args(["logs", name])
        .output()
        .map_err(|error| format!("podman could not start: {error}"))?;
    if output.status.success() {
        Ok((
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    } else {
        Err(format!(
            "podman logs failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}
