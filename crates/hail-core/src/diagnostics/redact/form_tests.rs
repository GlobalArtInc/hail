use super::{NumberPolicy, REDACTED, Redactor};

const SECRET: &str = "SEKRET9";

fn redact(input: &str) -> String {
    Redactor::new(NumberPolicy::Keep).redact(input)
}

fn assert_hidden(input: &str, forms: &[&str]) {
    let output = redact(input);
    for form in forms {
        assert!(
            !output.contains(form),
            "{form:?} leaked from {input:?} into {output:?}"
        );
    }
    assert!(output.contains(REDACTED), "nothing redacted in {output:?}");
}

#[allow(dead_code)]
#[derive(Debug)]
enum Credential {
    Bearer(&'static str),
    Basic(&'static str),
}

#[allow(dead_code)]
#[derive(Debug)]
struct Password(Option<Option<Option<&'static str>>>);

#[allow(dead_code)]
#[derive(Debug)]
struct Secret(&'static str);

#[allow(dead_code)]
#[derive(Debug)]
enum Scheme {
    Digest { response: &'static str },
}

#[allow(dead_code)]
#[derive(Debug)]
struct Authorization(Scheme);

#[test]
fn scheme_calls_hide_the_token_across_pretty_debug_lines_up_to_the_closing_quote() {
    for input in [
        format!("{:#?}", Credential::Bearer("SEKRET9")),
        format!("{:#?}", Credential::Basic("SEKRET9")),
        format!("{:?}", format!("{:#?}", Credential::Basic("SEKRET9"))),
        format!("{:?} user=bob", Credential::Basic("SEKRET9:x@y!z")),
        "Basic(\"abc!SEKRET9\") user=bob".to_owned(),
        "Bearer(\"abc!SEKRET9\")".to_owned(),
        "Basic \"abc!SEKRET9\" user=bob".to_owned(),
    ] {
        assert_hidden(&input, &[SECRET, "abc!", ":x@y!z"]);
    }
    assert_eq!(
        redact("Basic(\"S!x\") user=bob"),
        "Basic([REDACTED]) user=bob"
    );
    assert_eq!(
        redact("Bearer(\"S!x\") user=bob"),
        "Bearer([REDACTED]) user=bob"
    );
    assert_hidden("Bearer(Some(\"SEKRET9\")) user=bob", &[SECRET]);
    assert_hidden("Bearer([REDACTED]SEKRET9) user=bob", &[SECRET]);
}

#[test]
fn userinfo_ends_at_the_last_at_sign_and_token_schemes_hide_it_whole() {
    for (input, kept) in [
        ("https://bob:p@SEKRET9@host/x", "https://[REDACTED]@host/x"),
        ("https://us@er:SEKRET9@host", "https://[REDACTED]@host"),
        (
            "https://SEKRET9:x-oauth-basic@host/x",
            "https://[REDACTED]@host/x",
        ),
        (
            "sip:us@er:SEKRET9@pbx.example",
            "sip:us@er:[REDACTED]@pbx.example",
        ),
        ("sip:bob:p@SEKRET9@pbx>", "sip:bob:[REDACTED]@pbx>"),
        ("sip:bob;x=1:SEKRET9@pbx", "sip:bob;x=1:[REDACTED]@pbx"),
        (
            "git+https://SEKRET9@github.com/x",
            "git+https://[REDACTED]@github.com/x",
        ),
        (
            "git+https://SEKRET9:x-oauth-basic@github.com/x",
            "git+https://[REDACTED]@github.com/x",
        ),
    ] {
        assert_eq!(redact(input), kept);
    }
    let long = format!("https://{}@host/x", "SEKRET9".repeat(100));
    assert_eq!(redact(&long), "https://[REDACTED]@host/x");
    for plain in [
        "sip:alice@pbx.example;transport=tls see https://host/a@b",
        "sip:alice@example.com;sip:bob@example.com sip:carol@example.com",
    ] {
        assert_eq!(redact(plain), plain);
    }
}

#[test]
fn url_parameters_after_encoded_ampersands_and_cloud_signatures_are_hidden() {
    for input in [
        "https://h/x?a=1&#38;sig=SEKRET9&b=2",
        "https://h/x?a=1&#x26;sig=SEKRET9",
        "https://h/x?a=1&#0038;sig=SEKRET9",
        "{\"url\":\"https://h/x?a=1\\u0026sig=SEKRET9\"}",
        "https://s3.example/o?X-Amz-Signature=SEKRET9&x=1",
        "https://storage.example/o?X-Goog-Signature=SEKRET9",
    ] {
        assert_hidden(input, &[SECRET]);
    }
    let plain = "https://h/x?a=1&#38;b=2&#x26;design=on";
    assert_eq!(redact(plain), plain);
}

#[test]
fn secret_field_names_outside_the_old_lists_are_hidden() {
    for name in [
        "session_key",
        "encryption_key",
        "signing_key",
        "sdes_key",
        "accessKey",
        "key_material",
        "otp",
        "pin",
        "code_verifier",
        "device_code",
        "passcode",
        "jwt",
        "bearer",
        "X-Hail-Session",
        "X-Amz-Signature",
        "Signature",
        "hmac_key",
        "auth_key",
        "shared_key",
        "license_key",
        "recovery_code",
        "oauth_verifier",
    ] {
        assert_hidden(&format!("{name}: SEKRET9"), &[SECRET]);
        assert_hidden(&format!("{name}=SEKRET9"), &[SECRET]);
        assert_hidden(&format!("{{\"{name}\":\"SEKRET9\"}}"), &[SECRET]);
    }
    let plain = "pinned=1 hotplug=usb ping: 20ms keymap=us otpauth_enabled=false session: 4";
    assert_eq!(redact(plain), plain);
}

#[test]
fn values_in_deep_wrappers_pairs_and_wrapped_structs_are_hidden() {
    let header = Authorization(Scheme::Digest {
        response: "SEKRET9",
    });
    for input in [
        format!("{:?}", Password(Some(Some(Some("SEKRET9"))))),
        format!("{:#?}", Password(Some(Some(Some("SEKRET9"))))),
        format!("{:?}", ("password", Some("SEKRET9"))),
        format!("{:#?}", ("password", Some("SEKRET9"))),
        format!("{:?}", ("password", Secret("SEKRET9"))),
        format!("{header:?}"),
        format!("{header:#?}"),
    ] {
        assert_hidden(&input, &[SECRET]);
    }
    for none in [
        format!("{:?}", ("password", None::<&str>)),
        format!("{:?}", Password(Some(Some(None)))),
        format!("Password({}None{})", "Some(".repeat(8), ")".repeat(9)),
    ] {
        assert_eq!(redact(&none), none);
    }
}

#[test]
fn xml_elements_with_attributes_cdata_and_prefixes_are_hidden() {
    for input in [
        "<password attr=\"1\">SEKRET9</password>",
        "<password\n  kind='a>b'>SEKRET9</password>",
        "<token><![CDATA[SEKRET9]]></token>",
        "<token><![CDATA[a<b SEKRET9]]></token>",
        "<a:password>SEKRET9</a:password>",
        "<a:password xmlns:a=\"urn:x\">SEKRET9</a:password>",
    ] {
        assert_hidden(input, &[SECRET]);
        assert!(redact(input).ends_with("password>") || redact(input).ends_with("token>"));
    }
    let plain = "<password/> <password kind=\"x\"/> <b>bold</b>";
    assert_eq!(redact(plain), plain);
}

#[allow(dead_code)]
#[derive(Debug)]
struct Token {
    value: &'static str,
}

#[test]
fn struct_named_after_a_secret_hides_only_its_fields() {
    let line = format!("{:?} user=bob", Token { value: "S}{x" });
    assert_eq!(redact(&line), "Token { [REDACTED] } user=bob");

    let pretty = format!("{:#?}\nuser=bob", Token { value: SECRET });
    assert_eq!(redact(&pretty), "Token {\n    [REDACTED]\n}\nuser=bob");
}

#[test]
fn names_schemes_and_uris_right_after_an_escaped_line_break_are_hidden() {
    for escape in ["\\n", "\\r\\n", "\\t", "\\u000a", "\\x0a"] {
        for form in [
            "pin=SEKRET9",
            "key=SEKRET9",
            "pass=SEKRET9",
            "bearer: SEKRET9",
            "--password SEKRET9",
            "Bearer SEKRET9",
            "Bearer(\\\"SEKRET9\\\")",
            "sip:alice:SEKRET9@pbx",
            "https://SEKRET9@host/x",
            "Digest username=a, response=SEKRET9",
            "eyJhbGciOiJFUzI1NiJ9.eyJzdWIiOiJ4In0.SEKRET9",
        ] {
            let input = format!("{{\"cfg\":\"user=bob{escape}{form}\"}}");
            assert_hidden(&input, &[SECRET]);
        }
    }
    assert_hidden("C:\\token=SEKRET9", &[SECRET]);
    let plain = "{\"cfg\":\"a\\npinned=1\\tkeymap=us\\u000asip:alice@pbx\"}";
    assert_eq!(redact(plain), plain);
}
