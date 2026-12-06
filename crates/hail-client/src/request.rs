use std::collections::BTreeMap;

use hail_core::accounts::ManualAccountInput;
use hail_proto::profile::{Srtp, Transport};
use serde::Deserialize;

use crate::secret_text::SecretText;

#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", content = "args", rename_all = "snake_case")]
pub enum Request {
    CoreStatus,
    SigninDiscover(SigninDiscover),
    SigninChooseMethod(SigninChooseMethod),
    SigninAnswer(SigninAnswer),
    SigninBack,
    SigninCancel,
    SigninRestart,
    SigninSkip,
    SessionSignOut,
    SessionAckRevoked,
    AccountsRetry,
    ManualCreate(ManualInput),
    ManualUpdate(ManualUpdate),
    ManualDelete(AccountRef),
    CallDial(CallDial),
    CallAnswer(CallRef),
    CallDecline(CallRef),
    CallHangup(CallRef),
    CallHold(CallRef),
    CallResume(CallRef),
    CallSetMute(CallSetMute),
    CallDtmf(CallDtmf),
    CallTransferBlind(CallTransferBlind),
    CallConsultStart(CallConsultStart),
    CallTransferComplete(CallRef),
    CallConsultCancel(CallRef),
    CallTransferRequestAccept(TransferRef),
    CallTransferRequestReject(TransferRef),
    CallSetDnd(Toggle),
    AudioSelect(AudioSelect),
    DiagnosticsSetTrace(Toggle),
    DiagnosticsExport,
    HistoryPage(HistoryPage),
    HistoryDelete(AccountRef),
    HistoryClear,
    HistoryMarkSeen,
    DirectorySearch(DirectorySearch),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SigninDiscover {
    pub address: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SigninChooseMethod {
    pub method_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SigninAnswer {
    pub step_id: String,
    pub values: BTreeMap<String, SecretText>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManualInput {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    pub username: String,
    #[serde(default)]
    pub auth_user: Option<String>,
    pub domain: String,
    #[serde(default)]
    pub port: Option<u16>,
    pub transport: Transport,
    pub srtp: Srtp,
    #[serde(default)]
    pub password: Option<SecretText>,
}

impl ManualInput {
    pub(crate) fn into_core(self) -> ManualAccountInput {
        ManualAccountInput {
            label: self.label,
            display_name: self.display_name,
            username: self.username,
            auth_user: self.auth_user,
            domain: self.domain,
            port: self.port,
            transport: self.transport,
            srtp: self.srtp,
            password: self.password.map(SecretText::into_secret),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManualUpdate {
    pub id: String,
    pub input: ManualInput,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AccountRef {
    pub id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CallDial {
    pub account_id: String,
    pub target: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CallRef {
    pub call_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CallSetMute {
    pub call_id: String,
    pub muted: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CallDtmf {
    pub call_id: String,
    pub digits: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CallTransferBlind {
    pub call_id: String,
    pub target: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CallConsultStart {
    pub call_id: String,
    pub account_id: String,
    pub target: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferRef {
    pub transfer_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Toggle {
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioRoleArg {
    Capture,
    Playback,
    Ring,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AudioSelect {
    pub role: AudioRoleArg,
    pub device: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryPage {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub search: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DirectorySearch {
    pub text: String,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_command_without_arguments_needs_no_args_key() {
        let request: Request = serde_json::from_value(json!({ "cmd": "core_status" })).unwrap();
        assert!(matches!(request, Request::CoreStatus));
    }

    #[test]
    fn arguments_are_camel_case_and_unknown_keys_are_refused() {
        let request: Request = serde_json::from_value(json!({
            "cmd": "call_consult_start",
            "args": { "callId": "4", "accountId": "a", "target": "201" }
        }))
        .unwrap();
        assert!(matches!(request, Request::CallConsultStart(args) if args.call_id == "4"));
        let refused = serde_json::from_value::<Request>(json!({
            "cmd": "audio_select",
            "args": { "role": "ring", "device": "default", "volume": 3 }
        }));
        assert!(refused.is_err());
    }

    #[test]
    fn an_unknown_command_is_refused() {
        assert!(serde_json::from_value::<Request>(json!({ "cmd": "core_start" })).is_err());
    }

    #[test]
    fn secrets_in_a_request_never_reach_debug_output() {
        let request: Request = serde_json::from_value(json!({
            "cmd": "manual_create",
            "args": {
                "username": "alice", "domain": "pbx.example", "transport": "tls",
                "srtp": "required", "password": "manual-pass-4417"
            }
        }))
        .unwrap();
        let answer: Request = serde_json::from_value(json!({
            "cmd": "signin_answer",
            "args": { "stepId": "s1", "values": { "password": "challenge-pass-9921" } }
        }))
        .unwrap();
        let printed = format!("{request:?} {answer:?} {request:#?}");
        assert!(!printed.contains("manual-pass-4417"), "{printed}");
        assert!(!printed.contains("challenge-pass-9921"), "{printed}");
        assert!(printed.contains("[redacted]"));
    }
}
