pub const MAX_NAME_CHARS: usize = 128;
pub const MAX_HOST_CHARS: usize = 253;
pub const MAX_URI_CHARS: usize = 512;
pub const MAX_VOICEMAIL_CHARS: usize = 32;
pub const MAX_USER_CHARS: usize = 64;
pub const MAX_PASSWORD_BYTES: usize = 1024;
pub const MAX_CA_PINS: usize = 16;
pub const MAX_PIN_CHARS: usize = 64;
pub const MAX_STUN_URLS: usize = 8;
pub const MAX_POSITION: i64 = 1_000_000;

pub fn is_host_name(text: &str) -> bool {
    if text.is_empty() || text.len() > MAX_HOST_CHARS {
        return false;
    }
    text.split('.').all(|label| {
        let bytes = label.as_bytes();
        !bytes.is_empty()
            && bytes.len() <= 63
            && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
            && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
    })
}

fn after_scheme<'a>(text: &'a str, schemes: &[&str]) -> Option<&'a str> {
    let (scheme, rest) = text.split_once(':')?;
    schemes
        .iter()
        .any(|known| scheme.eq_ignore_ascii_case(known))
        .then_some(rest)
}

pub fn is_sip_uri(text: &str) -> bool {
    after_scheme(text, &["sip", "sips"]).is_some_and(|rest| {
        !rest.is_empty() && !rest.chars().any(|c| c.is_whitespace() || c == '/')
    })
}

pub fn is_stun_url(text: &str) -> bool {
    after_scheme(text, &["stun", "stuns"]).is_some_and(|rest| {
        !rest.is_empty()
            && !rest
                .chars()
                .any(|c| c.is_whitespace() || c == '/' || c == ',')
    })
}

pub fn is_voicemail_number(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_VOICEMAIL_CHARS
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'*' || byte == b'#')
}

pub fn is_user_part(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_USER_CHARS
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'+' | b'-'))
}

pub fn aor(user: &str, domain: &str) -> String {
    format!("sip:{user}@{domain}")
}

pub fn user_of(aor: &str) -> &str {
    let rest = aor.split_once(':').map_or(aor, |(_, rest)| rest);
    rest.rsplit_once('@').map_or(rest, |(user, _)| user)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_names_follow_the_console_rule() {
        for good in ["pbx.example.com", "PBX-1.example", "a", &"a".repeat(63)] {
            assert!(is_host_name(good), "{good}");
        }
        for bad in [
            "",
            "https://x",
            "-pbx.example",
            "pbx-.example",
            "pbx..example",
            "pbx.example/",
            "p bx",
            &"a".repeat(64),
            &format!("{}.b", "a.".repeat(126)),
        ] {
            assert!(!is_host_name(bad), "{bad}");
        }
    }

    #[test]
    fn uris_numbers_and_user_parts_are_checked() {
        assert!(is_sip_uri("sip:proxy.example:5061;lr"));
        assert!(is_sip_uri("SIPS:proxy.example"));
        assert!(!is_sip_uri("sip:"));
        assert!(!is_sip_uri("http://proxy.example"));
        assert!(!is_sip_uri("sip:proxy.example/path"));
        assert!(is_stun_url("stun:stun.example:3478"));
        assert!(!is_stun_url("turn:stun.example"));
        assert!(!is_stun_url("stun:a,b"));
        assert!(is_voicemail_number("*97#"));
        assert!(!is_voicemail_number("97a"));
        assert!(!is_voicemail_number(&"9".repeat(33)));
        assert!(is_user_part("ana.r_1+2-3"));
        assert!(!is_user_part("ana@pbx"));
        assert!(!is_user_part(&"a".repeat(65)));
        assert_eq!(aor("1001", "pbx.example"), "sip:1001@pbx.example");
        assert_eq!(user_of("sip:1001@pbx.example"), "1001");
        assert_eq!(user_of("1001"), "1001");
    }
}
