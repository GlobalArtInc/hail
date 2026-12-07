use hail_core::uri::{self, Destination, MAX_NUMBER_SYMBOLS};

pub(super) const MAX_TARGET_BYTES: usize = 256;
const MAX_USER_BYTES: usize = 64;
const SEPARATORS: [char; 5] = [' ', '-', '.', '(', ')'];
const USER_MARKS: &[u8] = b"-_.!~*'()+";

pub(super) fn checked(target: &str) -> Option<&str> {
    if target.len() > MAX_TARGET_BYTES || target.chars().any(char::is_control) {
        return None;
    }
    let trimmed = target.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

pub(super) fn domain(aor: &str) -> Option<String> {
    let parsed = uri::parse(aor).ok()?;
    match parsed.destination() {
        Destination::Sip(_) => parsed
            .display()
            .rsplit_once('@')
            .map(|(_, host)| host.to_owned()),
        Destination::Number(_) => None,
    }
}

pub(super) fn sip_uri(target: &str, domain: &str) -> Option<String> {
    let number = if uri::has_supported_scheme(target) {
        let parsed = uri::parse(target).ok()?;
        match parsed.destination() {
            Destination::Sip(sip) => return engine_safe(sip).then(|| sip.clone()),
            Destination::Number(number) => number.clone(),
        }
    } else {
        number(target)?
    };
    user_safe(&number).then(|| format!("sip:{number}@{domain}"))
}

fn number(text: &str) -> Option<String> {
    let (global, body) = match text.strip_prefix('+') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let mut out = String::from(if global { "+" } else { "" });
    for symbol in body.chars() {
        match symbol {
            '0'..='9' => out.push(symbol),
            '*' if !global => out.push(symbol),
            _ if SEPARATORS.contains(&symbol) => {}
            _ => return None,
        }
    }
    let symbols = out.len() - usize::from(global);
    (1..=MAX_NUMBER_SYMBOLS).contains(&symbols).then_some(out)
}

fn user_safe(user: &str) -> bool {
    !user.is_empty()
        && user.len() <= MAX_USER_BYTES
        && user
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || USER_MARKS.contains(&byte))
}

