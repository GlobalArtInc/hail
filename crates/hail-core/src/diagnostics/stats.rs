#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaPath {
    Direct,
    Relayed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignallingSecurity {
    Tls,
    Unencrypted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaEncryption {
    None,
    SdesSrtp,
    DtlsSrtp,
}

#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct CallStats {
    pub codec: Option<String>,
    pub packets_sent: Option<u64>,
    pub packets_received: Option<u64>,
    pub packets_lost: Option<u64>,
    pub loss_percent: Option<f32>,
    pub jitter_ms: Option<f32>,
    pub round_trip_ms: Option<f32>,
    pub estimated_mos: Option<f32>,
    pub media_path: Option<MediaPath>,
    pub signalling: Option<SignallingSecurity>,
    pub media_encryption: Option<MediaEncryption>,
}

impl CallStats {
    pub fn not_reported() -> CallStats {
        CallStats::default()
    }

    pub fn is_reported(&self) -> bool {
        *self != CallStats::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_without_statistics_reports_nothing() {
        let stats = CallStats::not_reported();

        assert!(!stats.is_reported());
        assert_eq!(stats.codec, None);
        assert_eq!(stats.jitter_ms, None);
    }
}
