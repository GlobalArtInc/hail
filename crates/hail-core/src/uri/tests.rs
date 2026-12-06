use crate::uri::{Destination, MAX_URI_LEN, UriError, has_supported_scheme, parse};

fn number(input: &str) -> (String, String) {
    match parse(input) {
        Ok(target) => match target.destination() {
            Destination::Number(number) => (number.clone(), target.display().to_owned()),
            Destination::Sip(uri) => panic!("{input:?} parsed as SIP {uri}"),
        },
        Err(error) => panic!("{input:?} rejected: {error:?}"),
    }
}

fn sip(input: &str) -> (String, String) {
    match parse(input) {
        Ok(target) => match target.destination() {
            Destination::Sip(uri) => (uri.clone(), target.display().to_owned()),
            Destination::Number(number) => panic!("{input:?} parsed as number {number}"),
        },
        Err(error) => panic!("{input:?} rejected: {error:?}"),
    }
}

#[test]
fn tel_links_normalise_to_dial_strings() {
    let cases = [
        ("tel:+15551234567", "+15551234567"),
        ("TEL:+1-555-123-4567", "+15551234567"),
        ("tel:+1.(555).123", "+1555123"),
        ("tel:+1%20(555)%20123-4567", "+15551234567"),
        ("tel:555-1234", "5551234"),
        ("tel:*67", "*67"),
        ("tel:#31#", "#31#"),
        ("tel:%2331%23", "#31#"),
        ("tel:7042;phone-context=example.com", "7042"),
        ("tel:7042;phone-context=+1-555", "7042"),
        ("tel:+15551234;ext=12-3", "+15551234"),
        ("tel:+15551234;isub=abc.1;EXT=9", "+15551234"),
        ("callto:+15551234567", "+15551234567"),
        ("CallTo:555-1234", "5551234"),
        (
            "tel:12345678901234567890123456789012",
            "12345678901234567890123456789012",
        ),
    ];
    for (input, expected) in cases {
        assert_eq!(
            number(input),
            (expected.to_owned(), expected.to_owned()),
            "{input}"
        );
    }
}

#[test]
fn sip_links_normalise_without_headers() {
    let cases = [
        (
            "sip:alice@example.com",
            "sip:alice@example.com",
            "alice@example.com",
        ),
        (
            "SIP:Alice@Example.COM:5060",
            "sip:Alice@example.com:5060",
            "Alice@example.com:5060",
        ),
        (
            "sips:bob@pbx.example.com",
            "sips:bob@pbx.example.com",
            "bob@pbx.example.com",
        ),
        (
            "sip:pbx.example.com",
            "sip:pbx.example.com",
            "pbx.example.com",
        ),
        (
            "sip:alice@192.0.2.1:05060",
            "sip:alice@192.0.2.1:5060",
            "alice@192.0.2.1:5060",
        ),
        (
            "sip:alice@[2001:DB8::1]:5061",
            "sip:alice@[2001:db8::1]:5061",
            "alice@[2001:db8::1]:5061",
        ),
        (
            "sip:alice@example.com;TRANSPORT=TCP",
            "sip:alice@example.com",
            "alice@example.com",
        ),
        (
            "sip:victim@evil.example;transport=udp",
            "sip:victim@evil.example",
            "victim@evil.example",
        ),
        (
            "sip:+1555@example.com;user=phone;transport=udp",
            "sip:+1555@example.com;user=phone",
            "+1555@example.com",
        ),
        (
            "sip:%61lice%3b@example.com",
            "sip:alice%3B@example.com",
            "alice%3B@example.com",
        ),
        (
            "sip:evil%40bank.example@attacker.example",
            "sip:evil%40bank.example@attacker.example",
            "evil%40bank.example@attacker.example",
        ),
        (
            "callto:sip:alice@example.com",
            "sip:alice@example.com",
            "alice@example.com",
        ),
        (
            "callto:SIPS:alice@example.com",
            "sips:alice@example.com",
            "alice@example.com",
        ),
        (
            "sip:alice@xn--bcher-kva.example",
            "sip:alice@xn--bcher-kva.example",
            "alice@xn--bcher-kva.example",
        ),
    ];
    for (input, uri, display) in cases {
        assert_eq!(sip(input), (uri.to_owned(), display.to_owned()), "{input}");
    }
}

