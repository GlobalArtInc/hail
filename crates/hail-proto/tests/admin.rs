use hail_proto::admin::{
    AssignmentVia, CreateUserRequest, FieldError, FieldErrorCode, GroupRef, PasswordSpec,
    UpdateUserRequest,
};
use hail_proto::problem::Problem;
use serde_json::json;

#[test]
fn password_specs_are_tagged_closed_and_never_debug_their_value() {
    let generate: PasswordSpec = serde_json::from_value(json!({"mode": "generate"})).unwrap();
    assert_eq!(generate, PasswordSpec::Generate);
    let set: PasswordSpec =
        serde_json::from_value(json!({"mode": "set", "value": "hunter2 hunter2"})).unwrap();
    assert!(!format!("{set:?}").contains("hunter2"));
    for refused in [
        json!({"mode": "set", "value": "x", "extra": 1}),
        json!({"mode": "magic"}),
        json!({"mode": "set"}),
        json!({"value": "x"}),
    ] {
        assert!(
            serde_json::from_value::<PasswordSpec>(refused.clone()).is_err(),
            "{refused}"
        );
    }
}

#[test]
fn requests_refuse_unknown_members() {
    let create = json!({
        "email": "ada@example.com",
        "display_name": "Ada",
        "group_ids": [],
        "password": {"mode": "generate"},
    });
    assert!(serde_json::from_value::<CreateUserRequest>(create.clone()).is_ok());
    let mut extra = create;
    extra["roles"] = json!(["admin"]);
    assert!(serde_json::from_value::<CreateUserRequest>(extra).is_err());
    assert!(serde_json::from_value::<UpdateUserRequest>(json!({"status": "active"})).is_err());
    assert_eq!(
        serde_json::from_value::<UpdateUserRequest>(json!({})).unwrap(),
        UpdateUserRequest::default()
    );
}

#[test]
fn the_wire_shapes_match_the_console_contract() {
    let via = AssignmentVia::Group {
        group: GroupRef {
            id: "g1".to_owned(),
            name: "Sales".to_owned(),
        },
    };
    assert_eq!(
        serde_json::to_value(&via).unwrap(),
        json!({"type": "group", "group": {"id": "g1", "name": "Sales"}})
    );
    assert_eq!(
        serde_json::to_value(AssignmentVia::User).unwrap(),
        json!({"type": "user"})
    );
    let mut problem = Problem::new(422, "validation_failed", "The request failed validation");
    problem.request_id = Some("r1".to_owned());
    problem.errors = Some(vec![FieldError::new("email", FieldErrorCode::TooLong)]);
    let value = serde_json::to_value(&problem).unwrap();
    assert_eq!(
        value["errors"],
        json!([{"field": "email", "code": "too_long"}])
    );
    assert_eq!(serde_json::from_value::<Problem>(value).unwrap(), problem);
}
