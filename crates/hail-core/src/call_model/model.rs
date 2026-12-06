use std::collections::BTreeMap;

use crate::call_model::error::ConfigError;
use crate::call_model::ids::{AccountRef, CallId, EngineCall, TransferRef};
use crate::call_model::input::EngineCallState;

pub const MAX_LINES: usize = 8;
pub const DEFAULT_LINES: usize = 2;
pub(crate) const MAX_ORPHANS: usize = MAX_LINES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    lines: usize,
}

impl Config {
    pub fn new(lines: usize) -> Result<Config, ConfigError> {
        if (1..=MAX_LINES).contains(&lines) {
            Ok(Config { lines })
        } else {
            Err(ConfigError::Lines { max: MAX_LINES })
        }
    }

    pub fn lines(&self) -> usize {
        self.lines
    }
}

impl Default for Config {
    fn default() -> Config {
        Config {
            lines: DEFAULT_LINES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Direction {
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Phase {
    Incoming,
    Answering,
    Calling,
    Ringing,
    EarlyMedia,
    Established,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Media {
    Live,
    HoldPending,
    Held,
    ResumePending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TransferStage {
    Requested,
    Trying,
    Ringing,
    Succeeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Transfer {
    None,
    Blind {
        stage: TransferStage,
    },
    Consulting {
        consult: CallId,
    },
    Attended {
        consult: Option<CallId>,
        stage: TransferStage,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferRequest {
    pub id: TransferRef,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub(crate) id: CallId,
    pub(crate) line: usize,
    pub(crate) account: AccountRef,
    pub(crate) direction: Direction,
    pub(crate) peer: String,
    pub(crate) display_name: Option<String>,
    pub(crate) phase: Phase,
    pub(crate) engine: Option<EngineCall>,
    pub(crate) media: Media,
    pub(crate) remote_hold: bool,
    pub(crate) ending: bool,
    pub(crate) answered: bool,
    pub(crate) hangup_when_started: bool,
    pub(crate) transfer: Transfer,
    pub(crate) consult_for: Option<CallId>,
    pub(crate) request: Option<TransferRequest>,
}

impl Call {
    pub fn id(&self) -> CallId {
        self.id
    }

    pub fn line(&self) -> usize {
        self.line
    }

    pub fn account(&self) -> AccountRef {
        self.account
    }

    pub fn direction(&self) -> Direction {
        self.direction
    }

    pub fn peer(&self) -> &str {
        &self.peer
    }

    pub fn display_name(&self) -> Option<&str> {
        self.display_name.as_deref()
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn engine_call(&self) -> Option<EngineCall> {
        self.engine
    }

    pub fn media(&self) -> Media {
        self.media
    }

    pub fn remote_hold(&self) -> bool {
        self.remote_hold
    }

    pub fn is_ending(&self) -> bool {
        self.ending
    }

    pub fn transfer(&self) -> Transfer {
        self.transfer
    }

    pub fn consultation_for(&self) -> Option<CallId> {
        self.consult_for
    }

    pub fn transfer_request(&self) -> Option<&TransferRequest> {
        self.request.as_ref()
    }

    pub fn is_talking(&self) -> bool {
        self.phase == Phase::Established && self.media == Media::Live
    }

    pub fn is_established(&self) -> bool {
        self.phase == Phase::Established
    }

    pub(crate) fn wants_audio(&self) -> bool {
        self.phase == Phase::Established && matches!(self.media, Media::Live | Media::ResumePending)
    }

    pub(crate) fn is_setting_up(&self) -> bool {
        matches!(
            self.phase,
            Phase::Answering | Phase::Calling | Phase::Ringing | Phase::EarlyMedia
        )
    }

    pub(crate) fn transfer_running(&self) -> bool {
        !matches!(self.transfer, Transfer::None)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallModel {
    pub(crate) config: Config,
    pub(crate) dnd: bool,
    pub(crate) next_id: u64,
    pub(crate) calls: BTreeMap<CallId, Call>,
    pub(crate) orphans: Vec<(EngineCall, EngineCallState)>,
}

impl CallModel {
    pub fn new(config: Config) -> CallModel {
        CallModel {
            config,
            dnd: false,
            next_id: 1,
            calls: BTreeMap::new(),
            orphans: Vec::new(),
        }
    }

    pub fn config(&self) -> Config {
        self.config
    }

    pub fn do_not_disturb(&self) -> bool {
        self.dnd
    }

    pub fn calls(&self) -> impl Iterator<Item = &Call> {
        self.calls.values()
    }

    pub fn call(&self, id: CallId) -> Option<&Call> {
        self.calls.get(&id)
    }

    pub fn line(&self, index: usize) -> Option<&Call> {
        self.calls.values().find(|call| call.line == index)
    }

    pub fn talking(&self) -> Option<&Call> {
        self.calls.values().find(|call| call.is_talking())
    }

    pub fn find_engine(&self, engine: EngineCall) -> Option<CallId> {
        self.calls
            .values()
            .find(|call| call.engine == Some(engine))
            .map(|call| call.id)
    }

    pub(crate) fn free_line(&self) -> Option<usize> {
        (0..self.config.lines).find(|index| self.line(*index).is_none())
    }

    pub(crate) fn allocate_id(&mut self) -> CallId {
        let id = CallId::new(self.next_id);
        self.next_id += 1;
        id
    }
}
