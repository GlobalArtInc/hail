use std::net::{Ipv4Addr, Ipv6Addr};

use hail_proto::Secret;
use hail_proto::profile::{Account, CredentialMode, Dtmf, Nat, SipServer, Srtp, Transport};

use crate::accounts::error::{Field, ManualError};
use crate::provisioning::{Line, LinePolicy};

const MAX_LABEL_CHARS: usize = 64;
const MAX_USERNAME_BYTES: usize = 64;
const MAX_AUTH_USER_BYTES: usize = 128;
const MAX_DOMAIN_BYTES: usize = 253;
const MAX_LABEL_BYTES: usize = 63;
const MAX_PASSWORD_BYTES: usize = 256;
const REGISTER_EXPIRES: u32 = 3600;

#[derive(Debug, Clone)]
pub struct ManualAccountInput {
    pub label: Option<String>,
    pub display_name: Option<String>,
    pub username: String,
    pub auth_user: Option<String>,
    pub domain: String,
    pub port: Option<u16>,
    pub transport: Transport,
    pub srtp: Srtp,
    pub password: Option<Secret>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fields {
    pub(crate) label: String,
    pub(crate) display_name: Option<String>,
    pub(crate) username: String,
    pub(crate) auth_user: Option<String>,
    pub(crate) domain: String,
    pub(crate) port: Option<u16>,
    pub(crate) transport: Transport,
    pub(crate) srtp: Srtp,
}

pub(crate) struct Validated {
    pub(crate) fields: Fields,
    pub(crate) password: Option<Secret>,
}

impl ManualAccountInput {
    pub(crate) fn validate(self) -> Result<Validated, ManualError> {
        let domain = domain(&self.domain).ok_or(ManualError::Invalid(Field::Domain))?;
        let label = match self.label.as_deref() {
            Some(label) => {
                text(label, MAX_LABEL_CHARS).ok_or(ManualError::Invalid(Field::Label))?
            }
            None => domain.clone(),
        };
        let display_name = match self.display_name.as_deref() {
            Some(name) => {
                Some(text(name, MAX_LABEL_CHARS).ok_or(ManualError::Invalid(Field::DisplayName))?)
            }
            None => None,
        };
        if !user_part(&self.username) {
            return Err(ManualError::Invalid(Field::Username));
        }
        if self
            .auth_user
            .as_deref()
            .is_some_and(|name| !auth_name(name))
        {
            return Err(ManualError::Invalid(Field::AuthUser));
        }
        if self.port == Some(0) {
            return Err(ManualError::Invalid(Field::Port));
        }
        if self
            .password
            .as_ref()
            .is_some_and(|password| !password_ok(password.expose()))
        {
            return Err(ManualError::Invalid(Field::Password));
        }
        Ok(Validated {
            fields: Fields {
                label,
                display_name,
                username: self.username,
                auth_user: self.auth_user,
                domain,
                port: self.port,
                transport: self.transport,
                srtp: self.srtp,
            },
            password: self.password,
        })
    }
}

impl Fields {
    pub(crate) fn line(&self, key: &str) -> Line {
        let host = if self.domain.contains(':') {
            format!("[{}]", self.domain)
        } else {
            self.domain.clone()
        };
        Line {
            account: Account {
                id: key.to_owned(),
                aor: format!("sip:{}@{host}", self.username),
                auth_user: self.auth_user.clone(),
                display_name: self.display_name.clone(),
                call_display: None,
                credential_mode: CredentialMode::Static,
                requires: Vec::new(),
                edge: None,
                unique_user_per_registration: false,
                sip_server: SipServer {
                    id: key.to_owned(),
                    domain: self.domain.clone(),
                    label: Some(self.label.clone()),
                    port: self.port,
                    registrar: None,
                    outbound_proxy: None,
                    force_outbound_proxy: false,
                    register: true,
                    register_expires: REGISTER_EXPIRES,
                    transport: self.transport,
                    srtp: self.srtp,
                    allow_self_signed: false,
                    ca_pins: Vec::new(),
                    rport: true,
                    keepalive: None,
                    nat: Nat::default(),
                    custom_dns: Vec::new(),
                    port_ranges: None,
                    dial_plan: Vec::new(),
                    voicemail_number: None,
                    pai: false,
                    dtmf: Dtmf::default(),
                },
            },
            policy: LinePolicy::default(),
        }
    }

    pub(crate) fn auth_user_or_username(&self) -> String {
        self.auth_user
            .clone()
            .unwrap_or_else(|| self.username.clone())
    }
}

fn unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

fn text(value: &str, max_chars: usize) -> Option<String> {
    if value.chars().any(unsafe_char) {
        return None;
    }
    let trimmed = value.trim();
    (!trimmed.is_empty() && trimmed.chars().count() <= max_chars).then(|| trimmed.to_owned())
}

fn user_part(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_USERNAME_BYTES
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'+' | b'*' | b'-')
        })
}

fn auth_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_AUTH_USER_BYTES
        && value
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'"' | b'\\'))
}

fn password_ok(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_PASSWORD_BYTES && !value.chars().any(unsafe_char)
}

