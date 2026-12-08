use crate::event::{RegistrationFailure, TerminationReason};

const NETWORK_ERRORS: [i32; 14] = [
    libc::ECONNREFUSED,
    libc::ECONNRESET,
    libc::ECONNABORTED,
    libc::ENETUNREACH,
    libc::ENETDOWN,
    libc::EHOSTUNREACH,
    libc::EHOSTDOWN,
    libc::ENOTCONN,
    libc::EPIPE,
    libc::EADDRNOTAVAIL,
    libc::ENOENT,
    libc::EDESTADDRREQ,
    libc::EBADMSG,
    libc::EPROTONOSUPPORT,
];

const MEDIA_FAILURES: [&str; 2] = ["mediaenc failed", "rtp stream error"];

pub(crate) fn error_code(text: &str) -> Option<i32> {
    let open = text.find('[')?;
    let rest = &text[open + 1..];
    let close = rest.find(']')?;
    rest[..close].parse().ok()
}

pub(crate) fn status_code(text: &str) -> Option<u16> {
    let digits = text.get(..3)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if text.as_bytes().get(3).is_some_and(|b| *b != b' ') {
        return None;
    }
    digits
        .parse()
        .ok()
        .filter(|status| (100..=699).contains(status))
}

pub(crate) fn registration_error(code: i32, tls: bool) -> RegistrationFailure {
    registration_failure(&format!("[{code}]"), tls)
}

pub(crate) fn registration_failure(text: &str, tls: bool) -> RegistrationFailure {
    if let Some(status) = status_code(text) {
        return match status {
            401 | 403 | 407 => RegistrationFailure::AuthRejected,
            408 => RegistrationFailure::Timeout,
            _ => RegistrationFailure::Other(text.to_owned()),
        };
    }
    match error_code(text) {
        Some(code) if code == libc::EPROTO && tls => RegistrationFailure::TlsVerification,
        Some(code) if code == libc::ETIMEDOUT => RegistrationFailure::Timeout,
        Some(code) if NETWORK_ERRORS.contains(&code) => RegistrationFailure::Network,
        _ => RegistrationFailure::Other(text.to_owned()),
    }
}

pub(crate) fn termination(text: &str, status: Option<u16>) -> TerminationReason {
    let failure = |status: &u16| (300..=699).contains(status);
    let status = status
        .filter(failure)
        .or_else(|| status_code(text).filter(failure));
    if let Some(status) = status {
        return match status {
            486 | 600 => TerminationReason::Busy,
            408 | 480 | 487 => TerminationReason::NoAnswer,
            _ => TerminationReason::Rejected { status },
        };
    }
    match error_code(text) {
        Some(code) if code == libc::ECONNRESET => TerminationReason::RemoteHangup,
        Some(code)
            if code == libc::ETIMEDOUT
                || code == libc::EPROTO
                || NETWORK_ERRORS.contains(&code) =>
        {
            TerminationReason::Network
        }
        _ if text == "Local timeout" => TerminationReason::NoAnswer,
        _ if MEDIA_FAILURES.contains(&text) => TerminationReason::Failed,
        _ => TerminationReason::Other(text.to_owned()),
    }
}
