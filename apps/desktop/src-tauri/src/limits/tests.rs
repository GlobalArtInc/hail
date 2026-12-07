use serde_json::{Value, json};

use super::*;

fn refused(check: Check, args: Value) -> bool {
    check(&args) == Err(ErrorCode::InvalidArgument)
}

#[test]
fn every_string_and_collection_is_bounded() {
    assert_eq!(
        bounded(&json!({ "label": "a".repeat(MAX_TEXT_BYTES) })),
        Ok(())
    );
    assert!(refused(
        bounded,
        json!({ "label": "a".repeat(MAX_TEXT_BYTES + 1) })
    ));
    assert!(refused(
        bounded,
        json!({ "a": { "b": { "c": { "d": 1 } } } })
    ));
    let wide: serde_json::Map<String, Value> = (0..=MAX_ENTRIES)
        .map(|index| (format!("k{index}"), json!(index)))
        .collect();
    assert!(refused(bounded, Value::Object(wide)));
    assert!(refused(bounded, json!({ "a": vec![0; MAX_ENTRIES + 1] })));
}

#[test]
fn ids_are_short_and_call_ids_are_decimal() {
    assert_eq!(
        bounded(&json!({ "accountId": "line-1", "callId": "42" })),
        Ok(())
    );
    assert_eq!(bounded(&json!({ "id": "a".repeat(MAX_ID_BYTES) })), Ok(()));
    for args in [
        json!({ "id": "" }),
        json!({ "id": "a".repeat(MAX_ID_BYTES + 1) }),
        json!({ "transferId": "t\n1" }),
        json!({ "callId": "" }),
        json!({ "callId": "4a" }),
        json!({ "callId": "-1" }),
        json!({ "callId": "1".repeat(MAX_CALL_ID_DIGITS + 1) }),
    ] {
        assert!(refused(bounded, args.clone()), "{args}");
    }
}

#[test]
fn a_discovery_address_has_its_own_limit() {
    assert_eq!(
        address(&json!({ "address": "a".repeat(MAX_ADDRESS_BYTES) })),
        Ok(())
    );
    assert!(refused(
        address,
        json!({ "address": "a".repeat(MAX_ADDRESS_BYTES + 1) })
    ));
}

#[test]
fn a_challenge_answer_has_at_most_sixteen_values() {
    let values = |count: usize| -> Value {
        Value::Object(
            (0..count)
                .map(|index| (format!("f{index}"), json!("v")))
                .collect(),
        )
    };
    assert_eq!(
        answer(&json!({ "values": values(MAX_ANSWER_VALUES) })),
        Ok(())
    );
    assert!(refused(
        answer,
        json!({ "values": values(MAX_ANSWER_VALUES + 1) })
    ));
}

#[test]
fn a_dial_target_is_short_and_free_of_control_characters() {
    assert_eq!(
        target(&json!({ "target": "1".repeat(MAX_TARGET_BYTES) })),
        Ok(())
    );
    assert!(refused(
        target,
        json!({ "target": "1".repeat(MAX_TARGET_BYTES + 1) })
    ));
    for bad in ["201\r\nRoute: x", "201\u{0}", "\u{85}201"] {
        assert!(refused(target, json!({ "target": bad })), "{bad:?}");
    }
}

#[test]
fn dtmf_digits_come_from_the_keypad_alphabet() {
    assert_eq!(dtmf(&json!({ "digits": "0123456789*#ABCD" })), Ok(()));
    assert_eq!(
        dtmf(&json!({ "digits": "1".repeat(MAX_DTMF_DIGITS) })),
        Ok(())
    );
    for bad in [
        String::new(),
        "1".repeat(MAX_DTMF_DIGITS + 1),
        "a".to_owned(),
        "E".to_owned(),
        "1 2".to_owned(),
    ] {
        assert!(refused(dtmf, json!({ "digits": bad })), "{bad:?}");
    }
}
