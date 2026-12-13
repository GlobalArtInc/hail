use std::sync::Arc;
use std::time::Duration;

use hail_sip::EngineError;
use serde_json::Value;

use super::call_engine::engine_error;
use super::{Actor, Reply, Work};
use crate::engine::{PortFuture, SipPort};
use crate::error::ErrorCode;
use crate::request::AudioSession;

const SESSION_ATTEMPTS: u32 = 5;
const SESSION_RETRY: Duration = Duration::from_millis(250);

impl Actor {
    pub(super) fn audio_session(&mut self, args: &AudioSession, reply: Reply) {
        let active = args.active;
        let first = self.port.audio_session(active);
        let port = Arc::clone(&self.port);
        let handle = self
            .work
            .spawn(async move { Work::Answer(applied(first, port.as_ref(), active).await) });
        self.pending.insert(handle.id(), reply);
    }
}

async fn applied(
    first: PortFuture<'static, ()>,
    port: &dyn SipPort,
    active: bool,
) -> Result<Value, ErrorCode> {
    let mut outcome = first.await;
    for _ in 1..SESSION_ATTEMPTS {
        if !matches!(outcome, Err(EngineError::Busy)) {
            break;
        }
        tokio::time::sleep(SESSION_RETRY).await;
        outcome = port.audio_session(active).await;
    }
    match outcome {
        Ok(()) => Ok(Value::Null),
        Err(EngineError::Stopped) => {
            tracing::debug!(
                active,
                "no SIP engine runs to take the audio session change"
            );
            Ok(Value::Null)
        }
        Err(error) => {
            tracing::warn!(%error, active, "the SIP engine did not take the audio session change");
            Err(engine_error(&error))
        }
    }
}