fn engine_safe(sip: &str) -> bool {
    let Some((scheme, rest)) = sip.split_once(':') else {
        return false;
    };
    if !matches!(scheme, "sip" | "sips") || rest.contains(';') {
        return false;
    }
    rest.rsplit_once('@')
        .is_some_and(|(user, host)| user_safe(user) && !host.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_become_a_uri_on_the_account_domain() {
        for (typed, expected) in [
            ("201", "sip:201@pbx.example"),
            (" +1 (555) 010-2030 ", "sip:+15550102030@pbx.example"),
            ("*72", "sip:*72@pbx.example"),
            ("tel:+1-555-0100", "sip:+15550100@pbx.example"),
            ("callto:0049.30.1234", "sip:0049301234@pbx.example"),
        ] {
            let target = checked(typed).unwrap();
            assert_eq!(
                sip_uri(target, "pbx.example").as_deref(),
                Some(expected),
                "{typed}"
            );
        }
    }

    #[test]
    fn a_sip_link_keeps_its_own_host_after_the_strict_parser() {
        assert_eq!(
            sip_uri("SIP:alice@Other.Example", "pbx.example").as_deref(),
            Some("sip:alice@other.example")
        );
        assert_eq!(
            sip_uri("sips:bob@[2001:db8::1]:5061", "pbx.example").as_deref(),
            Some("sips:bob@[2001:db8::1]:5061")
        );
    }

    #[test]
    fn targets_the_engine_cannot_carry_safely_are_refused() {
        for typed in [
            "alice",
            "sip:alice:pw@pbx.example",
            "sip:alice@pbx.example?subject=x",
            "sip:alice@pbx.example;user=phone",
            "sip:pbx.example",
            "sip:a%20b@pbx.example",
            "sip:a&b@pbx.example",
            "sip:a,b@pbx.example",
            "12#3",
            "tel:%2312",
            "tel:*72%23",
            "tel:#12",
            "callto:%2399",
            "+1*2",
            "http://evil.example/201",
            "tel:",
            "--",
            "123456789012345678901234567890123",
        ] {
            assert_eq!(sip_uri(typed, "pbx.example"), None, "{typed}");
        }
    }

    const OUTSIDE_THE_ALLOWLIST: [&str; 12] = [
        "%23", "%3B", "%3F", "%20", "%09", "%00", "%7F", "%25", "&", "=", "$", ",",
    ];

    #[test]
    fn the_user_part_keeps_only_letters_digits_and_the_marks() {
        let longest = "a".repeat(64);
        for user in ["aZ09", longest.as_str()]
            .into_iter()
            .chain(["-", "_", ".", "!", "~", "*", "'", "(", ")", "+"])
        {
            assert!(user_safe(user), "{user:?}");
        }
        assert!(!user_safe(""));
        assert!(!user_safe(&"a".repeat(65)));
        for user in [
            "#", ";", "?", " ", "\t", "\u{0}", "\u{7f}", "%", "%23", "&", "=", "$", ",", ":", "@",
            "/", "é",
        ] {
            assert!(!user_safe(user), "{user:?}");
            assert!(!user_safe(&format!("1{user}2")), "{user:?}");
        }
    }

    #[test]
    fn a_sip_target_keeps_its_user_part_only_inside_the_allowlist() {
        let longest = "a".repeat(MAX_USER_BYTES);
        for scheme in ["sip", "sips", "callto:sip", "callto:sips"] {
            let kept = if scheme.ends_with("sips") {
                "sips"
            } else {
                "sip"
            };
            for user in ["a-_.!~*'()+9", longest.as_str()] {
                assert_eq!(
                    sip_uri(&format!("{scheme}:{user}@pbx.example"), "other.example"),
                    Some(format!("{kept}:{user}@pbx.example")),
                    "{scheme} {user}"
                );
            }
            let too_long = format!("{longest}a");
            for user in OUTSIDE_THE_ALLOWLIST
                .iter()
                .map(|symbol| format!("1{symbol}2"))
                .chain([too_long])
            {
                assert_eq!(
                    sip_uri(&format!("{scheme}:{user}@pbx.example"), "other.example"),
                    None,
                    "{scheme} {user}"
                );
            }
        }
    }

    #[test]
    fn a_number_target_keeps_only_digits_star_and_a_leading_plus() {
        for scheme in ["tel:", "callto:", ""] {
            for (number, expected) in [("*72", "*72"), ("+15550100", "+15550100")] {
                assert_eq!(
                    sip_uri(&format!("{scheme}{number}"), "pbx.example"),
                    Some(format!("sip:{expected}@pbx.example")),
                    "{scheme}{number}"
                );
            }
            for number in ["12#3", "#12", "12%233", "12;3", "12?3", "12\u{0}3", "12%3"]
                .into_iter()
                .chain(OUTSIDE_THE_ALLOWLIST)
            {
                assert_eq!(
                    sip_uri(&format!("{scheme}{number}"), "pbx.example"),
                    None,
                    "{scheme}{number}"
                );
            }
        }
    }

    #[test]
    fn a_target_is_bounded_and_free_of_control_characters() {
        assert!(checked(&"1".repeat(MAX_TARGET_BYTES)).is_some());
        assert!(checked(&"1".repeat(MAX_TARGET_BYTES + 1)).is_none());
        assert!(checked("20\u{0}1").is_none());
        assert!(checked("201\r\nVia: x").is_none());
        assert!(checked("   ").is_none());
    }

    #[test]
    fn the_domain_comes_from_the_account_address() {
        assert_eq!(
            domain("sip:alice@pbx.example").as_deref(),
            Some("pbx.example")
        );
        assert_eq!(
            domain("sips:alice@pbx.example:5061").as_deref(),
            Some("pbx.example:5061")
        );
        assert_eq!(domain("tel:+15550100"), None);
        assert_eq!(domain("not an address"), None);
    }
}
