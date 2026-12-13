use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};

use super::{NumberPolicy, REDACTED, Redactor};

const DIGEST: &str = "response=\"d41d8cd98f00b204e9800998ecf8427e\"";
const SDES_KEY: &str = "WVNfa2V5X21hdGVyaWFsX3Rlc3RfMDEyMzQ1Njc4OQ";
const TOKEN: &str = "rt_Zx81Kq0pLmN4vB7cD2eF9gH3jK6";
const JWT: &str = "eyJhbGciOiJFUzI1NiJ9.eyJzdWIiOiJhbGljZSJ9.c2lnbmF0dXJlX3NlY3JldA";

fn sip_message() -> String {
    format!(
        "INVITE sip:bob@example.com SIP/2.0\r\n\
         Call-ID: a84b4c76e66710\r\n\
         Authorization: Digest username=\"alice\", realm=\"example.com\",\r\n {DIGEST}\r\n\
         Proxy-Authorization: Bearer {TOKEN}\r\n\
         Content-Type: application/sdp\r\n\
         \r\n\
         m=audio 49170 RTP/SAVP 0\r\n\
         a=crypto:1 AES_CM_128_HMAC_SHA1_80 inline:{SDES_KEY}|2^20|1:32\r\n\
         a=sendrecv\r\n"
    )
}

fn redactor() -> Redactor {
    Redactor::new(NumberPolicy::Keep)
}

fn assert_hidden(output: &str, forms: &[&str]) {
    for form in forms {
        assert!(!output.contains(form), "{form:?} leaked into {output:?}");
    }
    assert!(
        output.contains(REDACTED),
        "nothing was redacted in {output:?}"
    );
}

fn secrets() -> [&'static str; 4] {
    [
        "d41d8cd98f00b204e9800998ecf8427e",
        SDES_KEY,
        TOKEN,
        "alice\", realm",
    ]
}

#[test]
fn raw_sip_message_loses_credentials_keys_and_folded_lines_but_keeps_the_rest() {
    let output = redactor().redact(&sip_message());

    assert_hidden(&output, &secrets());
    assert!(output.contains("Call-ID: a84b4c76e66710\r\n"));
    assert!(output.contains("a=crypto:"));
    assert!(output.contains("a=sendrecv\r\n"));
}

#[test]
fn json_and_debug_escaping_do_not_hide_credentials() {
    let message = sip_message();
    let json = serde_json::json!({ "message": message }).to_string();
    let debug = format!("{message:?}");
    let double = format!("{debug:?}");
    let pretty_bytes = format!("{:#?}", message.as_bytes());
    let bytes = format!("{:?}", message.as_bytes());

    for formatted in [json, debug, double, pretty_bytes, bytes] {
        let output = redactor().redact(&formatted);
        assert_hidden(&output, &secrets());
    }
}

#[test]
fn base64_and_percent_encodings_do_not_hide_credentials() {
    let message = sip_message();
    let wrapped: String = STANDARD
        .encode(&message)
        .as_bytes()
        .chunks(76)
        .map(|line| format!("{}\n", std::str::from_utf8(line).unwrap()))
        .collect();
    let urlsafe = format!("payload {}", URL_SAFE_NO_PAD.encode(&message));
    let percent: String = message.bytes().map(|byte| format!("%{byte:02X}")).collect();
    let twice = percent.replace('%', "%25");

    for (encoded, form) in [
        (&wrapped, &wrapped[..40]),
        (&urlsafe, &urlsafe[8..48]),
        (&percent, &percent[..60]),
        (&twice, &twice[..60]),
    ] {
        let output = redactor().redact(encoded);
        assert_hidden(&output, &[form]);
    }
}

#[test]
fn tokens_in_urls_bearer_headers_and_jwts_are_removed() {
    let input = format!(
        "GET https://hail.example/cb?state=ok&code={TOKEN}&x=1 \
         https://bob:{TOKEN}@hail.example/ sip:alice:{TOKEN}@pbx \
         jwt {JWT} Bearer {TOKEN}"
    );

    let output = redactor().redact(&input);

    assert_hidden(&output, &[TOKEN, JWT, "c2lnbmF0dXJlX3NlY3JldA"]);
    assert!(output.contains("state=ok&code="));
    assert!(output.contains("&x=1"));
}

#[test]
fn key_value_fields_hide_values_even_on_the_next_line() {
    let input = format!(
        "signin password=hunter2-secret\n\
         {{\"refresh_token\":\"{TOKEN}\"}}\n\
         client_secret:\n{TOKEN}\n\
         hail_core::auth::secrets: saved"
    );

    let output = redactor().redact(&input);

    assert_hidden(&output, &["hunter2-secret", TOKEN]);
    assert!(output.ends_with("hail_core::auth::secrets: saved"));
}