#[test]
fn malformed_and_dangerous_links_are_rejected() {
    let too_long = format!("tel:+1{}", "5".repeat(MAX_URI_LEN));
    let long_host = format!("sip:alice@{}.example", "a".repeat(250));
    let long_label = format!("sip:alice@{}.example", "a".repeat(64));
    let cases: Vec<(&str, UriError)> = vec![
        ("", UriError::Empty),
        (&too_long, UriError::TooLong),
        (
            "sip:alice@example.com?Replaces=abc%40host",
            UriError::HeadersNotAllowed,
        ),
        (
            "sip:alice@example.com?Route=%3Csip:evil%3E",
            UriError::HeadersNotAllowed,
        ),
        (
            "sip:alice@example.com?body=x&call-info=y",
            UriError::HeadersNotAllowed,
        ),
        (
            "sip:alice@example.com?subject=hi",
            UriError::HeadersNotAllowed,
        ),
        (
            "sip:alice@example.com\r\nRoute: <sip:evil>",
            UriError::IllegalCharacter,
        ),
        (
            "sip:alice%0d%0aRoute%3aevil@example.com",
            UriError::IllegalCharacter,
        ),
        ("tel:+1555%0A", UriError::IllegalCharacter),
        ("tel:+1555\0", UriError::IllegalCharacter),
        ("sip:alice%00@example.com", UriError::IllegalCharacter),
        ("sip:alice@exa mple.com", UriError::IllegalCharacter),
        (" tel:+1555", UriError::IllegalCharacter),
        ("sip:alice@bücher.example", UriError::IllegalCharacter),
        ("tel:+1555\u{202e}", UriError::IllegalCharacter),
        ("sip:alice:secret@example.com", UriError::PasswordNotAllowed),
        (
            "sip:alice:se;cret@example.com",
            UriError::PasswordNotAllowed,
        ),
        ("sip:alice:@example.com", UriError::PasswordNotAllowed),
        ("sip:alice@", UriError::InvalidHost),
        ("sip:", UriError::InvalidHost),
        ("sip:alice@:5060", UriError::InvalidHost),
        ("sip:alice@example.com:0", UriError::InvalidPort),
        ("sip:alice@example.com:65536", UriError::InvalidPort),
        ("sip:alice@example.com:", UriError::InvalidPort),
        ("sip:alice@example.com:+80", UriError::InvalidPort),
        ("sip:alice@example.com:000080", UriError::InvalidPort),
        ("sip:alice@2001:db8::1", UriError::InvalidPort),
        ("sip:alice@[2001:db8::1", UriError::InvalidHost),
        ("sip:alice@[fe80::1%25en0]", UriError::InvalidHost),
        ("sip:alice@[192.0.2.1]", UriError::InvalidHost),
        ("sip:alice@256.0.0.1", UriError::InvalidHost),
        ("sip:alice@01.2.3.4", UriError::InvalidHost),
        ("sip:alice@1.2.3", UriError::InvalidHost),
        ("sip:alice@-bad.example", UriError::InvalidHost),
        ("sip:alice@example.com.", UriError::InvalidHost),
        ("sip:alice@example..com", UriError::InvalidHost),
        ("sip:alice@0x7f.0.0.1", UriError::InvalidHost),
        ("sip:alice@example.123", UriError::InvalidHost),
        (&long_host, UriError::InvalidHost),
        (&long_label, UriError::InvalidHost),
        ("sip://alice@example.com", UriError::InvalidUser),
        ("sip:@example.com", UriError::InvalidUser),
        ("sip:al<ice@example.com", UriError::InvalidUser),
        ("sip:alice%20x@example.com", UriError::InvalidUser),
        ("sip:alice%zz@example.com", UriError::MalformedEscape),
        ("sip:alice%4@example.com", UriError::MalformedEscape),
        ("sip:alice%c3%bc@example.com", UriError::IllegalCharacter),
        (
            "sip:alice@example.com;maddr=evil.example",
            UriError::UnsupportedParameter,
        ),
        ("sip:alice@example.com;lr", UriError::InvalidParameter),
        (
            "sip:alice@example.com;transport=tcp;transport=udp",
            UriError::InvalidParameter,
        ),
        (
            "sip:alice@example.com;transport=sctp",
            UriError::InvalidParameter,
        ),
        (
            "sips:alice@example.com;transport=udp",
            UriError::InvalidParameter,
        ),
        ("sip:alice@example.com;", UriError::InvalidParameter),
        (
            "sip:alice@example.com;user=phone;user=ip",
            UriError::InvalidParameter,
        ),
        ("tel:", UriError::InvalidNumber),
        ("tel:+", UriError::InvalidNumber),
        ("tel:+1*555", UriError::InvalidNumber),
        ("tel:+1555ab", UriError::InvalidNumber),
        ("tel:+1555%2B", UriError::InvalidNumber),
        (
            "tel:123456789012345678901234567890123",
            UriError::InvalidNumber,
        ),
        ("tel:+1555?body=x", UriError::InvalidNumber),
        ("tel:+1555;ext=", UriError::InvalidParameter),
        ("tel:+1555;ext=1;ext=2", UriError::InvalidParameter),
        ("tel:+1555;ext=1a", UriError::InvalidParameter),
        ("tel:+1555;isub=a%20b", UriError::InvalidParameter),
        ("tel:7042;phone-context=-bad", UriError::InvalidParameter),
        ("tel:7042;phone-context=0x7f.1", UriError::InvalidParameter),
        ("tel:+1555;tgrp=x", UriError::UnsupportedParameter),
        ("callto:", UriError::InvalidNumber),
        ("callto://+15551234", UriError::InvalidNumber),
        ("callto:tel:+1555", UriError::UnsupportedScheme),
        ("callto:callto:+1555", UriError::UnsupportedScheme),
        ("http://example.com", UriError::UnsupportedScheme),
        ("+15551234567", UriError::UnsupportedScheme),
        ("javascript:alert(1)", UriError::UnsupportedScheme),
    ];
    for (input, expected) in cases {
        assert_eq!(parse(input), Err(expected), "{input:?}");
    }
}

