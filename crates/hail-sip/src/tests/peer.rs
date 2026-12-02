use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use super::host_ip;

const WAIT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
pub(super) struct Message {
    pub(super) text: String,
    source: SocketAddr,
}

impl Message {
    fn first_line(&self) -> &str {
        self.text.lines().next().unwrap_or_default()
    }

    fn head(&self) -> &str {
        self.text
            .split_once("\r\n\r\n")
            .map_or(self.text.as_str(), |(head, _)| head)
    }

    pub(super) fn method(&self) -> Option<&str> {
        let line = self.first_line();
        if line.starts_with("SIP/2.0 ") {
            return None;
        }
        line.split(' ').next()
    }

    pub(super) fn is(&self, method: &str) -> bool {
        self.method() == Some(method)
    }

    pub(super) fn status(&self) -> Option<u16> {
        self.first_line()
            .strip_prefix("SIP/2.0 ")?
            .get(..3)?
            .parse()
            .ok()
    }

    pub(super) fn answers(&self, method: &str) -> bool {
        self.status().is_some()
            && self
                .header("CSeq")
                .is_some_and(|cseq| cseq.ends_with(method))
    }

    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers(name).into_iter().next()
    }

    fn headers(&self, name: &str) -> Vec<&str> {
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

    pub(super) fn body(&self) -> &str {
        self.text
            .split_once("\r\n\r\n")
            .map_or("", |(_, body)| body)
    }
}

struct Dialog {
    call_id: String,
    local: String,
    remote: String,
    contact: String,
    engine: SocketAddr,
}

pub(super) struct Peer {
    socket: UdpSocket,
    pub(super) rtp: UdpSocket,
    user: String,
    tag: String,
    cseq: u32,
    version: u32,
    dialog: Option<Dialog>,
    stamps: Vec<u32>,
    pub(super) seen: Vec<Message>,
}

impl Peer {
    pub(super) fn new(user: &str) -> Peer {
        let socket = UdpSocket::bind((host_ip(), 0)).expect("peer socket");
        socket.set_read_timeout(Some(POLL)).expect("peer timeout");
        let rtp = UdpSocket::bind((host_ip(), 0)).expect("peer media socket");
        rtp.set_read_timeout(Some(POLL)).expect("media timeout");
        Peer {
            tag: format!("peer{user}"),
            user: user.to_owned(),
            socket,
            rtp,
            cseq: 0,
            version: 1,
            dialog: None,
            stamps: Vec::new(),
            seen: Vec::new(),
        }
    }

    pub(super) fn address(&self) -> SocketAddr {
        self.socket.local_addr().expect("peer address")
    }

    pub(super) fn uri(&self) -> String {
        format!("sip:{}@{}", self.user, self.address())
    }

    fn send(&self, text: &str, to: SocketAddr) {
        self.socket.send_to(text.as_bytes(), to).expect("peer send");
    }

    fn receive(&self) -> Option<Message> {
        let mut buffer = [0u8; 65_535];
        let (len, source) = self.socket.recv_from(&mut buffer).ok()?;
        Some(Message {
            text: String::from_utf8_lossy(&buffer[..len]).into_owned(),
            source,
        })
    }

    fn absorb(&mut self, message: Message) {
        if matches!(
            message.method(),
            Some("NOTIFY" | "INFO" | "BYE" | "OPTIONS")
        ) {
            self.reply(&message, 200, "OK", "", None);
        }
        self.seen.push(message);
    }

