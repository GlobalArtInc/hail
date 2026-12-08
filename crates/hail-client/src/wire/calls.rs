use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CallDirectionWire {
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CallPhaseWire {
    Incoming,
    Answering,
    Calling,
    Ringing,
    EarlyMedia,
    Established,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CallMediaWire {
    Live,
    HoldPending,
    Held,
    ResumePending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferKindWire {
    None,
    Blind,
    Consulting,
    Attended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferStageWire {
    Requested,
    Trying,
    Ringing,
    Succeeded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferWire {
    pub kind: TransferKindWire,
    pub stage: Option<TransferStageWire>,
    pub consult_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferRequestWire {
    pub id: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallWire {
    pub id: String,
    pub line: usize,
    pub account_id: String,
    pub direction: CallDirectionWire,
    pub peer: String,
    pub display_name: Option<String>,
    pub phase: CallPhaseWire,
    pub media: CallMediaWire,
    pub remote_hold: bool,
    pub muted: bool,
    pub ending: bool,
    pub started_at_ms: u64,
    pub answered_at_ms: Option<u64>,
    pub transfer: TransferWire,
    pub consult_for: Option<String>,
    pub transfer_request: Option<TransferRequestWire>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CallFailureReasonWire {
    Rejected,
    Busy,
    NoAnswer,
    Failed,
    Network,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallFailureWire {
    pub seq: u64,
    pub peer: String,
    pub account_id: String,
    pub reason: CallFailureReasonWire,
    pub status: Option<u16>,
}
