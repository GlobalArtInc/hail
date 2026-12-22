use hail_sip::RegistrationFailure;

use super::{FaultKind, RegistrationFault};

const MAX_TEXT: usize = 64;
const LIMIT_MARKERS: [&str; 5] = ["maximum", "max ", "max-", "limit", "exceed"];
const MAX_ERRNO_PREFIX: usize = 48;
const MAX_TOKEN: usize = 20;
const MIXED_TOKEN: usize = 8;

pub(crate) fn fault(reason: &RegistrationFailure, detail: &str) -> RegistrationFault {
    match status_of(detail) {
        Some(status) => with_status(status, detail),
        None => without_status(reason, detail),
    }
}

fn status_of(detail: &str) -> Option<u16> {
    let digits = detail.get(..3)?;
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if detail.as_bytes().get(3).is_some_and(|byte| *byte != b' ') {
        return None;
    }
    digits
        .parse()
        .ok()
        .filter(|status| (100..=699).contains(status))
}

fn with_status(status: u16, detail: &str) -> RegistrationFault {
    let phrase = detail.get(4..).unwrap_or("");
    RegistrationFault {
        kind: classify(status, phrase),
        status: Some(status),
        text: Some(status_text(status, phrase)),
    }
}

fn classify(status: u16, phrase: &str) -> FaultKind {
    let lower = phrase.to_ascii_lowercase();
    let limited =
        LIMIT_MARKERS.iter().any(|marker| lower.contains(marker)) || lower.contains("too many");
    if limited && matches!(status, 403 | 500..=599) {
        return FaultKind::Limit;
    }
    match status {
        401 | 407 => FaultKind::Credentials,
        403 => FaultKind::Forbidden,
        404 | 604 => FaultKind::NotFound,
        408 => FaultKind::Network,
        500..=599 => FaultKind::Server,
        _ => FaultKind::Other,
    }
}

fn status_text(status: u16, phrase: &str) -> String {
    let words: Vec<String> = phrase
        .split_whitespace()
        .filter(|token| plain_token(token))
        .map(str::to_owned)
        .collect();
    let mut text = status.to_string();
    if !words.is_empty() {
        text.push(' ');
        text.push_str(&words.join(" "));
    }
    let mut text: String = text.chars().take(MAX_TEXT).collect();
    text.truncate(text.trim_end().len());
    text
}

fn allowed(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '\'' | '(' | ')' | ',')
}

fn plain_token(token: &str) -> bool {
    if token.is_empty() || token.len() > MAX_TOKEN || !token.chars().all(allowed) {
        return false;
    }
    let mixed = token.bytes().any(|byte| byte.is_ascii_alphabetic())
        && token.bytes().any(|byte| byte.is_ascii_digit());
    !(mixed && token.len() >= MIXED_TOKEN)
}

fn without_status(reason: &RegistrationFailure, detail: &str) -> RegistrationFault {
    let kind = match reason {
        RegistrationFailure::TlsVerification => FaultKind::Tls,
        RegistrationFailure::Network | RegistrationFailure::Timeout => FaultKind::Network,
        _ => FaultKind::Other,
    };
    RegistrationFault {
        kind,
        status: None,
        text: errno_text(detail).map(str::to_owned),
    }
}

