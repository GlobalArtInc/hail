use std::collections::BTreeMap;
use std::path::PathBuf;

use hail_core::accounts::ManualAccountInput;
use hail_proto::Secret;
use hail_proto::profile::{Srtp, Transport};
use serde::Deserialize;
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};

use crate::secret_text::SecretText;

mod lifecycle;
mod push;

pub use lifecycle::{AppLifecycle, LifecyclePhase};
pub use push::{PushEnvironment, PushRegister, PushWake};

#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", content = "args", rename_all = "snake_case")]
pub enum Request {
    #[serde(deserialize_with = "no_args")]
    CoreStatus,
    SigninDiscover(SigninDiscover),
    SigninChooseMethod(SigninChooseMethod),
    SigninAnswer(SigninAnswer),
    #[serde(deserialize_with = "no_args")]
    SigninBack,
    #[serde(deserialize_with = "no_args")]
    SigninCancel,
    #[serde(deserialize_with = "no_args")]
    SigninRestart,
    #[serde(deserialize_with = "no_args")]
    SigninSkip,
    #[serde(skip)]
    SigninBrowserCallback(CallbackUrl),
    #[serde(skip)]
    SigninBrowserFailed,
    #[serde(deserialize_with = "no_args")]
    SessionSignOut,
    #[serde(deserialize_with = "no_args")]
    SessionAckRevoked,
    #[serde(deserialize_with = "no_args")]
    AccountsRetry,
    ManualCreate(ManualInput),
    ManualUpdate(ManualUpdate),
    ManualDelete(AccountRef),
    CallDial(CallDial),
    CallAnswer(CallRef),
    CallDecline(CallDecline),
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
    AudioSession(AudioSession),
    AudioSelect(AudioSelect),
    DiagnosticsSetTrace(Toggle),
    #[serde(deserialize_with = "no_args")]
    DiagnosticsExport,
    #[serde(skip)]
    DiagnosticsExportTo(ExportTarget),
    HistoryPage(HistoryPage),
    HistoryDelete(AccountRef),
    #[serde(deserialize_with = "no_args")]
    HistoryClear,
    #[serde(deserialize_with = "no_args")]
    HistoryMarkSeen,
    DirectorySearch(DirectorySearch),
    AppLifecycle(AppLifecycle),
    PushWake(PushWake),
    PushRegister(PushRegister),
}

struct NoArgs;

impl<'de> Visitor<'de> for NoArgs {
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("no arguments, null or an empty object")
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        match map.next_key::<IgnoredAny>()? {
            None => Ok(()),
            Some(_) => Err(serde::de::Error::custom("this command takes no arguments")),
        }
    }
}

fn no_args<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
    deserializer.deserialize_any(NoArgs)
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
pub struct CallDecline {
    pub call_id: String,
    #[serde(default)]
    pub busy: bool,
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AudioSession {
    pub active: bool,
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

pub struct CallbackUrl(pub(crate) Secret);

impl CallbackUrl {
    pub fn new(url: Secret) -> CallbackUrl {
        CallbackUrl(url)
    }
}

impl std::fmt::Debug for CallbackUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CallbackUrl([redacted])")
    }
}

#[derive(Debug)]
pub struct ExportTarget {
    pub(crate) path: PathBuf,
    pub(crate) app_version: String,
}

