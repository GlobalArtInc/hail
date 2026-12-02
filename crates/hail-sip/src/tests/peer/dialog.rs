use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use super::message::{Message, telephone_event};
use crate::tests::host_ip;

const WAIT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(100);

struct Dialog {
    call_id: String,
    local: String,
    remote: String,
    contact: String,
    engine: SocketAddr,
}

pub(crate) struct Peer {
    socket: UdpSocket,
    pub(crate) rtp: UdpSocket,
    user: String,
    tag: String,
    cseq: u32,
    version: u32,
    dialog: Option<Dialog>,
    stamps: Vec<u32>,
    pub(crate) seen: Vec<Message>,
}

impl Peer {
    pub(crate) fn new(user: &str) -> Peer {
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

    pub(crate) fn address(&self) -> SocketAddr {
        self.socket.local_addr().expect("peer address")
    }

    pub(crate) fn uri(&self) -> String {
        format!("sip:{}@{}", self.user, self.address())
    }

    fn send(&self, text: &str, to: SocketAddr) {
        self.send_raw(text.as_bytes(), to);
    }

    pub(crate) fn send_raw(&self, bytes: &[u8], to: SocketAddr) {
        self.socket.send_to(bytes, to).expect("peer send");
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

    pub(crate) fn next(&mut self, wanted: impl Fn(&Message) -> bool) -> Message {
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

    pub(crate) fn until_seen(&mut self, wanted: impl Fn(&Message) -> bool) -> Message {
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

    pub(crate) fn quiet(&mut self, period: Duration, unwanted: impl Fn(&Message) -> bool) {
        let deadline = Instant::now() + period;
        while Instant::now() < deadline {
            if let Some(message) = self.receive() {
                assert!(!unwanted(&message), "unexpected {}", message.text);
                self.absorb(message);
            }
        }
    }

    pub(crate) fn reply(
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

    pub(crate) fn answer(&mut self, invite: &Message, direction: &str, events: bool) {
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

    pub(crate) fn sdp(&mut self, offer: &Message, direction: &str, events: bool) -> String {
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

    pub(crate) fn request(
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

    pub(crate) fn send_outside_dialog(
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

    pub(crate) fn call_in(
        &mut self,
        engine: SocketAddr,
        contact: &str,
        call_id: &str,
        from: &str,
        tag: &str,
    ) -> Message {
        self.cseq += 1;
        let cseq = self.cseq;
        let local = self.address();
        let uri = self.uri();
        let media = self.rtp.local_addr().expect("media address");
        let ip = media.ip();
        let sdp = format!(
            "v=0\r\no=peer 1 1 IN IP4 {ip}\r\ns=-\r\nc=IN IP4 {ip}\r\nt=0 0\r\nm=audio {} RTP/AVP 0 101\r\na=rtpmap:0 PCMU/8000\r\na=rtpmap:101 telephone-event/8000\r\na=fmtp:101 0-15\r\na=sendrecv\r\n",
            media.port()
        );
        let local_party = format!("<{from}>;tag={tag}");
        let text = format!(
            "INVITE {contact} SIP/2.0\r\nVia: SIP/2.0/UDP {local};branch=z9hG4bKin{}{cseq};rport\r\nMax-Forwards: 70\r\nFrom: {local_party}\r\nTo: <{contact}>\r\nCall-ID: {call_id}\r\nCSeq: {cseq} INVITE\r\nContact: <{uri}>\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{sdp}",
            self.tag,
            sdp.len()
        );
        self.send(&text, engine);
        let ringing = self.next(|message| {
            message.answers("INVITE") && message.status().is_some_and(|status| status > 100)
        });
        let target = ringing.header("Contact").unwrap_or_default();
        let target = target
            .split_once('<')
            .and_then(|(_, rest)| rest.split_once('>'))
            .map_or(target, |(uri, _)| uri);
        self.dialog = Some(Dialog {
            call_id: call_id.to_owned(),
            local: local_party,
            remote: ringing.header("To").unwrap_or_default().to_owned(),
            contact: target.to_owned(),
            engine,
        });
        ringing
    }

    pub(crate) fn engine(&self) -> SocketAddr {
        self.dialog.as_ref().expect("an established dialog").engine
    }

    pub(crate) fn notify(&mut self, sipfrag: &str, terminated: bool) {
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

    pub(crate) fn telephone_events(&mut self, wanted: usize) -> Vec<char> {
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