    pub(super) fn next(&mut self, wanted: impl Fn(&Message) -> bool) -> Message {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(message) = self.receive() {
                if wanted(&message) {
                    return message;
                }
                self.absorb(message);
            }
            if Instant::now() >= deadline {
                let lines: Vec<&str> = self.seen.iter().map(Message::first_line).collect();
                panic!("the peer timed out; it saw {lines:?}");
            }
        }
    }

    pub(super) fn until_seen(&mut self, wanted: impl Fn(&Message) -> bool) -> Message {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(found) = self.seen.iter().find(|message| wanted(message)) {
                return found.clone();
            }
            if let Some(message) = self.receive() {
                self.absorb(message);
            }
            if Instant::now() >= deadline {
                let lines: Vec<&str> = self.seen.iter().map(Message::first_line).collect();
                panic!("the peer timed out; it saw {lines:?}");
            }
        }
    }

    pub(super) fn quiet(&mut self, period: Duration, unwanted: impl Fn(&Message) -> bool) {
        let deadline = Instant::now() + period;
        while Instant::now() < deadline {
            if let Some(message) = self.receive() {
                assert!(!unwanted(&message), "unexpected {}", message.text);
                self.absorb(message);
            }
        }
    }

    pub(super) fn reply(
        &self,
        request: &Message,
        status: u16,
        reason: &str,
        extra: &str,
        body: Option<(&str, &str)>,
    ) {
        let mut to = request.header("To").unwrap_or_default().to_owned();
        if !to.contains(";tag=") {
            to.push_str(&format!(";tag={}", self.tag));
        }
        let vias: String = request
            .headers("Via")
            .iter()
            .map(|via| format!("Via: {via}\r\n"))
            .collect();
        let (content_type, body) = body.map_or((String::new(), ""), |(kind, body)| {
            (format!("Content-Type: {kind}\r\n"), body)
        });
        let text = format!(
            "SIP/2.0 {status} {reason}\r\n{vias}From: {}\r\nTo: {to}\r\nCall-ID: {}\r\nCSeq: {}\r\nContact: <{}>\r\n{extra}{content_type}Content-Length: {}\r\n\r\n{body}",
            request.header("From").unwrap_or_default(),
            request.header("Call-ID").unwrap_or_default(),
            request.header("CSeq").unwrap_or_default(),
            self.uri(),
            body.len()
        );
        self.send(&text, request.source);
    }

    pub(super) fn answer(&mut self, invite: &Message, direction: &str, events: bool) {
        if self.dialog.is_none() {
            let contact = invite.header("Contact").unwrap_or_default();
            let contact = contact
                .split_once('<')
                .and_then(|(_, rest)| rest.split_once('>'))
                .map_or(contact, |(uri, _)| uri);
            self.dialog = Some(Dialog {
                call_id: invite.header("Call-ID").unwrap_or_default().to_owned(),
                local: format!(
                    "{};tag={}",
                    invite.header("To").unwrap_or_default(),
                    self.tag
                ),
                remote: invite.header("From").unwrap_or_default().to_owned(),
                contact: contact.to_owned(),
                engine: invite.source,
            });
        }
        let sdp = self.sdp(invite, direction, events);
        self.reply(invite, 200, "OK", "", Some(("application/sdp", &sdp)));
    }

    pub(super) fn sdp(&mut self, offer: &Message, direction: &str, events: bool) -> String {
        self.version += 1;
        let event_type = offer
            .body()
            .lines()
            .find_map(|line| {
                let (kind, codec) = line.strip_prefix("a=rtpmap:")?.split_once(' ')?;
                codec.starts_with("telephone-event/8000").then_some(kind)
            })
            .unwrap_or("101");
        let media = self.rtp.local_addr().expect("media address");
        let ip = media.ip();
        let formats = if events {
            format!("0 {event_type}")
        } else {
            "0".to_owned()
        };
        let mut sdp = format!(
            "v=0\r\no=peer 1 {} IN IP4 {ip}\r\ns=-\r\nc=IN IP4 {ip}\r\nt=0 0\r\nm=audio {} RTP/AVP {formats}\r\na=rtpmap:0 PCMU/8000\r\n",
            self.version,
            media.port()
        );
        if events {
            sdp.push_str(&format!(
                "a=rtpmap:{event_type} telephone-event/8000\r\na=fmtp:{event_type} 0-15\r\n"
            ));
        }
        sdp.push_str(&format!("a={direction}\r\n"));
        sdp
    }

    pub(super) fn request(
        &mut self,
        method: &str,
        cseq: Option<u32>,
        extra: &str,
        body: Option<(&str, &str)>,
    ) -> u32 {
        let cseq = cseq.unwrap_or_else(|| {
            self.cseq += 1;
            self.cseq
        });
        let uri = self.uri();
        let local = self.address();
        let dialog = self.dialog.as_ref().expect("an established dialog");
        let (content_type, body) = body.map_or((String::new(), ""), |(kind, body)| {
            (format!("Content-Type: {kind}\r\n"), body)
        });
        let text = format!(
            "{method} {} SIP/2.0\r\nVia: SIP/2.0/UDP {local};branch=z9hG4bK{}{method}{cseq};rport\r\nMax-Forwards: 70\r\nFrom: {}\r\nTo: {}\r\nCall-ID: {}\r\nCSeq: {cseq} {method}\r\nContact: <{uri}>\r\n{extra}{content_type}Content-Length: {}\r\n\r\n{body}",
            dialog.contact,
            self.tag,
            dialog.local,
            dialog.remote,
            dialog.call_id,
            body.len()
        );
        self.send(&text, dialog.engine);
        cseq
    }

    pub(super) fn send_outside_dialog(
        &mut self,
        method: &str,
        engine: SocketAddr,
        extra: &str,
        to_tag: bool,
    ) {
        self.cseq += 1;
        let local = self.address();
        let tag = if to_tag { ";tag=forged" } else { "" };
        let text = format!(
            "{method} sip:1001@{engine} SIP/2.0\r\nVia: SIP/2.0/UDP {local};branch=z9hG4bKout{method}{};rport\r\nMax-Forwards: 70\r\nFrom: <{}>;tag=out{}\r\nTo: <sip:1001@{engine}>{tag}\r\nCall-ID: outside-{}-{}@peer\r\nCSeq: 1 {method}\r\nContact: <{}>\r\n{extra}Content-Length: 0\r\n\r\n",
            self.cseq,
            self.uri(),
            self.tag,
            self.tag,
            self.cseq,
            self.uri()
        );
        self.send(&text, engine);
    }

    pub(super) fn engine(&self) -> SocketAddr {
        self.dialog.as_ref().expect("an established dialog").engine
    }

    pub(super) fn notify(&mut self, sipfrag: &str, terminated: bool) {
        let state = if terminated {
            "terminated;reason=noresource"
        } else {
            "active;expires=60"
        };
        self.request(
            "NOTIFY",
            None,
            &format!("Event: refer\r\nSubscription-State: {state}\r\n"),
            Some(("message/sipfrag", &format!("SIP/2.0 {sipfrag}\r\n"))),
        );
        self.next(|message| message.answers("NOTIFY"));
    }

    pub(super) fn telephone_events(&mut self, wanted: usize) -> Vec<char> {
        let deadline = Instant::now() + WAIT;
        let mut digits = Vec::new();
        let mut buffer = [0u8; 2_048];
        while digits.len() < wanted && Instant::now() < deadline {
            let Ok(len) = self.rtp.recv(&mut buffer) else {
                continue;
            };
            let Some(code) = telephone_event(&buffer[..len]) else {
                continue;
            };
            let stamp = u32::from_be_bytes([buffer[4], buffer[5], buffer[6], buffer[7]]);
            if self.stamps.contains(&stamp) {
                continue;
            }
            self.stamps.push(stamp);
            let digit = b"0123456789*#ABCD"
                .get(usize::from(code))
                .map_or('?', |digit| char::from(*digit));
            digits.push(digit);
        }
        digits
    }
}

fn telephone_event(packet: &[u8]) -> Option<u8> {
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