impl ExportTarget {
    pub fn new(path: PathBuf, app_version: impl Into<String>) -> ExportTarget {
        ExportTarget {
            path,
            app_version: app_version.into(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryPage {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub search: Option<String>,
}

impl std::fmt::Debug for HistoryPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HistoryPage")
            .field("cursor", &self.cursor)
            .field("search", &self.search.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DirectorySearch {
    pub text: String,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

impl std::fmt::Debug for DirectorySearch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectorySearch")
            .field("text", &"[redacted]")
            .field("cursor", &self.cursor.as_ref().map(|_| "[redacted]"))
            .field("limit", &self.limit)
            .finish()
    }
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
    fn a_sign_in_command_takes_no_url_from_the_caller() {
        for args in [
            json!({ "methodId": "sso", "url": "https://evil.example/authorize" }),
            json!({ "methodId": "sso", "authorizeUrl": "https://evil.example/" }),
        ] {
            let refused = serde_json::from_value::<Request>(json!({
                "cmd": "signin_choose_method",
                "args": args
            }));
            assert!(refused.is_err(), "{args}");
        }
    }

    #[test]
    fn a_command_without_arguments_takes_null_or_an_empty_object_only() {
        for args in [json!(null), json!({})] {
            let request: Request =
                serde_json::from_value(json!({ "cmd": "signin_back", "args": args })).unwrap();
            assert!(matches!(request, Request::SigninBack), "{args}");
        }
        for args in [json!({ "force": true }), json!([]), json!("x"), json!(0)] {
            let refused =
                serde_json::from_value::<Request>(json!({ "cmd": "accounts_retry", "args": args }));
            assert!(refused.is_err(), "{args}");
        }
    }

    #[test]
    fn an_export_destination_never_comes_from_the_caller() {
        let complete_args = [
            json!({ "path": "/tmp/x.tar", "app_version": "1" }),
            json!({ "path": "/tmp/x.tar", "appVersion": "1" }),
            json!(["/tmp/x.tar", "1"]),
        ];
        for cmd in [
            "diagnostics_export_to",
            "diagnosticsExportTo",
            "DiagnosticsExportTo",
        ] {
            for args in &complete_args {
                let request = json!({ "cmd": cmd, "args": args });
                let error = serde_json::from_value::<Request>(request.clone())
                    .expect_err(&request.to_string())
                    .to_string();
                assert!(error.contains("unknown variant"), "{request}: {error}");
            }
        }
        let refused = serde_json::from_value::<Request>(json!({
            "cmd": "diagnostics_export",
            "args": { "path": "/tmp/x.tar", "app_version": "1" }
        }));
        assert!(refused.is_err());
    }

    #[test]
    fn a_browser_result_never_comes_from_the_caller() {
        let url = "dev.globalart.hail:/oauth/callback?code=c&state=s&iss=https%3A%2F%2Fh.example";
        for cmd in [
            "signin_browser_callback",
            "signinBrowserCallback",
            "SigninBrowserCallback",
            "signin_browser_failed",
            "SigninBrowserFailed",
        ] {
            for args in [json!(url), json!({ "url": url }), json!([url]), json!(null)] {
                let request = json!({ "cmd": cmd, "args": args });
                let error = serde_json::from_value::<Request>(request.clone())
                    .expect_err(&request.to_string())
                    .to_string();
                assert!(error.contains("unknown variant"), "{request}: {error}");
            }
        }
        let printed = format!(
            "{:?}",
            Request::SigninBrowserCallback(CallbackUrl::new(Secret::new(url)))
        );
        assert!(!printed.contains("code=c"), "{printed}");
    }

    #[test]
    fn an_unknown_command_is_refused() {
        assert!(serde_json::from_value::<Request>(json!({ "cmd": "core_start" })).is_err());
    }

    #[test]
    fn an_audio_session_change_takes_a_boolean_active_only() {
        for active in [true, false] {
            let request: Request = serde_json::from_value(json!({
                "cmd": "audio_session", "args": { "active": active }
            }))
            .unwrap();
            assert!(matches!(request, Request::AudioSession(args) if args.active == active));
        }
        assert!(serde_json::from_value::<Request>(json!({ "cmd": "audio_session" })).is_err());
        for args in [
            json!(null),
            json!({}),
            json!({ "active": null }),
            json!({ "active": "true" }),
            json!({ "active": true, "busy": true }),
        ] {
            let refused =
                serde_json::from_value::<Request>(json!({ "cmd": "audio_session", "args": args }));
            assert!(refused.is_err(), "{args}");
        }
    }

    #[test]
    fn a_decline_is_busy_only_when_the_caller_says_so() {
        let decline = |args: serde_json::Value| {
            serde_json::from_value::<Request>(json!({ "cmd": "call_decline", "args": args }))
        };
        for (args, busy) in [
            (json!({ "callId": "4" }), false),
            (json!({ "callId": "4", "busy": false }), false),
            (json!({ "callId": "4", "busy": true }), true),
        ] {
            let Request::CallDecline(parsed) = decline(args.clone()).unwrap() else {
                panic!("{args} is not a decline");
            };
            assert_eq!(
                (parsed.call_id.as_str(), parsed.busy),
                ("4", busy),
                "{args}"
            );
        }
        for args in [
            json!({ "callId": "4", "busy": null }),
            json!({ "callId": "4", "busy": "true" }),
            json!({ "busy": true }),
        ] {
            assert!(decline(args.clone()).is_err(), "{args}");
        }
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

    #[test]
    fn search_text_never_reaches_debug_output() {
        let search: Request = serde_json::from_value(json!({
            "cmd": "directory_search",
            "args": { "text": "ann-query-5521", "cursor": "cursor-ann-5521", "limit": 5 }
        }))
        .unwrap();
        let page: Request = serde_json::from_value(json!({
            "cmd": "history_page",
            "args": { "search": "lee-query-6612" }
        }))
        .unwrap();
        let printed = format!("{search:?} {page:#?}");
        assert!(!printed.contains("5521"), "{printed}");
        assert!(!printed.contains("6612"), "{printed}");
    }
}
