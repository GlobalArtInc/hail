use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::{HeaderValue, StatusCode};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use super::DiscoveryState;
use super::document::{BuildError, build_document};

pub const DOCUMENT_TTL: Duration = Duration::from_secs(3);
pub const FAILURE_TTL: Duration = Duration::from_secs(1);
pub const SOURCE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscoveryTiming {
    pub ttl: Duration,
    pub failure_ttl: Duration,
    pub source_timeout: Duration,
}

impl Default for DiscoveryTiming {
    fn default() -> DiscoveryTiming {
        DiscoveryTiming {
            ttl: DOCUMENT_TTL,
            failure_ttl: FAILURE_TTL,
            source_timeout: SOURCE_TIMEOUT,
        }
    }
}

pub struct Rendered {
    pub body: Vec<u8>,
    pub etag_text: String,
    pub etag: HeaderValue,
}

pub type Outcome = Result<Arc<Rendered>, StatusCode>;

struct Entry {
    built_at: Instant,
    valid_for: Duration,
    outcome: Outcome,
}

#[derive(Default)]
pub struct DocumentCache {
    slot: Mutex<Option<Entry>>,
}

fn etag_for(body: &[u8]) -> String {
    let digest = Sha256::digest(body);
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("\"{hex}\"")
}

async fn render(state: &DiscoveryState) -> Outcome {
    let document = match build_document(state).await {
        Ok(document) => document,
        Err(error) => {
            tracing::error!(%error, "cannot build the discovery document");
            return Err(match error {
                BuildError::Source(_) | BuildError::SourceTimeout(_) => {
                    StatusCode::SERVICE_UNAVAILABLE
                }
                BuildError::Endpoint(_) | BuildError::Invalid(_) => {
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            });
        }
    };
    let body = serde_json::to_vec(&document).map_err(|error| {
        tracing::error!(%error, "cannot serialize the discovery document");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let etag_text = etag_for(&body);
    let etag = HeaderValue::from_str(&etag_text).map_err(|error| {
        tracing::error!(%error, "cannot encode the discovery ETag");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Arc::new(Rendered {
        body,
        etag_text,
        etag,
    }))
}

impl DocumentCache {
    pub async fn get(&self, state: &DiscoveryState) -> Outcome {
        let mut slot = self.slot.lock().await;
        if let Some(entry) = slot.as_ref()
            && entry.built_at.elapsed() < entry.valid_for
        {
            return entry.outcome.clone();
        }
        let outcome = render(state).await;
        let valid_for = match outcome {
            Ok(_) => state.timing.ttl,
            Err(_) => state.timing.failure_ttl,
        };
        *slot = Some(Entry {
            built_at: Instant::now(),
            valid_for,
            outcome: outcome.clone(),
        });
        outcome
    }
}
