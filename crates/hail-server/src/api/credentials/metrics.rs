use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reason {
    ConsoleSession,
    RateLimited,
    InvalidRequest,
    AccountNotFound,
    ModeUnsupported,
    NoCredentials,
    AccountUnusable,
    SecretFailed,
    Unavailable,
    AuditFailed,
    Internal,
}

const REASONS: [Reason; 11] = [
    Reason::ConsoleSession,
    Reason::RateLimited,
    Reason::InvalidRequest,
    Reason::AccountNotFound,
    Reason::ModeUnsupported,
    Reason::NoCredentials,
    Reason::AccountUnusable,
    Reason::SecretFailed,
    Reason::Unavailable,
    Reason::AuditFailed,
    Reason::Internal,
];

impl Reason {
    pub(super) fn label(self) -> &'static str {
        match self {
            Reason::ConsoleSession => "console_session",
            Reason::RateLimited => "rate_limited",
            Reason::InvalidRequest => "invalid_request",
            Reason::AccountNotFound => "account_not_found",
            Reason::ModeUnsupported => "credential_mode_unsupported",
            Reason::NoCredentials => "no_credentials",
            Reason::AccountUnusable => "account_unusable",
            Reason::SecretFailed => "secret_failed",
            Reason::Unavailable => "unavailable",
            Reason::AuditFailed => "audit_failed",
            Reason::Internal => "internal",
        }
    }
}

#[derive(Debug)]
pub struct CredentialsMetrics {
    delivered: AtomicU64,
    refused: [AtomicU64; REASONS.len()],
    unaudited_denials: AtomicU64,
}

impl CredentialsMetrics {
    pub(super) fn new() -> CredentialsMetrics {
        CredentialsMetrics {
            delivered: AtomicU64::new(0),
            refused: std::array::from_fn(|_| AtomicU64::new(0)),
            unaudited_denials: AtomicU64::new(0),
        }
    }

    pub(super) fn delivered(&self) {
        self.delivered.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn refused(&self, reason: Reason) {
        self.refused[reason as usize].fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn unaudited_denial(&self) {
        self.unaudited_denials.fetch_add(1, Ordering::Relaxed);
    }

    pub fn render(&self) -> Vec<u8> {
        let mut text = String::from(
            "# HELP hail_credentials_delivered_total SIP credentials delivered to devices\n\
             # TYPE hail_credentials_delivered_total counter\n",
        );
        text.push_str(&format!(
            "hail_credentials_delivered_total {}\n",
            self.delivered.load(Ordering::Relaxed)
        ));
        text.push_str(
            "# HELP hail_credentials_refused_total Credential requests answered without credentials, by reason\n\
             # TYPE hail_credentials_refused_total counter\n",
        );
        for reason in REASONS {
            text.push_str(&format!(
                "hail_credentials_refused_total{{reason=\"{}\"}} {}\n",
                reason.label(),
                self.refused[reason as usize].load(Ordering::Relaxed)
            ));
        }
        text.push_str(
            "# HELP hail_credentials_unaudited_denials_total Refused credential requests left out of the audit log by its rate limit\n\
             # TYPE hail_credentials_unaudited_denials_total counter\n",
        );
        text.push_str(&format!(
            "hail_credentials_unaudited_denials_total {}\n",
            self.unaudited_denials.load(Ordering::Relaxed)
        ));
        text.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_list_every_reason_with_fixed_labels() {
        let metrics = CredentialsMetrics::new();
        metrics.delivered();
        metrics.delivered();
        metrics.refused(Reason::AccountNotFound);
        let text = String::from_utf8(metrics.render()).unwrap();
        assert!(
            text.contains("\nhail_credentials_delivered_total 2\n"),
            "{text}"
        );
        assert!(
            text.contains("hail_credentials_refused_total{reason=\"account_not_found\"} 1\n"),
            "{text}"
        );
        assert!(text.contains("hail_credentials_unaudited_denials_total 0\n"));
        assert_eq!(
            text.matches("hail_credentials_refused_total{").count(),
            REASONS.len()
        );
        for (index, reason) in REASONS.iter().enumerate() {
            assert_eq!(*reason as usize, index);
        }
    }
}
