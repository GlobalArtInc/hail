#[derive(Clone, Debug)]
pub struct Message {
    pub start: String,
    pub headers: Vec<String>,
    pub sdp: Vec<String>,
}

impl Message {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find_map(|line| {
            let (found, value) = line.split_once(':')?;
            found.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    pub fn method(&self) -> Option<&str> {
        let (method, rest) = self.start.split_once(' ')?;
        (rest.ends_with("SIP/2.0") && method != "SIP/2.0").then_some(method)
    }

    pub fn status(&self) -> Option<u16> {
        self.start
            .strip_prefix("SIP/2.0 ")?
            .split(' ')
            .next()?
            .parse()
            .ok()
    }

    pub fn is_request(&self, method: &str) -> bool {
        self.method() == Some(method)
    }

    pub fn offers_audio(&self) -> bool {
        self.sdp
            .iter()
            .any(|line| line.starts_with("m=audio ") && !line.starts_with("m=audio 0 "))
    }

    pub fn crypto_lines(&self) -> usize {
        self.sdp
            .iter()
            .filter(|line| line.starts_with("a=crypto:"))
            .count()
    }

    pub fn direction(&self) -> &str {
        for line in &self.sdp {
            if let Some(direction) = line.strip_prefix("a=")
                && matches!(direction, "sendrecv" | "sendonly" | "recvonly" | "inactive")
            {
                return direction;
            }
        }
        "sendrecv"
    }

    pub fn profile(&self) -> &str {
        self.sdp
            .iter()
            .find(|line| line.starts_with("m=audio "))
            .and_then(|line| line.split(' ').nth(2))
            .unwrap_or("")
    }
}

pub fn clean(raw: &str) -> String {
    let mut text = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            text.push(c);
        }
    }
    text
}

fn without_prefix(line: &str) -> &str {
    let line = line.trim_end_matches('\r');
    if let Some(rest) = line.strip_prefix('[')
        && let Some((stamp, tail)) = rest.split_once("] ")
        && stamp.len() <= 20
        && stamp.chars().any(|c| c.is_ascii_digit())
    {
        return tail;
    }
    line
}

fn is_start(line: &str) -> bool {
    if line.starts_with("SIP/2.0 ") {
        return line
            .split(' ')
            .nth(1)
            .is_some_and(|code| code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit()));
    }
    let mut parts = line.split(' ');
    let (Some(method), Some(_), Some("SIP/2.0"), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    !method.is_empty() && method.bytes().all(|b| b.is_ascii_uppercase())
}

fn is_sdp(line: &str) -> bool {
    let bytes = line.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_lowercase() && bytes[1] == b'='
}

pub fn messages(log: &str) -> Vec<Message> {
    let mut found: Vec<Message> = Vec::new();
    let mut in_body = false;
    for raw in log.lines() {
        let line = without_prefix(raw);
        if is_start(line) {
            found.push(Message {
                start: line.to_owned(),
                headers: Vec::new(),
                sdp: Vec::new(),
            });
            in_body = false;
            continue;
        }
        let Some(current) = found.last_mut() else {
            continue;
        };
        if line.is_empty() {
            in_body = true;
        } else if !in_body && current.sdp.is_empty() && line.contains(": ") {
            current.headers.push(line.to_owned());
        } else if in_body && is_sdp(line) {
            current.sdp.push(line.to_owned());
        } else if in_body && !current.sdp.is_empty() {
            in_body = false;
        }
    }
    found
}

pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut rest = line;
        while let Some(at) = rest.find("inline:") {
            let (head, tail) = rest.split_at(at + "inline:".len());
            out.push_str(head);
            out.push_str("REDACTED");
            let end = tail
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')))
                .unwrap_or(tail.len());
            rest = &tail[end..];
        }
        out.push_str(rest);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "[Dec 12 18:49:18] <--- Received SIP request (1299 bytes) --->\n\
[Dec 12 18:49:18] INVITE sip:1003@asterisk.lab SIP/2.0\n\
[Dec 12 18:49:18] Content-Length: 100\n\
[Dec 12 18:49:18] \n\
[Dec 12 18:49:18] v=0\n\
[Dec 12 18:49:18] m=audio 10430 RTP/SAVP 0\n\
[Dec 12 18:49:18] a=sendonly\n\
[Dec 12 18:49:18] a=crypto:1 AES_CM_128_HMAC_SHA1_80 inline:AbC+/=\n\
[Dec 12 18:49:18] \n\
[Dec 12 18:49:18]     -- Executing [1003@lab:1] NoOp\n\
SIP/2.0 200 OK\n\
Content-Length: 0\n";

    #[test]
    fn a_message_keeps_its_sdp_and_ends_before_the_next_start_line() {
        let found = messages(LOG);
        assert_eq!(found.len(), 2);
        assert!(found[0].is_request("INVITE"));
        assert_eq!(found[0].direction(), "sendonly");
        assert_eq!(found[0].profile(), "RTP/SAVP");
        assert_eq!(found[0].crypto_lines(), 1);
        assert_eq!(found[1].status(), Some(200));
        assert!(!found[1].offers_audio());
    }

    #[test]
    fn redaction_removes_the_key_and_keeps_the_rest() {
        let text = redact("a=crypto:1 AES inline:AbC+/=|2^31 x\n");
        assert_eq!(text, "a=crypto:1 AES inline:REDACTED|2^31 x\n");
    }
}
