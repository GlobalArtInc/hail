use crate::message::Outgoing;
use crate::model::MAX_RESPONSE_BYTES;

const HEAD_END: &[u8] = b"\r\n\r\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Invalid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Response {
    status: u16,
    branch: Option<String>,
    call_id: String,
    cseq: (u32, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Matched {
    Final(u16),
    Provisional,
    Earlier,
    Foreign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Frame {
    Incomplete,
    Complete { start: usize, end: usize },
    Invalid,
}

struct Head {
    response: Response,
    content_length: Option<usize>,
}

fn status(line: &str) -> Result<u16, Invalid> {
    let rest = line.strip_prefix("SIP/2.0 ").ok_or(Invalid)?;
    let (code, reason) = rest.split_at_checked(3).ok_or(Invalid)?;
    if !code.bytes().all(|byte| byte.is_ascii_digit())
        || !(reason.is_empty() || reason.starts_with(' '))
    {
        return Err(Invalid);
    }
    let code: u16 = code.parse().map_err(|_| Invalid)?;
    if (100..=699).contains(&code) {
        Ok(code)
    } else {
        Err(Invalid)
    }
}

fn header_lines(text: &str) -> Result<Vec<(String, String)>, Invalid> {
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in text.split("\r\n") {
        if line.starts_with([' ', '\t']) {
            let (_, value) = headers.last_mut().ok_or(Invalid)?;
            value.push(' ');
            value.push_str(line.trim());
            continue;
        }
        let (name, value) = line.split_once(':').ok_or(Invalid)?;
        let name = name.trim_end_matches([' ', '\t']);
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-.!%*_+`'~".contains(&byte))
        {
            return Err(Invalid);
        }
        headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
    }
    Ok(headers)
}

fn single<'a>(headers: &'a [(String, String)], names: &[&str]) -> Result<Option<&'a str>, Invalid> {
    let mut found = headers
        .iter()
        .filter(|(name, _)| names.contains(&name.as_str()))
        .map(|(_, value)| value.as_str());
    let first = found.next();
    if found.next().is_some() {
        return Err(Invalid);
    }
    Ok(first)
}

fn branch(via: &str) -> Option<String> {
    let top = via.split(',').next()?;
    top.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("branch")
            .then(|| value.trim().to_owned())
    })
}

fn cseq(value: &str) -> Result<(u32, String), Invalid> {
    let mut parts = value.split_whitespace();
    let number = parts.next().ok_or(Invalid)?.parse().map_err(|_| Invalid)?;
    let method = parts.next().ok_or(Invalid)?.to_owned();
    if parts.next().is_some() {
        return Err(Invalid);
    }
    Ok((number, method))
}

fn head(bytes: &[u8]) -> Result<Head, Invalid> {
    let text = std::str::from_utf8(bytes).map_err(|_| Invalid)?;
    let (first, rest) = text.split_once("\r\n").ok_or(Invalid)?;
    let status = status(first)?;
    let headers = header_lines(rest)?;
    let via = headers
        .iter()
        .find(|(name, _)| name == "via" || name == "v")
        .map(|(_, value)| value.as_str())
        .ok_or(Invalid)?;
    let call_id = single(&headers, &["call-id", "i"])?.ok_or(Invalid)?;
    let cseq = cseq(single(&headers, &["cseq"])?.ok_or(Invalid)?)?;
    let content_length = single(&headers, &["content-length", "l"])?
        .map(|value| value.parse::<usize>().map_err(|_| Invalid))
        .transpose()?;
    Ok(Head {
        response: Response {
            status,
            branch: branch(via),
            call_id: call_id.to_owned(),
            cseq,
        },
        content_length,
    })
}

fn head_end(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(HEAD_END.len())
        .position(|window| window == HEAD_END)
}

pub(crate) fn datagram(bytes: &[u8]) -> Result<Response, Invalid> {
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(Invalid);
    }
    let end = head_end(bytes).ok_or(Invalid)?;
    let parsed = head(&bytes[..end])?;
    let body = bytes.len() - end - HEAD_END.len();
    if parsed.content_length.is_some_and(|length| length > body) {
        return Err(Invalid);
    }
    Ok(parsed.response)
}

pub(crate) fn frame(buffer: &[u8]) -> Frame {
    let start = buffer
        .iter()
        .position(|byte| *byte != b'\r' && *byte != b'\n')
        .unwrap_or(buffer.len());
    let message = &buffer[start..];
    let Some(end) = head_end(message) else {
        return if message.len() > MAX_RESPONSE_BYTES {
            Frame::Invalid
        } else {
            Frame::Incomplete
        };
    };
    let Ok(parsed) = head(&message[..end]) else {
        return Frame::Invalid;
    };
    let Some(length) = parsed.content_length else {
        return Frame::Invalid;
    };
    let Some(total) = (end + HEAD_END.len())
        .checked_add(length)
        .filter(|total| *total <= MAX_RESPONSE_BYTES)
    else {
        return Frame::Invalid;
    };
    if message.len() < total {
        Frame::Incomplete
    } else {
        Frame::Complete {
            start,
            end: start + total,
        }
    }
}

pub(crate) fn framed(message: &[u8]) -> Result<Response, Invalid> {
    let end = head_end(message).ok_or(Invalid)?;
    head(&message[..end]).map(|parsed| parsed.response)
}

pub(crate) fn matched(response: &Response, sent: &Outgoing, earlier: Option<&str>) -> Matched {
    if response.call_id == sent.call_id {
        let same = response.branch.as_deref() == Some(sent.branch.as_str())
            && response.cseq.0 == 1
            && response.cseq.1 == sent.method.name();
        return match (same, response.status) {
            (false, _) => Matched::Foreign,
            (true, 100..=199) => Matched::Provisional,
            (true, status) => Matched::Final(status),
        };
    }
    if earlier == Some(response.call_id.as_str()) {
        Matched::Earlier
    } else {
        Matched::Foreign
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Method;

    fn reply(sent: &Outgoing, status_line: &str, extra: &str) -> Vec<u8> {
        format!(
            "{status_line}\r\nv: SIP/2.0/UDP 192.0.2.1:5060;branch={};received=198.51.100.1, SIP/2.0/UDP x;branch=other\r\n\
             i: {}\r\nCSeq: 1 {}\r\nX-Folded: a\r\n b\r\n{extra}l: 0\r\n\r\n",
            sent.branch,
            sent.call_id,
            sent.method.name()
        )
        .into_bytes()
    }

    #[test]
    fn answers_match_only_their_own_transaction() {
        let sent = Outgoing::new(Method::Register).unwrap();
        let ok = datagram(&reply(&sent, "SIP/2.0 401 Unauthorized", "")).unwrap();
        assert_eq!(matched(&ok, &sent, None), Matched::Final(401));
        let trying = datagram(&reply(&sent, "SIP/2.0 100 Trying", "")).unwrap();
        assert_eq!(matched(&trying, &sent, None), Matched::Provisional);
        let other = Outgoing::new(Method::Register).unwrap();
        assert_eq!(matched(&ok, &other, None), Matched::Foreign);
        assert_eq!(
            matched(&ok, &other, Some(sent.call_id.as_str())),
            Matched::Earlier
        );
        let options = Outgoing {
            method: Method::Options,
            ..sent.clone()
        };
        assert_eq!(matched(&ok, &options, None), Matched::Foreign);
    }

    #[test]
    fn malformed_truncated_and_oversized_answers_are_invalid() {
        let sent = Outgoing::new(Method::Options).unwrap();
        for status_line in [
            "SIP/2.0 99 Low",
            "SIP/2.0 700 High",
            "SIP/2.0 2000 Long",
            "SIP/2.0 20x Bad",
            "HTTP/1.1 200 OK",
            "OPTIONS sip:x SIP/2.0",
        ] {
            assert_eq!(
                datagram(&reply(&sent, status_line, "")),
                Err(Invalid),
                "{status_line}"
            );
        }
        let doubled = reply(
            &sent,
            "SIP/2.0 200 OK",
            &format!("Call-ID: {}\r\n", sent.call_id),
        );
        assert_eq!(datagram(&doubled), Err(Invalid));
        let whole = reply(&sent, "SIP/2.0 200 OK", "");
        assert_eq!(datagram(&whole[..whole.len() - 2]), Err(Invalid));
        let short_body = reply(&sent, "SIP/2.0 200 OK", "").replace_last("l: 0", "l: 9");
        assert_eq!(datagram(&short_body), Err(Invalid));
        let giant = reply(
            &sent,
            "SIP/2.0 200 OK",
            &format!("X-Pad: {}\r\n", "a".repeat(9000)),
        );
        assert_eq!(datagram(&giant), Err(Invalid));
        assert_eq!(frame(&giant), Frame::Invalid);
    }

    #[test]
    fn stream_frames_skip_keepalives_and_wait_for_the_body() {
        let sent = Outgoing::new(Method::Options).unwrap();
        let mut bytes = b"\r\n\r\n".to_vec();
        let message = reply(&sent, "SIP/2.0 200 OK", "").replace_last("l: 0", "l: 4");
        bytes.extend_from_slice(&message);
        assert_eq!(frame(&bytes), Frame::Incomplete);
        bytes.extend_from_slice(b"v=0\nnext");
        let Frame::Complete { start, end } = frame(&bytes) else {
            panic!("a complete frame")
        };
        assert_eq!(start, 4);
        assert_eq!(&bytes[end..], b"next");
        let response = framed(&bytes[start..end]).unwrap();
        assert_eq!(matched(&response, &sent, None), Matched::Final(200));
        let unframed = reply(&sent, "SIP/2.0 200 OK", "").replace_last("l: 0\r\n", "");
        assert_eq!(frame(&unframed), Frame::Invalid);
    }

    #[test]
    fn a_hostile_content_length_is_invalid_without_overflow() {
        let sent = Outgoing::new(Method::Options).unwrap();
        let whole = reply(&sent, "SIP/2.0 200 OK", "");
        let sized = |length: usize| whole.replace_last("l: 0", &format!("l: {length}"));
        let hostile = sized(usize::MAX);
        assert_eq!(frame(&hostile), Frame::Invalid);
        assert_eq!(datagram(&hostile), Err(Invalid));
        let limit = MAX_RESPONSE_BYTES - sized(1000).len();
        assert_eq!(sized(limit).len() + limit, MAX_RESPONSE_BYTES);
        assert_eq!(frame(&sized(limit)), Frame::Incomplete);
        assert_eq!(frame(&sized(limit + 1)), Frame::Invalid);
    }

    trait ReplaceLast {
        fn replace_last(&self, from: &str, to: &str) -> Vec<u8>;
    }

    impl ReplaceLast for Vec<u8> {
        fn replace_last(&self, from: &str, to: &str) -> Vec<u8> {
            let text = String::from_utf8(self.clone()).unwrap();
            let at = text.rfind(from).unwrap();
            format!("{}{to}{}", &text[..at], &text[at + from.len()..]).into_bytes()
        }
    }
}
