use crate::uri::escape::{self, ESCAPE_LEN};
use crate::uri::host::{self, HostPort};
use crate::uri::{Destination, DialTarget, UriError};

const USER_MARKS: &[u8] = b"-_.!~*'()&=+$,";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transport {
    Udp,
    Tcp,
    Tls,
}

impl Transport {
    fn of(value: &str) -> Option<Transport> {
        [
            ("udp", Transport::Udp),
            ("tcp", Transport::Tcp),
            ("tls", Transport::Tls),
        ]
        .into_iter()
        .find(|(name, _)| value.eq_ignore_ascii_case(name))
        .map(|(_, transport)| transport)
    }

    fn name(self) -> &'static str {
        match self {
            Transport::Udp => "udp",
            Transport::Tcp => "tcp",
            Transport::Tls => "tls",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UserKind {
    Phone,
    Ip,
}

impl UserKind {
    fn of(value: &str) -> Option<UserKind> {
        if value.eq_ignore_ascii_case("phone") {
            Some(UserKind::Phone)
        } else if value.eq_ignore_ascii_case("ip") {
            Some(UserKind::Ip)
        } else {
            None
        }
    }

    fn name(self) -> &'static str {
        match self {
            UserKind::Phone => "phone",
            UserKind::Ip => "ip",
        }
    }
}

#[derive(Debug, Default)]
struct Params {
    transport: Option<Transport>,
    user: Option<UserKind>,
}

pub(super) fn parse(rest: &str, secure: bool) -> Result<DialTarget, UriError> {
    if rest.contains('?') {
        return Err(UriError::HeadersNotAllowed);
    }
    if rest
        .split_once('@')
        .is_some_and(|(before, _)| before.contains(':'))
    {
        return Err(UriError::PasswordNotAllowed);
    }
    let mut sections = rest.split(';');
    let address = sections.next().unwrap_or_default();
    let (user, hostport) = match address.split_once('@') {
        Some((user, hostport)) => (Some(canonical_user(user)?), hostport),
        None => (None, address),
    };
    let hostport = host::parse_hostport(hostport)?;
    let params = parse_params(sections, secure)?;
    let display = render_address(user.as_deref(), &hostport);
    let mut uri = String::from(if secure { "sips:" } else { "sip:" });
    uri.push_str(&display);
    if let Some(transport) = params.transport {
        uri.push_str(";transport=");
        uri.push_str(transport.name());
    }
    if let Some(kind) = params.user {
        uri.push_str(";user=");
        uri.push_str(kind.name());
    }
    Ok(DialTarget {
        destination: Destination::Sip(uri),
        display,
    })
}

fn render_address(user: Option<&str>, hostport: &HostPort) -> String {
    let mut out = String::new();
    if let Some(user) = user {
        out.push_str(user);
        out.push('@');
    }
    hostport.render(&mut out);
    out
}

fn is_user_raw(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || USER_MARKS.contains(&byte)
}

fn canonical_user(user: &str) -> Result<String, UriError> {
    if user.is_empty() {
        return Err(UriError::InvalidUser);
    }
    let bytes = user.as_bytes();
    let mut out = String::with_capacity(user.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let (value, width) = if byte == b'%' {
            (escape::decode(bytes, at)?, ESCAPE_LEN)
        } else if is_user_raw(byte) {
            (byte, 1)
        } else {
            return Err(UriError::InvalidUser);
        };
        if !value.is_ascii_graphic() {
            return Err(UriError::InvalidUser);
        }
        if is_user_raw(value) {
            out.push(char::from(value));
        } else {
            escape::push_escaped(&mut out, value);
        }
        at += width;
    }
    Ok(out)
}

fn parse_params<'a>(
    sections: impl Iterator<Item = &'a str>,
    secure: bool,
) -> Result<Params, UriError> {
    let mut params = Params::default();
    for section in sections {
        let (name, value) = section.split_once('=').ok_or(UriError::InvalidParameter)?;
        if name.eq_ignore_ascii_case("transport") {
            let transport = Transport::of(value).ok_or(UriError::InvalidParameter)?;
            if params.transport.is_some() || (secure && transport == Transport::Udp) {
                return Err(UriError::InvalidParameter);
            }
            params.transport = Some(transport);
        } else if name.eq_ignore_ascii_case("user") {
            let kind = UserKind::of(value).ok_or(UriError::InvalidParameter)?;
            if params.user.replace(kind).is_some() {
                return Err(UriError::InvalidParameter);
            }
        } else {
            return Err(UriError::UnsupportedParameter);
        }
    }
    Ok(params)
}
