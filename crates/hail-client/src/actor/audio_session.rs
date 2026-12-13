use serde_json::Value;

use super::call_engine::engine_error;
use super::{Actor, Reply, Work};
use crate::error::ErrorCode;
use crate::request::AudioSession;

impl Actor {
    pub(super) fn audio_session(&mut self, args: &AudioSession, reply: Reply) {
        if self.engine_failed {
            self.answer(reply, Err(ErrorCode::Unavailable));
            return;
        }
        let applied = self.port.audio_session(args.active);
        let handle = self.work.spawn(async move {
            Work::Answer(
                applied
                    .await
                    .map(|()| Value::Null)
                    .map_err(|error| engine_error(&error)),
            )
        });
        self.pending.insert(handle.id(), reply);
    }
}
