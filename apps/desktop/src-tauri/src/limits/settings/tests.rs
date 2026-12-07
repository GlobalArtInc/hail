use serde_json::{Value, json};

use super::*;
use crate::limits::Check;

fn refused(check: Check, args: Value) -> bool {
    check(&args) == Err(ErrorCode::InvalidArgument)
}

fn input() -> Value {
    json!({
        "label": "Home PBX", "displayName": "Ada", "username": "alice", "authUser": "alice-auth",
        "domain": "pbx.example", "port": 5061, "transport": "tls", "srtp": "required",
        "password": "p".repeat(MAX_MANUAL_PASSWORD_BYTES)
    })
}

#[test]
fn a_manual_password_is_bounded_and_free_of_control_characters() {
    assert_eq!(manual(&input()), Ok(()));
    let mut without = input();
    without.as_object_mut().unwrap().remove("password");
    assert_eq!(manual(&without), Ok(()));
    for bad in [
        String::new(),
        "p".repeat(MAX_MANUAL_PASSWORD_BYTES + 1),
        "pass\nword".to_owned(),
        "pass\u{7f}".to_owned(),
    ] {
        let mut args = input();
        args["password"] = json!(bad);
        assert!(refused(manual, args), "{bad:?}");
    }
}

#[test]
fn manual_text_fields_refuse_control_characters_in_create_and_update() {
    for key in MANUAL_TEXT {
        let mut args = input();
        args[key] = json!("pbx\u{0}example");
        assert!(refused(manual, args.clone()), "{key}");
        assert!(
            refused(manual_update, json!({ "id": "a1", "input": args })),
            "{key}"
        );
    }
    assert_eq!(
        manual_update(&json!({ "id": "a1", "input": input() })),
        Ok(())
    );
    let mut keep = input();
    keep.as_object_mut().unwrap().remove("password");
    assert_eq!(manual_update(&json!({ "id": "a1", "input": keep })), Ok(()));
    assert!(refused(
        manual_update,
        json!({ "id": "a1", "input": { "password": "" } })
    ));
}

#[test]
fn an_audio_device_is_named_without_control_characters() {
    for good in [
        "default",
        "BuiltInSpeakerDevice",
        "AppleUSBAudioEngine:Jabra:1,2",
    ] {
        assert_eq!(device(&json!({ "role": "ring", "device": good })), Ok(()));
    }
    for bad in ["", "mic\n", "\u{1b}[0m"] {
        assert!(
            refused(device, json!({ "role": "ring", "device": bad })),
            "{bad:?}"
        );
    }
}
