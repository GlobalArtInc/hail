use std::collections::BTreeSet;

use crate::call_model::model::{Call, CallModel, Media, Phase, Transfer};

impl CallModel {
    pub fn invariant_violation(&self) -> Option<&'static str> {
        if self.calls.len() > self.config.lines() {
            return Some("more calls than lines");
        }
        let mut lines = BTreeSet::new();
        let mut engines = BTreeSet::new();
        for call in self.calls.values() {
            if call.line >= self.config.lines() || !lines.insert(call.line) {
                return Some("line index out of range or shared");
            }
            if let Some(handle) = call.engine
                && !engines.insert(handle)
            {
                return Some("engine call shared by two calls");
            }
            if let Some(reason) = self.call_violation(call) {
                return Some(reason);
            }
        }
        if self.calls.values().filter(|call| call.is_talking()).count() > 1 {
            return Some("more than one talking call");
        }
        if self
            .calls
            .values()
            .filter(|call| call.wants_audio())
            .count()
            > 1
        {
            return Some("more than one call wants audio");
        }
        None
    }

    fn call_violation(&self, call: &Call) -> Option<&'static str> {
        if call.phase != Phase::Established && call.media != Media::Live {
            return Some("media state on a call that is not established");
        }
        if call.phase != Phase::Established && call.transfer_running() {
            return Some("transfer on a call that is not established");
        }
        if call.phase == Phase::Established && call.engine.is_none() {
            return Some("established call without an engine call");
        }
        if call.engine.is_none() && call.phase == Phase::Incoming {
            return Some("incoming call without an engine call");
        }
        if let Transfer::Consulting { consult }
        | Transfer::Attended {
            consult: Some(consult),
            ..
        } = call.transfer
            && self
                .calls
                .get(&consult)
                .is_none_or(|other| other.consult_for != Some(call.id))
        {
            return Some("consultation link is not symmetric");
        }
        if let Some(original) = call.consult_for {
            let linked = self.calls.get(&original).is_some_and(|other| {
                matches!(
                    other.transfer,
                    Transfer::Consulting { consult }
                        | Transfer::Attended { consult: Some(consult), .. }
                        if consult == call.id
                )
            });
            if !linked {
                return Some("consultation link is not symmetric");
            }
        }
        None
    }
}