#[test]
fn quoted_values_are_hidden_up_to_their_closing_quote_across_lines() {
    let secret = format!("first\nsecond {TOKEN}");
    let debug = format!("password={secret:?} user=bob");
    let json = serde_json::json!({ "password": secret, "user": "bob" }).to_string();
    let nested = format!("{:?}", json);
    let raw = format!("password=\"{secret}\" user=bob");

    for input in [debug, json, nested, raw] {
        let output = redactor().redact(&input);
        assert_hidden(&output, &[TOKEN]);
    }
}

#[test]
fn terminal_colours_do_not_split_a_field_from_its_value() {
    let input = format!("\u{1b}[3mpassword\u{1b}[0m\u{1b}[2m=\u{1b}[0m{TOKEN} done");

    let output = redactor().redact(&input);

    assert_hidden(&output, &[TOKEN]);
}

#[test]
fn private_key_blocks_are_removed() {
    let input =
        "key\n-----BEGIN EC PRIVATE KEY-----\nMHcCAQEEIBl0\n-----END EC PRIVATE KEY-----\nafter";

    let output = redactor().redact(input);

    assert_hidden(&output, &["MHcCAQEEIBl0"]);
    assert!(output.ends_with("\nafter"));
}

#[test]
fn ordinary_sip_text_is_left_alone_and_redaction_is_stable() {
    let plain = "INVITE sip:bob@example.com SIP/2.0\r\nVia: SIP/2.0/TLS 10.0.0.5:5061;branch=z9hG4bK776asdhds\r\nCSeq: 314159 INVITE\r\n";
    assert_eq!(redactor().redact(plain), plain);

    let once = redactor().redact(&sip_message());
    assert_eq!(redactor().redact(&once), once);
}

#[test]
fn number_policy_masks_phone_numbers_only_when_asked() {
    let input = "From: \"79991234567\" <sip:+79991234567@pbx>;tag=1 tel:+1-202-555-0143 ext sip:101@pbx host sip:10.0.0.1";

    let kept = Redactor::new(NumberPolicy::Keep).redact(input);
    let masked = Redactor::new(NumberPolicy::Mask).redact(input);

    assert_eq!(kept, input);
    assert!(!masked.contains("9991234"));
    assert!(!masked.contains("202-555"));
    assert!(masked.contains("<sip:+*********67@pbx>"));
    assert!(masked.contains("sip:101@pbx"));
    assert!(masked.contains("sip:10.0.0.1"));
}

#[test]
fn a_number_with_an_escaped_hash_is_masked_like_one_without() {
    let input = "dial sip:+79991234567%23@pbx.example and sip:12#34567@pbx and sip:*72%23@pbx";
    let masked = Redactor::new(NumberPolicy::Mask).redact(input);
    assert!(
        masked.contains("sip:+*********67%23@pbx.example"),
        "{masked}"
    );
    assert!(masked.contains("sip:**#***67@pbx"), "{masked}");
    assert!(masked.contains("sip:*72%23@pbx"), "{masked}");
}

#[test]
fn sdes_attribute_hides_keys_of_any_key_method() {
    let input = format!(
        "m=audio 4000 RTP/SAVP 0\r\na=crypto:2 AES_256_CM_HMAC_SHA1_32 future:{SDES_KEY}\r\n"
    );

    let output = redactor().redact(&input);

    assert_hidden(&output, &[SDES_KEY]);
    assert!(output.starts_with("m=audio 4000 RTP/SAVP 0\r\na=crypto:"));
}

