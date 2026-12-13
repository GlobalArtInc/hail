use serde::Serialize;

use crate::wire::calls::{CallFailureWire, CallWire};
use crate::wire::signin::SignInWire;
use crate::wire::state::{
    AccountWire, AudioWire, CoreWire, DiagnosticsWire, HistoryWire, ManualPolicyWire,
    SecretStoreWire, SessionWire, UserWire, WireState,
};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    Snapshot {
        rev: u64,
        state: Box<WireState>,
    },
    Slice {
        rev: u64,
        #[serde(flatten)]
        slice: Box<Slice>,
    },
    Notice {
        rev: u64,
        notice: Notice,
    },
}

impl Message {
    pub fn rev(&self) -> u64 {
        match self {
            Message::Snapshot { rev, .. }
            | Message::Slice { rev, .. }
            | Message::Notice { rev, .. } => *rev,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Notice {
    WakeExpired { account_id: String, wake_id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "slice", content = "value", rename_all = "camelCase")]
pub enum Slice {
    Core(CoreWire),
    SecretStore(SecretStoreWire),
    Session(SessionWire),
    User(Option<UserWire>),
    SignIn(SignInWire),
    Accounts(Vec<AccountWire>),
    ManualPolicy(ManualPolicyWire),
    Calls(Vec<CallWire>),
    LastCallFailure(Option<CallFailureWire>),
    DoNotDisturb(bool),
    Audio(AudioWire),
    Diagnostics(DiagnosticsWire),
    History(HistoryWire),
}

impl Slice {
    pub fn changed(before: &WireState, after: &WireState) -> Vec<Slice> {
        let mut slices = Vec::new();
        if before.core != after.core {
            slices.push(Slice::Core(after.core));
        }
        if before.secret_store != after.secret_store {
            slices.push(Slice::SecretStore(after.secret_store.clone()));
        }
        if before.session != after.session {
            slices.push(Slice::Session(after.session.clone()));
        }
        if before.user != after.user {
            slices.push(Slice::User(after.user.clone()));
        }
        if before.sign_in != after.sign_in {
            slices.push(Slice::SignIn(after.sign_in.clone()));
        }
        if before.accounts != after.accounts {
            slices.push(Slice::Accounts(after.accounts.clone()));
        }
        if before.manual_policy != after.manual_policy {
            slices.push(Slice::ManualPolicy(after.manual_policy));
        }
        if before.calls != after.calls {
            slices.push(Slice::Calls(after.calls.clone()));
        }
        if before.last_call_failure != after.last_call_failure {
            slices.push(Slice::LastCallFailure(after.last_call_failure.clone()));
        }
        if before.do_not_disturb != after.do_not_disturb {
            slices.push(Slice::DoNotDisturb(after.do_not_disturb));
        }
        if before.audio != after.audio {
            slices.push(Slice::Audio(after.audio.clone()));
        }
        if before.diagnostics != after.diagnostics {
            slices.push(Slice::Diagnostics(after.diagnostics.clone()));
        }
        if before.history != after.history {
            slices.push(Slice::History(after.history));
        }
        slices
    }

    pub fn apply(self, state: &mut WireState) {
        match self {
            Slice::Core(value) => state.core = value,
            Slice::SecretStore(value) => state.secret_store = value,
            Slice::Session(value) => state.session = value,
            Slice::User(value) => state.user = value,
            Slice::SignIn(value) => state.sign_in = value,
            Slice::Accounts(value) => state.accounts = value,
            Slice::ManualPolicy(value) => state.manual_policy = value,
            Slice::Calls(value) => state.calls = value,
            Slice::LastCallFailure(value) => state.last_call_failure = value,
            Slice::DoNotDisturb(value) => state.do_not_disturb = value,
            Slice::Audio(value) => state.audio = value,
            Slice::Diagnostics(value) => state.diagnostics = value,
            Slice::History(value) => state.history = value,
        }
    }
}
