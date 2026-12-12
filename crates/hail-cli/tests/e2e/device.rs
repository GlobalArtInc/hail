use std::io::Write;
use std::process::{Command, Stdio};

use crate::http;
use crate::settings::{Settings, random_hex};

const CLIENT_HEADER: &str = r#"app="hail-cli", version="0.0.0", core="0.0.0", platform=linux"#;
const BASE64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub struct Device {
    pub id: String,
    pub access: String,
    pub refresh: String,
}

fn base64url(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let mut group = [0u8; 3];
        group[..chunk.len()].copy_from_slice(chunk);
        let value = (u32::from(group[0]) << 16) | (u32::from(group[1]) << 8) | u32::from(group[2]);
        for index in 0..=chunk.len() {
            out.push(BASE64URL[((value >> (18 - 6 * index)) & 63) as usize] as char);
        }
    }
    out
}

fn s256(verifier: &str) -> String {
    let mut child = Command::new("openssl")
        .args(["dgst", "-sha256", "-binary"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("openssl is needed for the PKCE challenge");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(verifier.as_bytes())
        .expect("write the verifier");
    let output = child.wait_with_output().expect("openssl dgst");
    base64url(&output.stdout)
}

fn post_form(settings: &Settings, path: &str, pairs: &[(&str, &str)]) -> http::Response {
    http::send(
        settings.port,
        "POST",
        path,
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Hail-Client", CLIENT_HEADER),
        ],
        http::form(pairs).as_bytes(),
    )
}

pub fn sign_in(settings: &Settings, username: &str, password: &str) -> Device {
    let verifier = random_hex(32);
    let challenge = s256(&verifier);
    let first = post_form(
        settings,
        "/oauth/challenge",
        &[
            ("client_id", "hail-cli"),
            ("response_type", "code"),
            ("method", "local"),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ],
    );
    assert_eq!(first.status, 200, "challenge start: {}", first.summary());
    let session = first.json()["auth_session"]
        .as_str()
        .expect("auth_session")
        .to_owned();
    let second = post_form(
        settings,
        "/oauth/challenge",
        &[
            ("client_id", "hail-cli"),
            ("response_type", "code"),
            ("method", "local"),
            ("auth_session", &session),
            ("username", username),
            ("password", password),
        ],
    );
    assert_eq!(second.status, 200, "challenge answer: {}", second.summary());
    let code = second.json()["authorization_code"]
        .as_str()
        .expect("the password was not accepted into a code")
        .to_owned();
    let token = post_form(
        settings,
        "/oauth/token",
        &[
            ("grant_type", "authorization_code"),
            ("client_id", "hail-cli"),
            ("code", &code),
            ("code_verifier", &verifier),
        ],
    );
    assert_eq!(token.status, 200, "token: {}", token.summary());
    let body = token.json();
    let field = |name: &str| {
        body[name]
            .as_str()
            .unwrap_or_else(|| panic!("the token answer has no {name}"))
            .to_owned()
    };
    Device {
        id: field("device_id"),
        access: field("access_token"),
        refresh: field("refresh_token"),
    }
}

pub fn profile_status(settings: &Settings, device: &Device) -> u16 {
    http::send(
        settings.port,
        "GET",
        "/api/v1/me/profile",
        &[
            ("Authorization", &format!("Bearer {}", device.access)),
            ("Hail-Client", CLIENT_HEADER),
        ],
        &[],
    )
    .status
}

pub fn rotate(settings: &Settings, device: &Device) -> Device {
    let answer = post_form(
        settings,
        "/oauth/token",
        &[
            ("grant_type", "refresh_token"),
            ("client_id", "hail-cli"),
            ("refresh_token", &device.refresh),
        ],
    );
    assert_eq!(answer.status, 200, "refresh grant: {}", answer.summary());
    let body = answer.json();
    let field = |name: &str| {
        body[name]
            .as_str()
            .unwrap_or_else(|| panic!("the refresh answer has no {name}"))
            .to_owned()
    };
    Device {
        id: device.id.clone(),
        access: field("access_token"),
        refresh: field("refresh_token"),
    }
}

pub fn refresh(settings: &Settings, device: &Device) -> (u16, String) {
    let answer = post_form(
        settings,
        "/oauth/token",
        &[
            ("grant_type", "refresh_token"),
            ("client_id", "hail-cli"),
            ("refresh_token", &device.refresh),
        ],
    );
    let error = answer.json()["error"].as_str().unwrap_or("").to_owned();
    (answer.status, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_has_no_padding_and_no_reserved_characters() {
        assert_eq!(base64url(&[0xfb, 0xff, 0xfe, 0x01]), "-__-AQ");
        assert_eq!(base64url(b"Ma"), "TWE");
    }
}