#[allow(dead_code)]
#[derive(Debug)]
struct RefreshToken(&'static str);

#[allow(dead_code)]
#[derive(Debug)]
struct Authorization(String);

#[allow(dead_code)]
#[derive(Debug)]
struct MasterKey(Vec<u8>);

#[allow(dead_code)]
#[derive(Debug)]
enum Credential {
    Bearer(&'static str),
    Basic(&'static str),
}

#[allow(dead_code)]
#[derive(Debug)]
struct Password(Option<&'static str>);

#[allow(dead_code)]
#[derive(Debug)]
struct Token {
    value: &'static str,
}

#[test]
fn debug_pairs_and_newtype_wrappers_hide_their_values() {
    let header = vec![(
        "Authorization",
        format!("Digest username=\"alice\", {DIGEST}"),
    )];
    let form = [("grant_type", "refresh_token"), ("refresh_token", TOKEN)];
    let wrapped = Authorization(format!("Digest username=\"alice\", {DIGEST}"));
    let digest = "d41d8cd98f00b204e9800998ecf8427e";

    for (input, secret) in [
        (format!("{header:?}"), digest),
        (format!("{header:#?}"), digest),
        (format!("{:?}", format!("{header:?}")), digest),
        (format!("{form:?}"), TOKEN),
        (format!("{form:#?}"), TOKEN),
        (format!("{:?}", RefreshToken(TOKEN)), TOKEN),
        (format!("{:#?}", RefreshToken(TOKEN)), TOKEN),
        (format!("{wrapped:?}"), digest),
        (
            format!("{:?}", MasterKey(TOKEN.as_bytes().to_vec())),
            "114, 116, 95",
        ),
    ] {
        let output = redactor().redact(&input);
        assert_hidden(&output, &[secret]);
    }
    let output = redactor().redact(&format!("{form:?}"));
    assert!(output.starts_with("[(\"grant_type\", \"refresh_token\"), (\"refresh_token\", "));
}

#[test]
fn short_secret_names_match_only_as_whole_names() {
    let sdes = format!("{:?}", serde_json::json!({ "tag": 1, "key": TOKEN }));
    for input in [
        format!("key: \"{TOKEN}\""),
        format!("master_key: {TOKEN}"),
        format!("srtp_key={TOKEN}"),
        format!("SdesKey {{ tag: 1, key: \"{TOKEN}\" }}"),
        sdes,
        format!("pass={TOKEN}"),
        format!("pw={TOKEN}"),
        format!("psk={TOKEN}"),
        format!("ha1={TOKEN}"),
        format!("refresh={TOKEN}"),
        format!("salt={TOKEN}"),
        format!("auth: \"Digest {DIGEST}\""),
    ] {
        let output = redactor().redact(&input);
        assert_hidden(&output, &[TOKEN, "d41d8cd98f00b204e9800998ecf8427e"]);
    }
    let plain = "keyboard: us monkey=1 passive=true";
    assert_eq!(redactor().redact(plain), plain);
}

#[test]
fn fragments_html_urls_token_userinfo_elements_options_and_bare_digest_are_hidden() {
    for input in [
        format!("https://hail.example/cb#code={TOKEN}"),
        format!("<a href=\"https://hail.example/cb?state=ok&amp;code={TOKEN}\">"),
        format!("GET https://{TOKEN}@hail.example/v1"),
        format!("connect wss://{TOKEN}@hail.example/events"),
        format!("<password>{TOKEN}</password>"),
        format!("hail-cli --password {TOKEN} --verbose"),
        format!("header value Digest username=\"alice\", {DIGEST}"),
    ] {
        let output = redactor().redact(&input);
        assert_hidden(&output, &[TOKEN, "d41d8cd98f00b204e9800998ecf8427e"]);
    }
    let output = redactor().redact(&format!("hail-cli --password {TOKEN} --verbose"));
    assert!(output.ends_with(" --verbose"));
    let challenge =
        "WWW-Authenticate: Digest realm=\"pbx\", nonce=\"84a4cc6f\", qop=\"auth\" <b>bold</b>";
    assert_eq!(redactor().redact(challenge), challenge);
}

#[test]
fn one_call_reaches_a_fixed_point() {
    for input in [
        "sip:token::@password=",
        "https://token::pre-----BEGIN PRIVATE KEY-----x-----END PRIVATE KEY-----post@host",
    ] {
        let once = redactor().redact(input);

        assert_eq!(redactor().redact(&once), once);
    }
}

#[test]
fn authorization_headers_are_hidden_by_name_whatever_the_scheme() {
    let negotiate = "YIIBhwYGKwYBBQUCoIIBezCCAXeg";
    let ntlm = "TlRMTVNTUAABAAAAB4IIogAAAAAAAAAAAAAAAAAAAAAKAGFKAAAADw";
    let opaque = "opaque-session-value-1234567890";
    let raw = format!(
        "Authorization: Negotiate {negotiate}\r\n\
         Proxy-Authorization: NTLM {ntlm}\r\n\
         authorization: {opaque}\r\n"
    );
    let json = serde_json::json!({
        "Authorization": format!("Negotiate {negotiate}"),
        "Proxy-Authorization": format!("NTLM {ntlm}"),
        "authorization": opaque,
    })
    .to_string();

    for input in [raw.clone(), format!("{raw:?}"), json] {
        let output = redactor().redact(&input);
        assert_hidden(&output, &[negotiate, ntlm, opaque]);
    }
}

#[test]
fn digest_words_without_a_response_are_scanned_in_linear_time() {
    let input = "Digest a=1, ".repeat(64 * 1024 / 12);
    let started = Instant::now();

    let output = redactor().redact(&input);

    let elapsed = started.elapsed();
    assert_eq!(output, input);
    assert!(elapsed < Duration::from_secs(3), "took {elapsed:?}");
}

#[test]
fn scheme_calls_nested_wrappers_secret_types_and_ftp_userinfo_are_hidden() {
    for input in [
        format!("{:?}", Credential::Bearer(TOKEN)),
        format!("{:?}", Credential::Basic(TOKEN)),
        format!("{:?}", Password(Some(TOKEN))),
        format!("{:?}", Token { value: TOKEN }),
        format!("{:#?}", Token { value: TOKEN }),
        format!("fetch ftp://{TOKEN}@files.hail.example/a.txt"),
        format!("<a href=\"https://hail.example/cb?x=1&amp;amp;sig={TOKEN}\">"),
    ] {
        let output = redactor().redact(&input);
        assert_hidden(&output, &[TOKEN]);
    }
}
