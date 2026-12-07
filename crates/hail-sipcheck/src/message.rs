use std::net::SocketAddr;

use crate::model::ProbeTransport;
use crate::support::{RandomUnavailable, hex_token};

pub const USER_PREFIX: &str = "hail-check-";
const USER_AGENT: &str = "Hail server check";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    Options,
    Register,
}

impl Method {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Method::Options => "OPTIONS",
            Method::Register => "REGISTER",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Outgoing {
    pub method: Method,
    pub call_id: String,
    pub branch: String,
    pub tag: String,
}

impl Outgoing {
    pub(crate) fn new(method: Method) -> Result<Outgoing, RandomUnavailable> {
        Ok(Outgoing {
            method,
            call_id: format!("{}@hail-check", hex_token(16)?),
            branch: format!("z9hG4bK{}", hex_token(12)?),
            tag: hex_token(6)?,
        })
    }

    pub(crate) fn render(
        &self,
        domain: &str,
        user: &str,
        transport: ProbeTransport,
        local: SocketAddr,
    ) -> Vec<u8> {
        let name = self.method.name();
        let to = match self.method {
            Method::Options => format!("<sip:{domain}>"),
            Method::Register => format!("<sip:{user}@{domain}>"),
        };
        let mut text = format!(
            "{name} sip:{domain} SIP/2.0\r\n\
             Via: SIP/2.0/{via} {local};branch={branch};rport\r\n\
             Max-Forwards: 70\r\n\
             From: <sip:{user}@{domain}>;tag={tag}\r\n\
             To: {to}\r\n\
             Call-ID: {call_id}\r\n\
             CSeq: 1 {name}\r\n\
             Contact: <sip:{user}@{local};transport={parameter}>\r\n",
            via = transport.via_token(),
            branch = self.branch,
            tag = self.tag,
            call_id = self.call_id,
            parameter = transport.uri_parameter(),
        );
        if self.method == Method::Register {
            text.push_str("Expires: 0\r\n");
        }
        text.push_str("User-Agent: ");
        text.push_str(USER_AGENT);
        text.push_str("\r\nContent-Length: 0\r\n\r\n");
        text.into_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pair {
    pub options: Outgoing,
    pub register: Outgoing,
}

impl Pair {
    pub(crate) fn new() -> Result<Pair, RandomUnavailable> {
        Ok(Pair {
            options: Outgoing::new(Method::Options)?,
            register: Outgoing::new(Method::Register)?,
        })
    }
}

pub(crate) fn synthetic_user() -> Result<String, RandomUnavailable> {
    Ok(format!("{USER_PREFIX}{}", hex_token(4)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_register_removes_one_binding_of_the_synthetic_user() {
        let user = synthetic_user().unwrap();
        let local: SocketAddr = "[2001:db8::5]:40000".parse().unwrap();
        let register = Outgoing::new(Method::Register).unwrap();
        let text =
            String::from_utf8(register.render("pbx.example", &user, ProbeTransport::Tls, local))
                .unwrap();
        assert!(text.starts_with("REGISTER sip:pbx.example SIP/2.0\r\n"));
        assert!(text.contains(&format!(
            "Contact: <sip:{user}@[2001:db8::5]:40000;transport=tls>\r\n"
        )));
        assert!(text.contains("\r\nExpires: 0\r\n"));
        assert!(!text.contains('*'));
        assert!(text.contains("Via: SIP/2.0/TLS [2001:db8::5]:40000;branch=z9hG4bK"));
        assert!(text.ends_with("Content-Length: 0\r\n\r\n"));
        let options = Outgoing::new(Method::Options).unwrap();
        let text =
            String::from_utf8(options.render("pbx.example", &user, ProbeTransport::Udp, local))
                .unwrap();
        assert!(text.starts_with("OPTIONS sip:pbx.example SIP/2.0\r\n"));
        assert!(!text.contains("Expires"));
        assert_ne!(options.call_id, register.call_id);
    }
}