fn errno_text(detail: &str) -> Option<&str> {
    let open = detail.rfind(" [")?;
    let prefix = &detail[..open];
    let digits = detail[open + 2..].strip_suffix(']')?;
    let first = prefix.chars().next()?;
    let prefix_ok = first.is_ascii_alphabetic()
        && prefix.len() <= MAX_ERRNO_PREFIX
        && prefix
            .chars()
            .all(|c| c.is_ascii_alphabetic() || matches!(c, ' ' | ',' | '\'' | '-'));
    let words_ok = prefix.split_whitespace().all(plain_token);
    let digits_ok = (1..=4).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    (prefix_ok && words_ok && digits_ok).then_some(detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth(detail: &str) -> RegistrationFault {
        fault(&RegistrationFailure::AuthRejected, detail)
    }

    fn other(detail: &str) -> RegistrationFault {
        fault(&RegistrationFailure::Other(detail.to_owned()), detail)
    }

    #[test]
    fn statuses_and_phrases_pick_a_kind() {
        let cases = [
            ("401 Unauthorized", FaultKind::Credentials, 401),
            (
                "407 Proxy Authentication Required",
                FaultKind::Credentials,
                407,
            ),
            ("403 Forbidden", FaultKind::Forbidden, 403),
            ("403 Maximum Registrations Exceeded", FaultKind::Limit, 403),
            ("403 Max Contacts Exceeded", FaultKind::Limit, 403),
            ("503 Service Unavailable", FaultKind::Server, 503),
            ("503 Too Many Registrations", FaultKind::Limit, 503),
            ("404 Not Found", FaultKind::NotFound, 404),
            ("604 Does Not Exist Anywhere", FaultKind::NotFound, 604),
            ("423 Interval Too Brief", FaultKind::Other, 423),
            ("408 Request Timeout", FaultKind::Network, 408),
        ];
        for (detail, kind, status) in cases {
            let got = other(detail);
            assert_eq!(got.kind, kind, "{detail}");
            assert_eq!(got.status, Some(status), "{detail}");
        }
        assert_eq!(auth("403 Forbidden").text.as_deref(), Some("403 Forbidden"));
    }

    #[test]
    fn a_failure_without_a_status_follows_the_engine_reason() {
        let refused = fault(&RegistrationFailure::Network, "Connection refused [111]");
        assert_eq!(refused.kind, FaultKind::Network);
        assert_eq!(refused.status, None);
        assert_eq!(refused.text.as_deref(), Some("Connection refused [111]"));
        let tls = fault(&RegistrationFailure::TlsVerification, "verify failed");
        assert_eq!(tls.kind, FaultKind::Tls);
        assert_eq!(tls.text, None);
        assert_eq!(other("something odd").kind, FaultKind::Other);
    }

    #[test]
    fn hosts_addresses_and_call_ids_stay_out_of_the_text() {
        assert_eq!(
            auth("403 Forbidden for 9911@pbx.example.com")
                .text
                .as_deref(),
            Some("403 Forbidden for")
        );
        assert_eq!(
            auth("403 Forbidden 10.0.0.1:5060").text.as_deref(),
            Some("403 Forbidden")
        );
        let leaked = auth("403 Forbidden Call-ID: a1b2@host").text.unwrap();
        assert_eq!(leaked, "403 Forbidden");
        assert!(!leaked.contains('@') && !leaked.contains("host"));
    }

    #[test]
    fn the_text_is_short_ascii_without_control_characters() {
        let long = format!("403 {}", "Forbidden ".repeat(20));
        let text = auth(&long).text.unwrap();
        assert!(text.chars().count() <= MAX_TEXT);
        assert_eq!(text, text.trim_end());
        assert!(text.starts_with("403 Forbidden Forbidden"));
        let noisy = auth("403 For\u{7}bidden \u{43f}\u{440}\u{438} caf\u{e9}\tok");
        assert_eq!(noisy.text.as_deref(), Some("403 ok"));
    }

    #[test]
    fn plain_reason_phrases_survive() {
        let cases = [
            "403 Forbidden",
            "401 Unauthorized",
            "503 Too Many Registrations",
            "403 Maximum Registrations Exceeded",
            "503 Service Unavailable",
            "407 Proxy Authentication Required",
            "403 Forbidden (no such user), retry",
            "403 Forbidden Call-ID",
        ];
        for detail in cases {
            assert_eq!(auth(detail).text.as_deref(), Some(detail), "{detail}");
        }
    }

    #[test]
    fn identifying_tokens_never_reach_the_text() {
        let long_word = "x".repeat(21);
        let very_long = "y".repeat(10_000);
        let cases = [
            "403 Forbidden a1b2c3d4e5f60718293a4b5c6d7e8f90",
            "403 Forbidden user%409911%40pbx",
            "403 Forbidden %41",
            "403 Forbidden user9911pbx",
            "403 Forbidden 1234567a",
            "403 Forbidden pbx.example.com",
            "403 Forbidden 10.0.0.1",
            "403 Forbidden 10.0.0.1:5060",
            "403 Forbidden [2001:db8::1]",
            "403 Forbidden sip:9911@pbx.example.com",
            "403 Forbidden <sip:alice@example.com;transport=tls>",
            "403 Forbidden 9911@pbx",
            "403 Forbidden https://pbx.example.com/x",
            "403 Forbidden nonce=abc",
            "403 Forbidden Call-ID:abc",
            "403 Forbidden \u{43f}\u{43e}\u{43b}\u{44c}\u{437}\u{43e}\u{432}\u{430}\u{442}\u{435}\u{43b}\u{44c}",
            "403 Forbidden \u{65e5}\u{672c}\u{8a9e}",
            "403 Forbidden caf\u{e9}",
            "403 Forbidden \u{7}\u{1b}[31m",
            "403 Forbidden\r\nVia: SIP/2.0/UDP 1.2.3.4",
            "403 Forbidden \u{0}\u{0}\u{0}",
            "403 Forbidden xxxxxxxxxxxxxxxxxxxxx",
            &format!("403 Forbidden {long_word}"),
            &format!("403 Forbidden {very_long}"),
        ];
        assert_eq!(cases.len(), 24);
        for detail in cases {
            assert_eq!(
                auth(detail).text.as_deref(),
                Some("403 Forbidden"),
                "{detail}"
            );
            assert_eq!(
                other(detail).text.as_deref(),
                Some("403 Forbidden"),
                "{detail}"
            );
        }
    }

    #[test]
    fn token_length_and_mix_limits_are_inclusive_of_the_edge() {
        let twenty = "a".repeat(20);
        let kept = [
            format!("403 Forbidden {twenty}"),
            "403 Forbidden 123456a".to_owned(),
            "403 Forbidden abcdefgh".to_owned(),
        ];
        for detail in kept {
            assert_eq!(auth(&detail).text.as_deref(), Some(detail.as_str()));
        }
    }

    #[test]
    fn a_long_word_in_an_errno_text_drops_the_text() {
        let long = format!("{} [111]", "a".repeat(30));
        assert_eq!(fault(&RegistrationFailure::Network, &long).text, None);
        let short = fault(&RegistrationFailure::Network, "Connection refused [111]");
        assert_eq!(short.text.as_deref(), Some("Connection refused [111]"));
    }

    #[test]
    fn a_limit_phrase_only_overrides_forbidden_and_server_errors() {
        let cases = [
            (
                "401 Unauthorized, too many attempts",
                FaultKind::Credentials,
            ),
            (
                "407 Proxy Authentication Required, limit exceeded",
                FaultKind::Credentials,
            ),
            ("404 Max Contacts", FaultKind::NotFound),
            ("408 Request Timeout limit", FaultKind::Network),
            ("423 Maximum Interval Exceeded", FaultKind::Other),
            ("403 Request limit", FaultKind::Limit),
            ("500 Too Many Registrations", FaultKind::Limit),
            ("599 Exceeded", FaultKind::Limit),
        ];
        for (detail, kind) in cases {
            assert_eq!(other(detail).kind, kind, "{detail}");
        }
        assert_eq!(
            auth("401 Unauthorized, too many attempts").text.as_deref(),
            Some("401 Unauthorized, too many attempts")
        );
    }

    #[test]
    fn timeouts_and_network_errors_carry_no_wire_reason() {
        for reason in [RegistrationFailure::Timeout, RegistrationFailure::Network] {
            let got = fault(&reason, "Timeout");
            assert_eq!(got.kind, FaultKind::Network);
            assert_eq!(got.status, None);
            assert_eq!(got.text, None);
        }
    }

    #[test]
    fn arbitrary_text_without_a_status_or_errno_is_dropped() {
        for detail in [
            "",
            "no route to 10.0.0.1",
            "Connection refused [abc]",
            "[111]",
        ] {
            assert_eq!(other(detail).text, None, "{detail}");
        }
    }
}
