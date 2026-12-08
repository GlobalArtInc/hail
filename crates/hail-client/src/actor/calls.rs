use std::collections::{BTreeMap, VecDeque};
use std::sync::Weak;
use std::time::{SystemTime, UNIX_EPOCH};

use hail_core::call_model::{
    Call, CallId, CallModel, CallRecord, Config, Direction, EngineCall, Media, Phase, Transfer,
    TransferStage,
};
use hail_core::provisioning::Provisioning;
use hail_proto::discovery::Issuer;

use super::call_failure::classify;
use crate::wire::{
    CallDirectionWire, CallFailureWire, CallMediaWire, CallPhaseWire, CallWire, TransferKindWire,
    TransferRequestWire, TransferStageWire, TransferWire,
};

const REMEMBERED_ENDS: usize = 64;

pub(super) enum Owner {
    Manual(String),
    Provisioned {
        issuer: Issuer,
        session: Weak<Provisioning>,
        account: String,
    },
    Unknown,
}

pub(super) struct CallMeta {
    pub(super) account_id: String,
    pub(super) owner: Owner,
    pub(super) started: SystemTime,
    pub(super) answered: Option<SystemTime>,
    pub(super) muted: bool,
    pub(super) mute_seq: u64,
    pub(super) mutes_in_flight: u32,
    pub(super) touched: u64,
}

pub(super) struct Calls {
    pub(super) model: CallModel,
    pub(super) meta: BTreeMap<CallId, CallMeta>,
    pub(super) stamp: u64,
    pub(super) failure: Option<CallFailureWire>,
    failures: u64,
    ended: VecDeque<EngineCall>,
}

impl Calls {
    pub(super) fn new() -> Calls {
        Calls {
            model: CallModel::new(Config::default()),
            meta: BTreeMap::new(),
            stamp: 0,
            failure: None,
            failures: 0,
            ended: VecDeque::new(),
        }
    }

    pub(super) fn touch_call(&mut self, id: CallId) {
        self.stamp += 1;
        if let Some(meta) = self.meta.get_mut(&id) {
            meta.touched = self.stamp;
        }
    }

    pub(super) fn touch(&mut self, engine: EngineCall) {
        match self.model.find_engine(engine) {
            Some(id) => self.touch_call(id),
            None => self.stamp += 1,
        }
    }

    pub(super) fn remember_end(&mut self, engine: EngineCall) {
        if self.ended.contains(&engine) {
            return;
        }
        if self.ended.len() == REMEMBERED_ENDS {
            self.ended.pop_front();
        }
        self.ended.push_back(engine);
    }

    pub(super) fn recently_ended(&self, engine: EngineCall) -> bool {
        self.ended.contains(&engine)
    }

    pub(super) fn note_failure(&mut self, record: &CallRecord, account_id: &str) {
        let Some(failure) = classify(
            record.direction,
            record.answered,
            &record.reason,
            record.sip_status,
        ) else {
            return;
        };
        self.failures += 1;
        self.failure = Some(CallFailureWire {
            seq: self.failures,
            peer: record.peer.clone(),
            account_id: account_id.to_owned(),
            reason: failure.reason,
            status: failure.status,
        });
    }

    pub(super) fn mute_done(&mut self, call: CallId, seq: u64, before: bool, applied: bool) {
        let Some(meta) = self.meta.get_mut(&call) else {
            return;
        };
        meta.mutes_in_flight = meta.mutes_in_flight.saturating_sub(1);
        if !applied && meta.mute_seq == seq {
            meta.muted = before;
        }
    }

    pub(super) fn wire(&self) -> Vec<CallWire> {
        self.model
            .calls()
            .map(|call| call_wire(call, self.meta.get(&call.id())))
            .collect()
    }
}

pub(super) fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |elapsed| {
        u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
    })
}

fn stage(stage: TransferStage) -> TransferStageWire {
    match stage {
        TransferStage::Requested => TransferStageWire::Requested,
        TransferStage::Trying => TransferStageWire::Trying,
        TransferStage::Ringing => TransferStageWire::Ringing,
        _ => TransferStageWire::Succeeded,
    }
}

fn transfer(transfer: Transfer) -> TransferWire {
    let (kind, stage, consult) = match transfer {
        Transfer::Blind { stage: current } => (TransferKindWire::Blind, Some(stage(current)), None),
        Transfer::Consulting { consult } => (TransferKindWire::Consulting, None, Some(consult)),
        Transfer::Attended {
            consult,
            stage: current,
        } => (TransferKindWire::Attended, Some(stage(current)), consult),
        _ => (TransferKindWire::None, None, None),
    };
    TransferWire {
        kind,
        stage,
        consult_id: consult.map(|id| id.get().to_string()),
    }
}

fn phase(phase: Phase) -> CallPhaseWire {
    match phase {
        Phase::Incoming => CallPhaseWire::Incoming,
        Phase::Answering => CallPhaseWire::Answering,
        Phase::Calling => CallPhaseWire::Calling,
        Phase::Ringing => CallPhaseWire::Ringing,
        Phase::EarlyMedia => CallPhaseWire::EarlyMedia,
        _ => CallPhaseWire::Established,
    }
}

fn media(media: Media) -> CallMediaWire {
    match media {
        Media::Live => CallMediaWire::Live,
        Media::HoldPending => CallMediaWire::HoldPending,
        Media::Held => CallMediaWire::Held,
        _ => CallMediaWire::ResumePending,
    }
}

fn call_wire(call: &Call, meta: Option<&CallMeta>) -> CallWire {
    CallWire {
        id: call.id().get().to_string(),
        line: call.line(),
        account_id: meta.map(|meta| meta.account_id.clone()).unwrap_or_default(),
        direction: match call.direction() {
            Direction::Incoming => CallDirectionWire::Incoming,
            _ => CallDirectionWire::Outgoing,
        },
        peer: call.peer().to_owned(),
        display_name: call.display_name().map(str::to_owned),
        phase: phase(call.phase()),
        media: media(call.media()),
        remote_hold: call.remote_hold(),
        muted: meta.is_some_and(|meta| meta.muted),
        ending: call.is_ending(),
        started_at_ms: meta.map_or(0, |meta| millis(meta.started)),
        answered_at_ms: meta.and_then(|meta| meta.answered).map(millis),
        transfer: transfer(call.transfer()),
        consult_for: call.consultation_for().map(|id| id.get().to_string()),
        transfer_request: call.transfer_request().map(|request| TransferRequestWire {
            id: request.id.get().to_string(),
            target: request.target.clone(),
        }),
    }
}
