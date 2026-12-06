use std::time::{Duration, Instant};

use super::{NumberPolicy, REDACTED, Redactor};

const SMALL_INPUT_BYTES: usize = 16 * 1024;
const LARGE_INPUT_BYTES: usize = 4 * SMALL_INPUT_BYTES;
const MAX_LINEAR_GROWTH: u32 = 10;
const TIMING_NOISE_FLOOR: Duration = Duration::from_millis(500);
const TIMING_ATTEMPTS: usize = 2;
const CHAINED_USERINFO_LEVELS: usize = 5;
const FUZZ_CASES: usize = 3000;
const FUZZ_PIECES: usize = 24;

const FRAGMENTS: &[&str] = &[
    "Bearer(",
    "Basic ",
    "\"",
    "\\\"",
    "'",
    "\n",
    "\\n",
    "    ",
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    "@",
    ":",
    "=",
    "&",
    "&#38;",
    "\\u0026",
    "?sig=",
    "X-Amz-Signature=",
    "https://",
    "sip:",
    "password",
    "Token",
    "Some(",
    "<token>",
    "<a:password x=\"1\">",
    "<![CDATA[",
    "]]>",
    "</password>",
    "-----BEGIN PRIVATE KEY-----",
    "-----END PRIVATE KEY-----",
    "eyJhbGciOiJFUzI1NiJ9.",
    "%26",
    "%3d",
    "ж",
    "😀",
    "\u{1b}[3m",
    "\u{1b}",
    "SEKRET9",
    "dXNlcj1ib2IgcGFzc3dvcmQ9aHVudGVy",
    "1234567",
];

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % 1_000_003).unwrap()
    }
}

fn redactor(policy: NumberPolicy) -> Redactor {
    Redactor::new(policy)
}

#[test]
fn redaction_that_does_not_settle_within_the_pass_limit_hides_the_whole_text() {
    let chained = "sip:token::@password=";
    let settled = redactor(NumberPolicy::Keep).redact(chained);
    assert_ne!(settled, REDACTED);
    assert_eq!(redactor(NumberPolicy::Keep).redact(&settled), settled);

    let cut_short = redactor(NumberPolicy::Keep).redact_within(chained, 1);
    let line = redactor(NumberPolicy::Keep).redact_within(&format!("{chained}\n"), 1);

    assert_eq!(cut_short, REDACTED);
    assert_eq!(line, format!("{REDACTED}\n"));
    assert_eq!(
        redactor(NumberPolicy::Keep).redact("plain text"),
        "plain text"
    );
}

#[test]
fn userinfo_chain_needing_six_passes_settles_instead_of_hiding_everything() {
    let mut chained = format!("sip:x:{}", ".".repeat(900));
    for _ in 1..CHAINED_USERINFO_LEVELS {
        chained = format!("sip:x:{}{chained}", ".".repeat(1000));
    }
    chained.push_str("@host");

    let settled = redactor(NumberPolicy::Keep).redact(&chained);
    let cut_short = redactor(NumberPolicy::Keep).redact_within(&chained, CHAINED_USERINFO_LEVELS);

    assert_eq!(settled, format!("sip:x:{REDACTED}@host"));
    assert_eq!(cut_short, REDACTED);
}

fn redaction_time(input: &str) -> (Duration, String) {
    let started = Instant::now();
    let output = redactor(NumberPolicy::Mask).redact(input);
    (started.elapsed(), output)
}

fn linear_output(small: &str, large: &str) -> Option<String> {
    let (small_time, _) = redaction_time(small);
    let (large_time, output) = redaction_time(large);
    (large_time < TIMING_NOISE_FLOOR || large_time < small_time * MAX_LINEAR_GROWTH)
        .then_some(output)
}

#[test]
fn new_rules_scan_repeated_partial_forms_in_linear_time() {
    for unit in [
        "Bearer( ",
        "Basic(\"",
        "https://a@b@",
        "sip:a:b@",
        "<password ",
        "<a:password>",
        "<token><![CDATA[",
        "Token { {",
        "Token { } ",
        "Password(Some(",
        "(\"password\", Some(",
        "&#38;sig=",
        "\\u0026sig=",
        "&#x0000000",
        "\\\\\\\\",
        "\\n",
        "\\r\\n",
        "\\u000a",
        "\\x0a",
        "\\t",
        "sip:a@",
    ] {
        let small = unit.repeat(SMALL_INPUT_BYTES / unit.len());
        let large = unit.repeat(LARGE_INPUT_BYTES / unit.len());

        let output = (0..TIMING_ATTEMPTS)
            .find_map(|_| linear_output(&small, &large))
            .unwrap_or_else(|| panic!("{unit:?} grows faster than linearly"));

        assert_eq!(redactor(NumberPolicy::Mask).redact(&output), output);
    }
}

#[test]
fn generated_inputs_never_panic_and_redact_to_a_fixed_point() {
    let mut random = XorShift(0x9e37_79b9_7f4a_7c15);
    for _ in 0..FUZZ_CASES {
        let pieces = 1 + random.next() % FUZZ_PIECES;
        let input: String = (0..pieces)
            .map(|_| FRAGMENTS[random.next() % FRAGMENTS.len()])
            .collect();
        let policy = if random.next().is_multiple_of(2) {
            NumberPolicy::Keep
        } else {
            NumberPolicy::Mask
        };

        let once = redactor(policy).redact(&input);

        assert_eq!(redactor(policy).redact(&once), once, "{input:?}");
    }
}
