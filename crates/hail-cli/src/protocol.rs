use hail_client::{ErrorCode, Request};
use serde_json::{Value, json};

pub const SHUTDOWN: &str = "shutdown";

#[derive(Debug)]
pub enum Incoming {
    Execute { id: Value, request: Request },
    Shutdown { id: Value },
    Rejected { id: Value, reason: &'static str },
}

fn rejected(id: Value, reason: &'static str) -> Incoming {
    Incoming::Rejected { id, reason }
}

fn readable_id(id: Option<&Value>) -> Option<Value> {
    match id {
        None | Some(Value::Null) => Some(Value::Null),
        Some(value @ (Value::String(_) | Value::Number(_))) => Some(value.clone()),
        Some(_) => None,
    }
}

pub fn parse(line: &[u8]) -> Incoming {
    let Ok(Value::Object(mut fields)) = serde_json::from_slice::<Value>(line) else {
        return rejected(Value::Null, "the line is not a JSON object");
    };
    let Some(id) = readable_id(fields.get("id")) else {
        return rejected(Value::Null, "the id is not a string or a number");
    };
    fields.remove("id");
    let Some(Value::String(cmd)) = fields.get("cmd") else {
        return rejected(id, "the line has no cmd");
    };
    if fields.keys().any(|key| key != "cmd" && key != "args") {
        return rejected(id, "the line has fields other than id, cmd and args");
    }
    if cmd == SHUTDOWN {
        return Incoming::Shutdown { id };
    }
    match serde_json::from_value::<Request>(Value::Object(fields)) {
        Ok(request) => Incoming::Execute { id, request },
        Err(_) => rejected(id, "unknown command or invalid arguments"),
    }
}

pub fn result(id: &Value, outcome: Result<Value, ErrorCode>) -> String {
    let message = match outcome {
        Ok(value) => json!({ "type": "result", "id": id, "ok": true, "value": value }),
        Err(code) => json!({ "type": "result", "id": id, "ok": false, "error": code.as_str() }),
    };
    message.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_keeps_its_id_and_a_bad_one_is_refused_with_the_id() {
        match parse(br#"{"id":"7","cmd":"core_status"}"#) {
            Incoming::Execute { id, .. } => assert_eq!(id, json!("7")),
            other => panic!("{other:?}"),
        }
        for (line, id) in [
            (&br#"{"id":7,"cmd":"core_start"}"#[..], json!(7)),
            (
                br#"{"id":"8","cmd":"call_dial","args":{"nope":1}}"#,
                json!("8"),
            ),
            (br#"{"id":"9","cmd":"core_status","arg":{}}"#, json!("9")),
            (br#"{"id":"10"}"#, json!("10")),
            (br#"{"id":["x"],"cmd":"core_status"}"#, Value::Null),
            (br#"not json"#, Value::Null),
            (br#"[1]"#, Value::Null),
        ] {
            match parse(line) {
                Incoming::Rejected { id: found, .. } => assert_eq!(found, id),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn shutdown_is_a_command_of_the_loop() {
        match parse(br#"{"cmd":"shutdown"}"#) {
            Incoming::Shutdown { id } => assert_eq!(id, Value::Null),
            other => panic!("{other:?}"),
        }
        match parse(br#"{"id":"3","cmd":"shutdown","evil":1}"#) {
            Incoming::Rejected { id, .. } => assert_eq!(id, json!("3")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn results_name_the_error_code_only() {
        let refused: Value =
            serde_json::from_str(&result(&json!("7"), Err(ErrorCode::Refused))).unwrap();
        assert_eq!(
            refused,
            json!({ "type": "result", "id": "7", "ok": false, "error": "refused" })
        );
        let done: Value =
            serde_json::from_str(&result(&Value::Null, Ok(json!({ "a": 1 })))).unwrap();
        assert_eq!(
            done,
            json!({ "type": "result", "id": null, "ok": true, "value": { "a": 1 } })
        );
    }
}
