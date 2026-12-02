use std::net::SocketAddr;

#[derive(Debug, Clone)]
pub(crate) struct Message {
    pub(crate) text: String,
    pub(crate) source: SocketAddr,
}

impl Message {
    pub(crate) fn first_line(&self) -> &str {
        self.text.lines().next().unwrap_or_default()
    }

    fn head(&self) -> &str {
        self.text
            .split_once("\r\n\r\n")
            .map_or(self.text.as_str(), |(head, _)| head)
    }

    pub(crate) fn method(&self) -> Option<&str> {
        let line = self.first_line();
        if line.starts_with("SIP/2.0 ") {
            return None;
        }
        line.split(' ').next()
    }

    pub(crate) fn is(&self, method: &str) -> bool {
        self.method() == Some(method)
    }

    pub(crate) fn status(&self) -> Option<u16> {
        self.first_line()
            .strip_prefix("SIP/2.0 ")?
            .get(..3)?
            .parse()
            .ok()
    }

    pub(crate) fn answers(&self, method: &str) -> bool {
        self.status().is_some()
            && self
                .header("CSeq")
                .is_some_and(|cseq| cseq.ends_with(method))
    }

    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers(name).into_iter().next()
    }

    pub(crate) fn headers(&self, name: &str) -> Vec<&str> {
        self.head()
            .lines()
            .skip(1)
            .filter_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.trim()
                    .eq_ignore_ascii_case(name)
                    .then_some(value.trim())
            })
            .collect()
    }

    pub(crate) fn body(&self) -> &str {
        self.text
            .split_once("\r\n\r\n")
            .map_or("", |(_, body)| body)
    }
}

pub(crate) fn telephone_event(packet: &[u8]) -> Option<u8> {
    let first = *packet.first()?;
    if packet.get(1)? & 0x7f != 101 {
        return None;
    }
    let mut offset = 12 + 4 * usize::from(first & 0x0f);
    if first & 0x10 != 0 {
        let words = u16::from_be_bytes([*packet.get(offset + 2)?, *packet.get(offset + 3)?]);
        offset += 4 + 4 * usize::from(words);
    }
    packet.get(offset).copied()
}
