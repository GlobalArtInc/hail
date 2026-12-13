use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LifecyclePhase {
    Foreground,
    Background,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppLifecycle {
    pub phase: LifecyclePhase,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::LifecyclePhase;
    use crate::request::Request;

    #[test]
    fn only_the_foreground_and_background_phases_parse() {
        let request: Request = serde_json::from_value(json!({
            "cmd": "app_lifecycle",
            "args": { "phase": "background" }
        }))
        .unwrap();
        assert!(matches!(
            request,
            Request::AppLifecycle(args) if args.phase == LifecyclePhase::Background
        ));
        for args in [
            json!({ "phase": "inactive" }),
            json!({ "phase": "foreground", "extra": 1 }),
            json!({}),
        ] {
            assert!(
                serde_json::from_value::<Request>(json!({ "cmd": "app_lifecycle", "args": args }))
                    .is_err()
            );
        }
    }
}
