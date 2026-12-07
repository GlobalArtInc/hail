use hail_core::diagnostics::{
    BundleSummary, CallStats, MediaEncryption, MediaPath, SignallingSecurity,
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaPathWire {
    Direct,
    Relayed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignallingWire {
    Tls,
    Unencrypted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaEncryptionWire {
    None,
    SdesSrtp,
    DtlsSrtp,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallStatsWire {
    pub codec: Option<String>,
    pub packets_sent: Option<u64>,
    pub packets_received: Option<u64>,
    pub packets_lost: Option<u64>,
    pub loss_percent: Option<f32>,
    pub jitter_ms: Option<f32>,
    pub round_trip_ms: Option<f32>,
    pub estimated_mos: Option<f32>,
    pub media_path: Option<MediaPathWire>,
    pub signalling: Option<SignallingWire>,
    pub media_encryption: Option<MediaEncryptionWire>,
    pub local_address: Option<String>,
    pub remote_address: Option<String>,
}

impl From<&CallStats> for CallStatsWire {
    fn from(stats: &CallStats) -> CallStatsWire {
        CallStatsWire {
            codec: stats.codec.clone(),
            packets_sent: stats.packets_sent,
            packets_received: stats.packets_received,
            packets_lost: stats.packets_lost,
            loss_percent: stats.loss_percent,
            jitter_ms: stats.jitter_ms,
            round_trip_ms: stats.round_trip_ms,
            estimated_mos: stats.estimated_mos,
            media_path: stats.media_path.map(|path| match path {
                MediaPath::Direct => MediaPathWire::Direct,
                MediaPath::Relayed => MediaPathWire::Relayed,
            }),
            signalling: stats.signalling.map(|security| match security {
                SignallingSecurity::Tls => SignallingWire::Tls,
                SignallingSecurity::Unencrypted => SignallingWire::Unencrypted,
            }),
            media_encryption: stats.media_encryption.map(|encryption| match encryption {
                MediaEncryption::None => MediaEncryptionWire::None,
                MediaEncryption::SdesSrtp => MediaEncryptionWire::SdesSrtp,
                MediaEncryption::DtlsSrtp => MediaEncryptionWire::DtlsSrtp,
            }),
            local_address: None,
            remote_address: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportWire {
    pub file_name: String,
    pub bytes: u64,
    pub logs_truncated: bool,
}

impl ExportWire {
    pub fn from_summary(summary: &BundleSummary) -> Option<ExportWire> {
        let file_name = summary.path.file_name()?;
        Some(ExportWire {
            file_name: file_name.to_string_lossy().into_owned(),
            bytes: summary.bytes,
            logs_truncated: summary.logs_truncated,
        })
    }
}