#[test]
fn length_limits_hold_at_the_boundary() {
    let label = "a".repeat(63);
    let host = format!("{label}.{label}.{label}.{}", "b".repeat(61));
    assert_eq!(host.len(), 253);
    assert!(parse(&format!("sip:{host}")).is_ok());
    assert_eq!(parse(&format!("sip:{host}x")), Err(UriError::InvalidHost));

    let fill = |len: usize| format!("sip:{}@example.com", "u".repeat(len - 16));
    assert_eq!(fill(MAX_URI_LEN).len(), MAX_URI_LEN);
    assert!(parse(&fill(MAX_URI_LEN)).is_ok());
    assert_eq!(parse(&fill(MAX_URI_LEN + 1)), Err(UriError::TooLong));

    let mapped = |user: usize| format!("sip:{}@[::ffff:ffff:ffff]", "u".repeat(user));
    let fits = parse(&mapped(483)).expect("a 512-byte canonical form fits");
    assert_eq!(fits.to_uri().len(), MAX_URI_LEN);
    assert_eq!(mapped(489).len(), MAX_URI_LEN);
    for user in [484, 489] {
        assert_eq!(parse(&mapped(user)), Err(UriError::TooLong), "{user}");
    }

    assert!(parse("sip:alice@example.com:1").is_ok());
    assert!(parse("sip:alice@example.com:65535").is_ok());
}

#[test]
fn only_dial_schemes_are_recognised() {
    for input in ["tel:1", "SIP:a@b.c", "sips:x", "callto:1"] {
        assert!(has_supported_scheme(input), "{input}");
    }
    for input in [
        "--flag",
        "/Applications/Hail.app",
        "https://example.com",
        "tel",
    ] {
        assert!(!has_supported_scheme(input), "{input}");
    }
}

#[test]
fn errors_never_echo_the_link() {
    let error = parse("sip:alice:hunter2@example.com").unwrap_err();
    assert!(!format!("{error} {error:?}").contains("hunter2"));
}
