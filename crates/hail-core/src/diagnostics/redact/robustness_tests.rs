use std::time::{Duration, Instant};

use super::{NumberPolicy, REDACTED, Redactor};

const LINEAR_INPUT_BYTES: usize = 64 * 1024;
const LINEAR_BUDGET: Duration = Duration::from_secs(3);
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
        let input = unit.repeat(LINEAR_INPUT_BYTES / unit.len());
        let started = Instant::now();

        let output = redactor(NumberPolicy::Mask).redact(&input);

        let elapsed = started.elapsed();
        assert!(elapsed < LINEAR_BUDGET, "{unit:?} took {elapsed:?}");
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