fn domain(value: &str) -> Option<String> {
    if value.is_empty() || value.len() > MAX_DOMAIN_BYTES || !value.is_ascii() {
        return None;
    }
    if let Ok(address) = value.parse::<Ipv4Addr>() {
        return Some(address.to_string());
    }
    if let Ok(address) = value.parse::<Ipv6Addr>() {
        return Some(address.to_string());
    }
    let lower = value.to_ascii_lowercase();
    let labels: Vec<&str> = lower.split('.').collect();
    let well_formed = labels.iter().all(|label| {
        !label.is_empty()
            && label.len() <= MAX_LABEL_BYTES
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    });
    let numeric_tail = labels
        .last()
        .is_some_and(|label| label.bytes().all(|byte| byte.is_ascii_digit()));
    (well_formed && !numeric_tail).then_some(lower)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> ManualAccountInput {
        ManualAccountInput {
            label: Some("Office".to_owned()),
            display_name: Some("Ada".to_owned()),
            username: "ada".to_owned(),
            auth_user: None,
            domain: "PBX.Example".to_owned(),
            port: Some(5061),
            transport: Transport::Tls,
            srtp: Srtp::Required,
            password: Some(Secret::new("pw-1")),
        }
    }

    fn rejected(change: impl FnOnce(&mut ManualAccountInput), field: Field) {
        let mut candidate = input();
        change(&mut candidate);
        assert_eq!(
            candidate.validate().err(),
            Some(ManualError::Invalid(field))
        );
    }

    #[test]
    fn a_valid_input_is_normalised_and_becomes_a_static_line() {
        let validated = input().validate().unwrap();
        assert_eq!(validated.fields.domain, "pbx.example");
        let line = validated.fields.line("manual:1");
        assert_eq!(line.account.aor, "sip:ada@pbx.example");
        assert_eq!(line.account.id, "manual:1");
        assert_eq!(line.account.sip_server.port, Some(5061));
        assert_eq!(line.account.credential_mode, CredentialMode::Static);
        assert_eq!(validated.fields.auth_user_or_username(), "ada");
    }

    #[test]
    fn ipv6_literals_are_bracketed_in_the_address_of_record() {
        let mut candidate = input();
        candidate.domain = "2001:DB8::1".to_owned();
        let line = candidate.validate().unwrap().fields.line("manual:1");
        assert_eq!(line.account.aor, "sip:ada@[2001:db8::1]");
    }

    #[test]
    fn domains_must_be_plain_ascii_hostnames_or_ip_literals() {
        for bad in [
            "",
            "pbx.example.",
            ".example",
            "a..b",
            "-a.example",
            "a-.example",
            "pbx example",
            "pbx.example/path",
            "user@pbx.example",
            "pbx.example:5060",
            "pbx_1.example",
            "bücher.example",
            "1.2.3",
            "pbx.123",
            "pbx.example\r\nVia: x",
            "[::1]",
        ] {
            rejected(|candidate| candidate.domain = bad.to_owned(), Field::Domain);
        }
        rejected(|candidate| candidate.domain = "a".repeat(64), Field::Domain);
        rejected(
            |candidate| candidate.domain = format!("{}.example", "a.".repeat(130)),
            Field::Domain,
        );
        for good in ["pbx", "10.0.0.7", "xn--bcher-kva.example", "a-b.c1.example"] {
            let mut candidate = input();
            candidate.domain = good.to_owned();
            assert!(candidate.validate().is_ok(), "{good} was refused");
        }
    }

    #[test]
    fn port_name_and_user_fields_are_checked() {
        rejected(|candidate| candidate.port = Some(0), Field::Port);
        rejected(
            |candidate| candidate.username = String::new(),
            Field::Username,
        );
        rejected(
            |candidate| candidate.username = "a b".to_owned(),
            Field::Username,
        );
        rejected(
            |candidate| candidate.username = "a@b".to_owned(),
            Field::Username,
        );
        rejected(
            |candidate| candidate.username = "a".repeat(65),
            Field::Username,
        );
        rejected(
            |candidate| candidate.auth_user = Some("a\"b".to_owned()),
            Field::AuthUser,
        );
        rejected(
            |candidate| candidate.auth_user = Some("a b".to_owned()),
            Field::AuthUser,
        );
        rejected(
            |candidate| candidate.auth_user = Some(String::new()),
            Field::AuthUser,
        );
        rejected(
            |candidate| candidate.label = Some("  ".to_owned()),
            Field::Label,
        );
        rejected(
            |candidate| candidate.label = Some("a".repeat(65)),
            Field::Label,
        );
        rejected(
            |candidate| candidate.display_name = Some(String::new()),
            Field::DisplayName,
        );
        let mut candidate = input();
        candidate.auth_user = Some("ada@pbx.example".to_owned());
        candidate.port = Some(65535);
        assert!(candidate.validate().is_ok());
    }

    #[test]
    fn control_and_direction_characters_are_refused_in_text_even_at_the_edges() {
        for bad in [
            "a\nb",
            "a\u{0}b",
            "Office\n",
            "\tOffice",
            "a\u{202E}b",
            "a\u{200B}b",
        ] {
            rejected(
                |candidate| candidate.label = Some(bad.to_owned()),
                Field::Label,
            );
            rejected(
                |candidate| candidate.display_name = Some(bad.to_owned()),
                Field::DisplayName,
            );
        }
    }

    #[test]
    fn the_password_is_bounded_free_of_control_characters_and_never_printed() {
        rejected(
            |candidate| candidate.password = Some(Secret::new("")),
            Field::Password,
        );
        rejected(
            |candidate| candidate.password = Some(Secret::new("a\r\nb")),
            Field::Password,
        );
        rejected(
            |candidate| candidate.password = Some(Secret::new("x".repeat(257))),
            Field::Password,
        );
        let mut candidate = input();
        candidate.password = Some(Secret::new("pass word ü"));
        assert!(candidate.validate().is_ok());
        let printed = format!("{:?}", input());
        assert!(!printed.contains("pw-1"));
    }
}
