use super::*;

fn change(body: Value) -> Result<Change, Vec<FieldError>> {
    parse_change(body.as_object().unwrap())
}

fn fields(errors: Vec<FieldError>) -> Vec<(String, String)> {
    errors
        .into_iter()
        .map(|error| (error.field, error.code.to_string()))
        .collect()
}

#[test]
fn password_settings_are_checked_against_their_ranges() {
    let ok = change(
        json!({"settings": {"min_length": 8, "lockout_after": 100, "lockout_minutes": 1440}}),
    )
    .unwrap();
    assert_eq!(ok.settings.unwrap().min_length, 8);
    for (settings, field, code) in [
        (
            json!({"min_length": 7, "lockout_after": 3, "lockout_minutes": 1}),
            "settings.min_length",
            "out_of_range",
        ),
        (
            json!({"min_length": 129, "lockout_after": 3, "lockout_minutes": 1}),
            "settings.min_length",
            "out_of_range",
        ),
        (
            json!({"min_length": 12, "lockout_after": 2, "lockout_minutes": 1}),
            "settings.lockout_after",
            "out_of_range",
        ),
        (
            json!({"min_length": 12, "lockout_after": 3, "lockout_minutes": 1441}),
            "settings.lockout_minutes",
            "out_of_range",
        ),
        (
            json!({"min_length": "12", "lockout_after": 3, "lockout_minutes": 1}),
            "settings.min_length",
            "invalid",
        ),
        (
            json!({"lockout_after": 3, "lockout_minutes": 1}),
            "settings.min_length",
            "required",
        ),
        (
            json!({"min_length": 12, "lockout_after": 3, "lockout_minutes": 1, "bind_password": "x"}),
            "settings.bind_password",
            "unknown",
        ),
    ] {
        let errors = fields(change(json!({ "settings": settings })).unwrap_err());
        assert!(
            errors.contains(&(field.to_owned(), code.to_owned())),
            "{settings}: {errors:?}"
        );
    }
}

#[test]
fn labels_and_unknown_members_are_refused() {
    assert_eq!(
        change(json!({"label": "  Staff  "}))
            .unwrap()
            .label
            .unwrap(),
        "Staff"
    );
    for (body, field, code) in [
        (json!({"label": "   "}), "label", "required"),
        (json!({"label": "x".repeat(101)}), "label", "too_long"),
        (json!({"label": 5}), "label", "invalid"),
        (json!({"enabled": "no"}), "enabled", "invalid"),
        (json!({"position": 1}), "position", "unknown"),
    ] {
        let errors = fields(change(body.clone()).unwrap_err());
        assert_eq!(errors, vec![(field.to_owned(), code.to_owned())], "{body}");
    }
}

#[test]
fn only_password_methods_expose_settings_and_never_their_config() {
    let defaults = PasswordSettings {
        min_length: 12,
        lockout_after: 10,
        lockout_minutes: 15,
    };
    let method = |kind: &str| VersionedMethod {
        row: MethodRow {
            id: "m".to_owned(),
            kind: kind.to_owned(),
            label: "M".to_owned(),
            enabled: true,
            position: 1,
            config: json!({"min_length": 20, "client_secret": "s3cret-value"}),
        },
        version: 2,
        user_count: 3,
    };
    let password = serde_json::to_string(&body_of(&method("password"), defaults)).unwrap();
    assert!(password.contains("\"min_length\":20"), "{password}");
    let other = serde_json::to_string(&body_of(&method("oidc"), defaults)).unwrap();
    assert!(other.contains("\"settings\":null"), "{other}");
    for text in [password, other] {
        assert!(!text.contains("s3cret-value"), "{text}");
        assert!(!text.contains("client_secret"), "{text}");
    }
}
