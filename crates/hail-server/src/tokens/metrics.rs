use prometheus::{Encoder, IntCounter, IntCounterVec, Opts, Registry, TextEncoder};

pub const GRANT_AUTHORIZATION_CODE: &str = "authorization_code";
pub const GRANT_REFRESH_TOKEN: &str = "refresh_token";
pub const ENDPOINT_TOKEN: &str = "token";
pub const ENDPOINT_REVOKE: &str = "revoke";
pub const ENDPOINT_API: &str = "api";

pub struct TokenMetrics {
    registry: Registry,
    issued: IntCounterVec,
    reuse: IntCounterVec,
    rejected: IntCounterVec,
    revoked: IntCounter,
    key_rotations: IntCounter,
    rate_limited: IntCounter,
}

impl TokenMetrics {
    pub fn new() -> Result<TokenMetrics, prometheus::Error> {
        let registry = Registry::new();
        let issued = IntCounterVec::new(
            Opts::new(
                "hail_tokens_issued_total",
                "Token pairs issued by grant type",
            ),
            &["grant"],
        )?;
        let reuse = IntCounterVec::new(
            Opts::new(
                "hail_token_reuse_detected_total",
                "Refresh tokens or authorization codes presented again",
            ),
            &["kind"],
        )?;
        let rejected = IntCounterVec::new(
            Opts::new(
                "hail_token_rejections_total",
                "Rejected token requests by endpoint and reason",
            ),
            &["endpoint", "reason"],
        )?;
        let revoked = IntCounter::new(
            "hail_sessions_revoked_by_client_total",
            "Sessions revoked through the revocation endpoint",
        )?;
        let key_rotations = IntCounter::new(
            "hail_signing_key_rotations_total",
            "Signing keys activated, including the first one",
        )?;
        let rate_limited = IntCounter::new(
            "hail_oauth_rate_limited_total",
            "Token requests refused by the rate limit",
        )?;
        registry.register(Box::new(issued.clone()))?;
        registry.register(Box::new(reuse.clone()))?;
        registry.register(Box::new(rejected.clone()))?;
        registry.register(Box::new(revoked.clone()))?;
        registry.register(Box::new(key_rotations.clone()))?;
        registry.register(Box::new(rate_limited.clone()))?;
        Ok(TokenMetrics {
            registry,
            issued,
            reuse,
            rejected,
            revoked,
            key_rotations,
            rate_limited,
        })
    }

    pub fn issued(&self, grant: &'static str) {
        self.issued.with_label_values(&[grant]).inc();
    }

    pub fn reuse(&self, kind: &'static str) {
        self.reuse.with_label_values(&[kind]).inc();
    }

    pub fn rejected(&self, endpoint: &'static str, reason: &'static str) {
        self.rejected.with_label_values(&[endpoint, reason]).inc();
    }

    pub fn revoked(&self) {
        self.revoked.inc();
    }

    pub fn key_rotated(&self) {
        self.key_rotations.inc();
    }

    pub fn rate_limited(&self) {
        self.rate_limited.inc();
    }

    pub fn render(&self) -> Result<Vec<u8>, prometheus::Error> {
        let mut buffer = Vec::new();
        TextEncoder::new().encode(&self.registry.gather(), &mut buffer)?;
        Ok(buffer)
    }
}
