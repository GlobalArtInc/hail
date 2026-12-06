use std::collections::BTreeSet;

use hail_proto::admin::PolicyKey;
use serde_json::{Map, Value, json};

use super::input::{AUDIO, CODECS_KEY, DESKTOP, DESKTOP_CODECS_LOCK, LayerDraft, to_stored};
use crate::profile::PolicyLayer;

fn managed_lock(name: &str) -> bool {
    name == DESKTOP_CODECS_LOCK || PolicyKey::parse(name).is_some()
}

fn without_desktop_audio(codecs: Value) -> Option<Value> {
    let Value::Object(mut contexts) = codecs else {
        return Some(codecs);
    };
    match contexts.remove(DESKTOP) {
        Some(Value::Object(mut desktop)) => {
            desktop.remove(AUDIO);
            if !desktop.is_empty() {
                contexts.insert(DESKTOP.to_owned(), Value::Object(desktop));
            }
        }
        Some(other) => {
            contexts.insert(DESKTOP.to_owned(), other);
        }
        None => {}
    }
    (!contexts.is_empty()).then_some(Value::Object(contexts))
}

fn unmanaged_settings(settings: &Value) -> Map<String, Value> {
    let mut kept = match settings {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    for key in PolicyKey::ALL {
        if key != PolicyKey::DesktopAudioCodecs {
            kept.remove(key.as_str());
        }
    }
    if let Some(codecs) = kept.remove(CODECS_KEY).and_then(without_desktop_audio) {
        kept.insert(CODECS_KEY.to_owned(), codecs);
    }
    kept
}

fn with_desktop_audio(settings: &mut Map<String, Value>, audio: Value) {
    let mut contexts = match settings.remove(CODECS_KEY) {
        Some(Value::Object(contexts)) => contexts,
        _ => Map::new(),
    };
    let mut desktop = match contexts.remove(DESKTOP) {
        Some(Value::Object(desktop)) => desktop,
        _ => Map::new(),
    };
    desktop.insert(AUDIO.to_owned(), audio);
    contexts.insert(DESKTOP.to_owned(), Value::Object(desktop));
    settings.insert(CODECS_KEY.to_owned(), Value::Object(contexts));
}

pub fn combine(current: &PolicyLayer, draft: &LayerDraft) -> PolicyLayer {
    let (api_settings, api_locks) = to_stored(draft);
    let mut settings = unmanaged_settings(&current.settings);
    if let Value::Object(api_settings) = api_settings {
        for (key, value) in api_settings {
            if key != CODECS_KEY {
                settings.insert(key, value);
            }
        }
    }
    if let Some(codecs) = &draft.settings.desktop_audio_codecs {
        with_desktop_audio(&mut settings, json!(codecs));
    }
    let mut locked_keys: Vec<String> = Vec::new();
    let kept = current
        .locked_keys
        .iter()
        .filter(|name| !managed_lock(name));
    for name in kept.chain(api_locks.iter()) {
        if !locked_keys.contains(name) {
            locked_keys.push(name.clone());
        }
    }
    PolicyLayer {
        settings: Value::Object(settings),
        locked_keys,
    }
}

pub fn unchanged(current: &PolicyLayer, next: &PolicyLayer) -> bool {
    let locks =
        |layer: &PolicyLayer| -> BTreeSet<String> { layer.locked_keys.iter().cloned().collect() };
    current.settings == next.settings && locks(current) == locks(next)
}

#[cfg(test)]
mod tests {
    use hail_proto::admin::AudioCodec;

    use super::*;

    fn stored(settings: Value, locked: &[&str]) -> PolicyLayer {
        PolicyLayer {
            settings,
            locked_keys: locked.iter().map(|key| (*key).to_owned()).collect(),
        }
    }

    fn draft(
        max_accounts: Option<u32>,
        codecs: Option<Vec<AudioCodec>>,
        locked: &[PolicyKey],
    ) -> LayerDraft {
        let mut draft = LayerDraft::default();
        draft.settings.max_accounts = max_accounts;
        draft.settings.desktop_audio_codecs = codecs;
        draft.locked = locked.iter().copied().collect();
        draft
    }

    #[test]
    fn keys_and_locks_outside_the_api_survive_a_save() {
        let current = stored(
            json!({
                "recording": "always",
                "manual_accounts": "allow_domains",
                "manual_account_domains": ["own.test"],
                "max_accounts": 2,
                "codecs": {"mobile_wifi": {"audio": ["pcmu"]}, "desktop": {"audio": ["opus"], "video": ["vp8"]}}
            }),
            &[
                "recording",
                "max_accounts",
                "codecs.mobile_wifi",
                "codecs.desktop",
            ],
        );
        let next = combine(&current, &draft(Some(5), None, &[PolicyKey::SrtpRequired]));
        assert_eq!(
            next.settings,
            json!({
                "recording": "always",
                "manual_account_domains": ["own.test"],
                "max_accounts": 5,
                "codecs": {"mobile_wifi": {"audio": ["pcmu"]}, "desktop": {"video": ["vp8"]}}
            })
        );
        assert_eq!(
            next.locked_keys,
            ["recording", "codecs.mobile_wifi", "srtp_required"]
        );
        assert!(!unchanged(&current, &next));
    }

    #[test]
    fn desktop_audio_is_set_next_to_other_codec_contexts() {
        let current = stored(
            json!({"codecs": {"mobile_wifi": {"audio": ["pcmu"]}}}),
            &["codecs"],
        );
        let next = combine(
            &current,
            &draft(
                None,
                Some(vec![AudioCodec::G722]),
                &[PolicyKey::DesktopAudioCodecs],
            ),
        );
        assert_eq!(
            next.settings,
            json!({"codecs": {"mobile_wifi": {"audio": ["pcmu"]}, "desktop": {"audio": ["g722"]}}})
        );
        assert_eq!(next.locked_keys, ["codecs", "codecs.desktop"]);
        let bare = combine(
            &stored(json!({"codecs": {"desktop": {"audio": ["opus"]}}}), &[]),
            &draft(None, None, &[]),
        );
        assert_eq!(bare.settings, json!({}));
    }

    #[test]
    fn saving_the_same_layer_again_changes_nothing() {
        let current = stored(
            json!({"recording": "off", "max_accounts": 3}),
            &["recording", "max_accounts"],
        );
        let next = combine(&current, &draft(Some(3), None, &[PolicyKey::MaxAccounts]));
        assert!(unchanged(&current, &next));
        assert!(!unchanged(
            &current,
            &combine(&current, &draft(Some(3), None, &[]))
        ));
    }
}
