use std::collections::BTreeMap;

use hail_proto::admin::{
    AudioCodec, EffectiveEntry, EffectivePolicy, IgnoredChange, PolicyKey, PolicyScope,
    PolicySource,
};
use hail_proto::profile::{AutoUpdate, ManualAccounts};
use serde::de::DeserializeOwned;
use serde_json::Value;
use uuid::Uuid;

use super::input::{CODECS_KEY, DESKTOP_CODECS_LOCK, parse_value};
use crate::profile::{LayerSource, MergedPolicy, PolicyLayers, merge};

pub struct Names {
    pub groups: BTreeMap<Uuid, String>,
    pub user: Option<(Uuid, String)>,
}

impl Names {
    fn scope(&self, source: LayerSource) -> PolicyScope {
        match source {
            LayerSource::Org => PolicyScope::Org,
            LayerSource::Group(id) => PolicyScope::Group {
                id: id.to_string(),
                name: self.groups.get(&id).cloned().unwrap_or_default(),
            },
            LayerSource::User => match &self.user {
                Some((id, name)) => PolicyScope::User {
                    id: id.to_string(),
                    name: name.clone(),
                },
                None => PolicyScope::User {
                    id: String::new(),
                    name: String::new(),
                },
            },
        }
    }
}

pub struct View {
    pub effective: EffectivePolicy,
    pub ignored: Vec<IgnoredChange>,
}

fn origin_keys(key: PolicyKey) -> Vec<&'static str> {
    match key {
        PolicyKey::DesktopAudioCodecs => vec![DESKTOP_CODECS_LOCK, CODECS_KEY],
        other => vec![other.as_str()],
    }
}

fn raw_value(merged: &MergedPolicy, key: PolicyKey) -> Option<&Value> {
    match key {
        PolicyKey::DesktopAudioCodecs => merged
            .settings
            .get(CODECS_KEY)
            .and_then(stored_desktop_codecs_of),
        other => merged.settings.get(other.as_str()),
    }
}

fn stored_desktop_codecs_of(codecs: &Value) -> Option<&Value> {
    codecs.get("desktop")?.get("audio")
}

fn entry<T: DeserializeOwned>(
    merged: &MergedPolicy,
    names: &Names,
    key: PolicyKey,
    default: T,
) -> EffectiveEntry<T> {
    let parsed = raw_value(merged, key).and_then(|value| parse_value::<T>(key, value));
    entry_of(merged, names, key, parsed, default)
}

fn entry_of<T>(
    merged: &MergedPolicy,
    names: &Names,
    key: PolicyKey,
    parsed: Option<T>,
    default: T,
) -> EffectiveEntry<T> {
    let keys = origin_keys(key);
    let locked_by = merged.first_lock(&keys).map(|source| names.scope(source));
    let origin = keys.iter().find_map(|name| merged.origins.get(*name));
    match (parsed, origin) {
        (Some(value), Some(origin)) => EffectiveEntry {
            value,
            source: PolicySource::from(names.scope(*origin)),
            locked_by,
        },
        _ => EffectiveEntry {
            value: default,
            source: PolicySource::Default,
            locked_by,
        },
    }
}

fn effective(merged: &MergedPolicy, names: &Names, lifetime_days: u32) -> EffectivePolicy {
    EffectivePolicy {
        manual_accounts: entry_of(
            merged,
            names,
            PolicyKey::ManualAccounts,
            merged.policy.manual_accounts,
            ManualAccounts::Allow,
        ),
        srtp_required: entry(merged, names, PolicyKey::SrtpRequired, false),
        offline_grace_days: entry(merged, names, PolicyKey::OfflineGraceDays, 7),
        desktop_audio_codecs: entry(
            merged,
            names,
            PolicyKey::DesktopAudioCodecs,
            vec![AudioCodec::Opus, AudioCodec::Pcmu, AudioCodec::Pcma],
        ),
        max_accounts: entry(merged, names, PolicyKey::MaxAccounts, 0),
        auto_update: entry(merged, names, PolicyKey::AutoUpdate, AutoUpdate::Ask),
        allowed_versions: entry(merged, names, PolicyKey::AllowedVersions, String::new()),
        session_lifetime_days: entry(merged, names, PolicyKey::SessionLifetimeDays, lifetime_days),
    }
}

fn api_key(stored: &str) -> Option<PolicyKey> {
    match stored {
        CODECS_KEY | DESKTOP_CODECS_LOCK => Some(PolicyKey::DesktopAudioCodecs),
        other => PolicyKey::parse(other),
    }
}

fn ignored(merged: &MergedPolicy, names: &Names, target: LayerSource) -> Vec<IgnoredChange> {
    let mut found: Vec<IgnoredChange> = Vec::new();
    for attempt in &merged.overridden_attempts {
        if attempt.source != target {
            continue;
        }
        let Some(key) = api_key(&attempt.key) else {
            continue;
        };
        let Some(locked_by) = merged.first_lock(&origin_keys(key)) else {
            continue;
        };
        if found.iter().any(|change| change.key == key) {
            continue;
        }
        found.push(IgnoredChange {
            key,
            locked_by: names.scope(locked_by),
        });
    }
    found.sort_by_key(|change| change.key);
    found
}

pub fn view(layers: &PolicyLayers, names: &Names, target: LayerSource, lifetime_days: u32) -> View {
    let merged = merge(layers);
    View {
        effective: effective(&merged, names, lifetime_days),
        ignored: ignored(&merged, names, target),
    }
}
