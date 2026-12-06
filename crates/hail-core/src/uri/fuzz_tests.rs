use crate::uri::{MAX_URI_LEN, parse};

const FRAGMENTS: &[&str] = &[
    "sip:",
    "sips:",
    "tel:",
    "callto:",
    "SIP:",
    "TeL:",
    "@",
    ":",
    ";",
    "?",
    "=",
    "&",
    "%",
    "%0d",
    "%0A",
    "%00",
    "%23",
    "%20",
    "%41",
    "%3b",
    "%40",
    "%zz",
    "%c3",
    "[",
    "]",
    "::1",
    "2001:db8::",
    "+",
    "-",
    ".",
    "(",
    ")",
    "#",
    "*",
    "/",
    "1",
    "5",
    "0",
    "65535",
    "65536",
    "192.0.2.1",
    "a",
    "Z",
    "alice",
    "example.com",
    "xn--",
    "transport=tcp",
    "transport=udp",
    "user=phone",
    "maddr=x",
    "ext=1",
    "isub=a",
    "phone-context=",
    "replaces=",
    "route=",
    "\0",
    "\r\n",
    " ",
    "\t",
    "é",
    "\u{202e}",
    "\u{7f}",
];

const SEEDS: &[&str] = &[
    "tel:+1-555-123-4567;ext=12",
    "tel:7042;phone-context=example.com",
    "sip:alice@example.com:5060;transport=tcp",
    "sips:bob@[2001:db8::1]:5061",
    "callto:sip:alice@example.com",
    "callto:+15551234567",
];

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(bound).unwrap()).unwrap()
    }
}

fn assembled(rng: &mut XorShift) -> String {
    let count = rng.below(48);
    let mut out = String::new();
    for _ in 0..count {
        out.push_str(FRAGMENTS[rng.below(FRAGMENTS.len())]);
    }
    if rng.below(16) == 0 {
        out = out.repeat(1 + rng.below(40));
    }
    out
}

fn mutated(rng: &mut XorShift) -> String {
    let mut bytes = SEEDS[rng.below(SEEDS.len())].as_bytes().to_vec();
    for _ in 0..1 + rng.below(4) {
        let at = rng.below(bytes.len() + 1);
        let byte = u8::try_from(rng.below(256)).unwrap();
        match rng.below(3) {
            0 => bytes.insert(at, byte),
            1 if at < bytes.len() => bytes[at] = byte,
            _ if at < bytes.len() => {
                bytes.remove(at);
            }
            _ => bytes.push(byte),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn check(input: &str) -> bool {
    let Ok(target) = parse(input) else {
        return false;
    };
    let uri = target.to_uri();
    assert!(uri.len() <= MAX_URI_LEN, "{input:?}");
    assert!(!uri.contains('?'), "{input:?} kept headers in {uri}");
    assert!(
        target.display().bytes().all(|byte| byte.is_ascii_graphic()),
        "{input:?}"
    );
    assert_eq!(parse(&uri), Ok(target.clone()), "{input:?} -> {uri}");
    true
}

#[test]
fn random_links_never_panic_and_normalise_idempotently() {
    let mut rng = XorShift(0x9e37_79b9_7f4a_7c15);
    let mut accepted = 0;
    for round in 0..60_000 {
        let input = if round % 2 == 0 {
            assembled(&mut rng)
        } else {
            mutated(&mut rng)
        };
        accepted += usize::from(check(&input));
    }
    assert!(accepted > 1_000, "only {accepted} inputs were accepted");
}
