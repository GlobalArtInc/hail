use hail_client::Request;
use serde_json::Value;

pub(crate) const MAX_REQUEST_BYTES: usize = 64 * 1024;

pub(crate) fn parse(text: &str) -> Result<Request, &'static str> {
    if text.len() > MAX_REQUEST_BYTES {
        return Err("the request is larger than 64 KiB");
    }
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(text) else {
        return Err("the request is not a JSON object");
    };
    if !matches!(fields.get("cmd"), Some(Value::String(_))) {
        return Err("the request has no cmd");
    }
    if fields.keys().any(|key| key != "cmd" && key != "args") {
        return Err("the request has fields other than cmd and args");
    }
    serde_json::from_value::<Request>(Value::Object(fields))
        .map_err(|_| "unknown command or invalid arguments")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_with_cmd_and_args_is_accepted() {
        assert!(matches!(
            parse(r#"{"cmd":"signin_discover","args":{"address":"127.0.0.1:9"}}"#),
            Ok(Request::SigninDiscover(_))
        ));
        assert!(matches!(
            parse(r#"{"cmd":"core_status"}"#),
            Ok(Request::CoreStatus)
        ));
    }

    #[test]
    fn the_push_wake_and_registration_requests_are_read() {
        assert!(matches!(
            parse(r#"{"cmd":"push_wake","args":{"accountId":"edge-1","wakeId":"w-1"}}"#),
            Ok(Request::PushWake(_))
        ));
        let register = concat!(
            r#"{"cmd":"push_register","args":{"token":"#,
            r#""0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","#,
            r#""environment":"sandbox","hpkePublicKey":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE","#,
            r#""model":"iPhone16,2","osVersion":"18.2"}}"#
        );
        assert!(matches!(
            parse(register),
            Ok(Request::PushRegister(args)) if args.os_version.as_deref() == Some("18.2")
        ));
        assert!(parse(r#"{"cmd":"push_wake","args":{"accountId":"edge-1"}}"#).is_err());
    }

    #[test]
    fn malformed_requests_are_refused_without_a_panic() {
        for text in [
            "",
            "not json",
            "[1]",
            r#"{"args":{}}"#,
            r#"{"cmd":7}"#,
            r#"{"cmd":"core_status","id":"1"}"#,
            r#"{"cmd":"no_such_command"}"#,
            r#"{"cmd":"signin_discover","args":{"address":"a","extra":1}}"#,
            r#"{"cmd":"diagnostics_export_to","args":{"path":"/tmp/x.tar"}}"#,
            r#"{"cmd":"signin_browser_callback","args":{"url":"dev.globalart.hail:/oauth/callback?code=c"}}"#,
            "{\"cmd\":\"core_status\"",
            "\u{0}",
        ] {
            assert!(parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_request_over_64_kib_is_refused_and_one_at_the_limit_is_read() {
        let padding = MAX_REQUEST_BYTES - r#"{"cmd":"core_status"}"#.len();
        let at_limit = format!(r#"{{"cmd":"core_status"}}{}"#, " ".repeat(padding));
        assert_eq!(at_limit.len(), MAX_REQUEST_BYTES);
        assert!(parse(&at_limit).is_ok());
        let over = format!("{at_limit} ");
        assert_eq!(
            parse(&over).err(),
            Some("the request is larger than 64 KiB")
        );
    }
}
