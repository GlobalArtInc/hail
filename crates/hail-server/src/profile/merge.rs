use std::collections::{BTreeMap, BTreeSet};

use hail_proto::profile::Policy;
use serde::Deserialize;
use serde_json::{Map, Value};
use uuid::Uuid;

const LOCKED_KEY: &str = "locked";
const CODECS_KEY: &str = "codecs";

#[derive(Debug, Clone, PartialEq)]
pub struct PolicyLayer {
    pub settings: Value,
    pub locked_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroupLayer {
    pub id: Uuid,
    pub name: String,
    pub layer: PolicyLayer,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PolicyLayers {
    pub org: Option<PolicyLayer>,
    pub groups: Vec<GroupLayer>,
    pub user: Option<PolicyLayer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerSource {
    Org,
    Group(Uuid),
    User,
}

impl std::fmt::Display for LayerSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LayerSource::Org => f.write_str("org"),
            LayerSource::Group(id) => write!(f, "group:{id}"),
            LayerSource::User => f.write_str("user"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverrideAttempt {
    pub key: String,
    pub source: LayerSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockOrigin {
    pub layer: usize,
    pub source: LayerSource,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MergedPolicy {
    pub policy: Policy,
    pub settings: Map<String, Value>,
    pub locked_keys: Vec<String>,
    pub overridden_attempts: Vec<OverrideAttempt>,
    pub origins: BTreeMap<String, LayerSource>,
    pub lock_origins: BTreeMap<String, LockOrigin>,
}

impl MergedPolicy {
    pub fn first_lock(&self, keys: &[&str]) -> Option<LayerSource> {
        keys.iter()
            .filter_map(|key| self.lock_origins.get(*key))
            .min_by_key(|origin| origin.layer)
            .map(|origin| origin.source)
    }
}

struct Accumulator {
    settings: Map<String, Value>,
    locked: BTreeSet<String>,
    attempts: Vec<OverrideAttempt>,
    origins: BTreeMap<String, LayerSource>,
    lock_origins: BTreeMap<String, LockOrigin>,
    layer: usize,
}

impl Accumulator {
    fn attempt(&mut self, key: &str, source: LayerSource) {
        self.attempts.push(OverrideAttempt {
            key: key.to_owned(),
            source,
        });
    }

    fn apply(&mut self, layer: &PolicyLayer, source: LayerSource) {
        if let Value::Object(entries) = &layer.settings {
            for (key, value) in entries {
                if key == LOCKED_KEY {
                    continue;
                }
                if key == CODECS_KEY {
                    self.apply_codecs(value, source);
                    continue;
                }
                if self.locked.contains(key) {
                    self.attempt(key, source);
                    continue;
                }
                if value.is_null() {
                    continue;
                }
                self.settings.insert(key.clone(), value.clone());
                self.origins.insert(key.clone(), source);
            }
        }
        for key in &layer.locked_keys {
            self.lock_origins.entry(key.clone()).or_insert(LockOrigin {
                layer: self.layer,
                source,
            });
        }
        self.locked.extend(layer.locked_keys.iter().cloned());
        self.layer += 1;
    }

    fn apply_codecs(&mut self, value: &Value, source: LayerSource) {
        if self.locked.contains(CODECS_KEY) {
            self.attempt(CODECS_KEY, source);
            return;
        }
        match value {
            Value::Null => {}
            Value::Object(contexts) => {
                let mut merged = match self.settings.get(CODECS_KEY) {
                    Some(Value::Object(existing)) => existing.clone(),
                    _ => {
                        self.origins.remove(CODECS_KEY);
                        Map::new()
                    }
                };
                for (context, entry) in contexts {
                    let key = format!("{CODECS_KEY}.{context}");
                    if self.locked.contains(&key) {
                        self.attempt(&key, source);
                        continue;
                    }
                    if entry.is_null() {
                        continue;
                    }
                    merged.insert(context.clone(), entry.clone());
                    self.origins.insert(key, source);
                }
                if !merged.is_empty() {
                    self.settings
                        .insert(CODECS_KEY.to_owned(), Value::Object(merged));
                }
            }
            other => {
                let context_prefix = format!("{CODECS_KEY}.");
                if self
                    .locked
                    .iter()
                    .any(|key| key.starts_with(&context_prefix))
                {
                    self.attempt(CODECS_KEY, source);
                } else {
                    self.settings.insert(CODECS_KEY.to_owned(), other.clone());
                    self.origins
                        .retain(|key, _| !key.starts_with(&context_prefix));
                    self.origins.insert(CODECS_KEY.to_owned(), source);
                }
            }
        }
    }
}

pub fn merge(layers: &PolicyLayers) -> MergedPolicy {
    let mut state = Accumulator {
        settings: Map::new(),
        locked: BTreeSet::new(),
        attempts: Vec::new(),
        origins: BTreeMap::new(),
        lock_origins: BTreeMap::new(),
        layer: 0,
    };
    if let Some(org) = &layers.org {
        state.apply(org, LayerSource::Org);
    }
    let mut groups: Vec<&GroupLayer> = layers.groups.iter().collect();
    groups.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    for group in groups {
        state.apply(&group.layer, LayerSource::Group(group.id));
    }
    if let Some(user) = &layers.user {
        state.apply(user, LayerSource::User);
    }
    let locked_keys: Vec<String> = state.locked.into_iter().collect();
    let policy = typed(&state.settings, &locked_keys);
    MergedPolicy {
        policy,
        settings: state.settings,
        locked_keys,
        overridden_attempts: state.attempts,
        origins: state.origins,
        lock_origins: state.lock_origins,
    }
}

fn typed(settings: &Map<String, Value>, locked_keys: &[String]) -> Policy {
    let mut map = settings.clone();
    map.insert(
        LOCKED_KEY.to_owned(),
        Value::Array(locked_keys.iter().cloned().map(Value::String).collect()),
    );
    Policy::deserialize(Value::Object(map)).unwrap_or_else(|error| {
        tracing::error!(%error, "cannot read the merged policy");
        Policy::default()
    })
}

#[cfg(test)]
mod tests {
    use hail_proto::profile::{Codec, ManualAccounts, Recording};
    use serde_json::json;

    use super::*;

    fn layer(settings: Value, locked: &[&str]) -> PolicyLayer {
        PolicyLayer {
            settings,
            locked_keys: locked.iter().map(|key| (*key).to_owned()).collect(),
        }
    }

    fn group(id: u128, name: &str, settings: Value, locked: &[&str]) -> GroupLayer {
        GroupLayer {
            id: Uuid::from_u128(id),
            name: name.to_owned(),
            layer: layer(settings, locked),
        }
    }

    fn layers(
        org: Option<PolicyLayer>,
        groups: Vec<GroupLayer>,
        user: Option<PolicyLayer>,
    ) -> PolicyLayers {
        PolicyLayers { org, groups, user }
    }

    fn only_org(settings: Value) -> PolicyLayers {
        layers(Some(layer(settings, &[])), vec![], None)
    }

    fn only_user(settings: Value) -> PolicyLayers {
        layers(None, vec![], Some(layer(settings, &[])))
    }

    fn value(merged: &MergedPolicy, key: &str) -> Option<Value> {
        merged.settings.get(key).cloned()
    }

    const CASE_COUNT: usize = 47;

    struct Case {
        name: &'static str,
        layers: PolicyLayers,
        expect: Vec<(&'static str, Option<Value>)>,
        locked: Vec<&'static str>,
        attempts: Vec<(&'static str, LayerSource)>,
    }

    fn cases() -> Vec<Case> {
        let g1 = Uuid::from_u128(1);
        let g2 = Uuid::from_u128(2);
        let many: Vec<Value> = (0..5000)
            .map(|i| json!(format!("domain{i}.example")))
            .collect();
        let big_text = "x".repeat(200_000);
        vec![
            Case {
                name: "no layers at all",
                layers: PolicyLayers::default(),
                expect: vec![("recording", None)],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "empty objects in every layer",
                layers: layers(
                    Some(layer(json!({}), &[])),
                    vec![group(1, "a", json!({}), &[])],
                    Some(layer(json!({}), &[])),
                ),
                expect: vec![("recording", None)],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "only the organisation layer",
                layers: only_org(json!({"recording": "always", "offline_grace_days": 7})),
                expect: vec![
                    ("recording", Some(json!("always"))),
                    ("offline_grace_days", Some(json!(7))),
                ],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "only the user layer",
                layers: only_user(json!({"manual_accounts": "deny"})),
                expect: vec![("manual_accounts", Some(json!("deny")))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "only a group layer",
                layers: layers(
                    None,
                    vec![group(1, "a", json!({"srtp_required": true}), &[])],
                    None,
                ),
                expect: vec![("srtp_required", Some(json!(true)))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "group overrides organisation",
                layers: layers(
                    Some(layer(json!({"recording": "off"}), &[])),
                    vec![group(1, "a", json!({"recording": "on_demand"}), &[])],
                    None,
                ),
                expect: vec![("recording", Some(json!("on_demand")))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "user overrides group and organisation",
                layers: layers(
                    Some(layer(json!({"recording": "off"}), &[])),
                    vec![group(1, "a", json!({"recording": "on_demand"}), &[])],
                    Some(layer(json!({"recording": "always"}), &[])),
                ),
                expect: vec![("recording", Some(json!("always")))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "disjoint keys are united",
                layers: layers(
                    Some(layer(json!({"recording": "off"}), &[])),
                    vec![group(1, "a", json!({"srtp_required": true}), &[])],
                    Some(layer(json!({"manual_accounts": "allow"}), &[])),
                ),
                expect: vec![
                    ("recording", Some(json!("off"))),
                    ("srtp_required", Some(json!(true))),
                    ("manual_accounts", Some(json!("allow"))),
                ],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "lock at the top blocks group and user",
                layers: layers(
                    Some(layer(json!({"srtp_required": true}), &["srtp_required"])),
                    vec![group(1, "a", json!({"srtp_required": false}), &[])],
                    Some(layer(json!({"srtp_required": false}), &[])),
                ),
                expect: vec![("srtp_required", Some(json!(true)))],
                locked: vec!["srtp_required"],
                attempts: vec![
                    ("srtp_required", LayerSource::Group(g1)),
                    ("srtp_required", LayerSource::User),
                ],
            },
            Case {
                name: "lock in a group blocks the user only",
                layers: layers(
                    Some(layer(json!({"recording": "off"}), &[])),
                    vec![group(
                        1,
                        "a",
                        json!({"recording": "always"}),
                        &["recording"],
                    )],
                    Some(layer(json!({"recording": "off"}), &[])),
                ),
                expect: vec![("recording", Some(json!("always")))],
                locked: vec!["recording"],
                attempts: vec![("recording", LayerSource::User)],
            },
            Case {
                name: "a layer may set a key it locks itself",
                layers: layers(
                    None,
                    vec![],
                    Some(layer(json!({"recording": "on_demand"}), &["recording"])),
                ),
                expect: vec![("recording", Some(json!("on_demand")))],
                locked: vec!["recording"],
                attempts: vec![],
            },
            Case {
                name: "lock accumulates across layers",
                layers: layers(
                    Some(layer(json!({"recording": "off"}), &["recording"])),
                    vec![group(
                        1,
                        "a",
                        json!({"srtp_required": true}),
                        &["srtp_required"],
                    )],
                    Some(layer(
                        json!({"recording": "always", "srtp_required": false, "offline_grace_days": 3}),
                        &[],
                    )),
                ),
                expect: vec![
                    ("recording", Some(json!("off"))),
                    ("srtp_required", Some(json!(true))),
                    ("offline_grace_days", Some(json!(3))),
                ],
                locked: vec!["recording", "srtp_required"],
                attempts: vec![
                    ("recording", LayerSource::User),
                    ("srtp_required", LayerSource::User),
                ],
            },
            Case {
                name: "a lock without a value freezes the key as unset",
                layers: layers(
                    Some(layer(json!({}), &["recording"])),
                    vec![],
                    Some(layer(json!({"recording": "always"}), &[])),
                ),
                expect: vec![("recording", None)],
                locked: vec!["recording"],
                attempts: vec![("recording", LayerSource::User)],
            },
            Case {
                name: "locking an unrelated key leaves others free",
                layers: layers(
                    Some(layer(json!({"recording": "off"}), &["srtp_required"])),
                    vec![],
                    Some(layer(json!({"recording": "always"}), &[])),
                ),
                expect: vec![("recording", Some(json!("always")))],
                locked: vec!["srtp_required"],
                attempts: vec![],
            },
            Case {
                name: "groups apply in name order and the last one wins",
                layers: layers(
                    None,
                    vec![
                        group(9, "b-team", json!({"recording": "always"}), &[]),
                        group(1, "a-team", json!({"recording": "off"}), &[]),
                    ],
                    None,
                ),
                expect: vec![("recording", Some(json!("always")))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "groups with equal names apply in id order",
                layers: layers(
                    None,
                    vec![
                        group(2, "same", json!({"recording": "always"}), &[]),
                        group(1, "same", json!({"recording": "off"}), &[]),
                    ],
                    None,
                ),
                expect: vec![("recording", Some(json!("always")))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "an earlier group's lock binds a later group",
                layers: layers(
                    None,
                    vec![
                        group(2, "b", json!({"recording": "off"}), &[]),
                        group(1, "a", json!({"recording": "always"}), &["recording"]),
                    ],
                    None,
                ),
                expect: vec![("recording", Some(json!("always")))],
                locked: vec!["recording"],
                attempts: vec![("recording", LayerSource::Group(g2))],
            },
            Case {
                name: "a later group's lock does not bind an earlier group",
                layers: layers(
                    None,
                    vec![
                        group(1, "a", json!({"recording": "off"}), &[]),
                        group(2, "b", json!({"recording": "always"}), &["recording"]),
                    ],
                    None,
                ),
                expect: vec![("recording", Some(json!("always")))],
                locked: vec!["recording"],
                attempts: vec![],
            },
            Case {
                name: "group names compare as bytes, upper case first",
                layers: layers(
                    None,
                    vec![
                        group(1, "alpha", json!({"recording": "off"}), &[]),
                        group(2, "Zulu", json!({"recording": "always"}), &[]),
                    ],
                    None,
                ),
                expect: vec![("recording", Some(json!("off")))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "unknown keys are kept as they are",
                layers: layers(
                    Some(layer(json!({"future_key": {"nested": [1, 2]}}), &[])),
                    vec![],
                    Some(layer(json!({"other_key": "x"}), &[])),
                ),
                expect: vec![
                    ("future_key", Some(json!({"nested": [1, 2]}))),
                    ("other_key", Some(json!("x"))),
                ],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "an unknown key can be locked too",
                layers: layers(
                    Some(layer(json!({"future_key": 1}), &["future_key"])),
                    vec![],
                    Some(layer(json!({"future_key": 2}), &[])),
                ),
                expect: vec![("future_key", Some(json!(1)))],
                locked: vec!["future_key"],
                attempts: vec![("future_key", LayerSource::User)],
            },
            Case {
                name: "null in a lower layer inherits the upper value",
                layers: layers(
                    Some(layer(json!({"recording": "always"}), &[])),
                    vec![],
                    Some(layer(json!({"recording": null}), &[])),
                ),
                expect: vec![("recording", Some(json!("always")))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "null alone leaves the key unset",
                layers: only_org(json!({"recording": null})),
                expect: vec![("recording", None)],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "null on a locked key is still an attempt",
                layers: layers(
                    Some(layer(json!({"recording": "off"}), &["recording"])),
                    vec![],
                    Some(layer(json!({"recording": null}), &[])),
                ),
                expect: vec![("recording", Some(json!("off")))],
                locked: vec!["recording"],
                attempts: vec![("recording", LayerSource::User)],
            },
            Case {
                name: "a value of the wrong type still overrides and is read later",
                layers: layers(
                    Some(layer(json!({"offline_grace_days": 7}), &[])),
                    vec![],
                    Some(layer(json!({"offline_grace_days": "many"}), &[])),
                ),
                expect: vec![("offline_grace_days", Some(json!("many")))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "lists are replaced, not concatenated",
                layers: layers(
                    Some(layer(
                        json!({"manual_account_domains": ["a.example", "b.example"]}),
                        &[],
                    )),
                    vec![],
                    Some(layer(json!({"manual_account_domains": ["c.example"]}), &[])),
                ),
                expect: vec![("manual_account_domains", Some(json!(["c.example"])))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "an empty list overrides a filled one",
                layers: layers(
                    Some(layer(json!({"manual_account_domains": ["a.example"]}), &[])),
                    vec![],
                    Some(layer(json!({"manual_account_domains": []}), &[])),
                ),
                expect: vec![("manual_account_domains", Some(json!([])))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "other objects are replaced as a whole, not merged",
                layers: layers(
                    Some(layer(json!({"future": {"a": 1, "b": 2}}), &[])),
                    vec![],
                    Some(layer(json!({"future": {"a": 3}}), &[])),
                ),
                expect: vec![("future", Some(json!({"a": 3})))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "a large list passes through",
                layers: only_org(json!({"manual_account_domains": many.clone()})),
                expect: vec![("manual_account_domains", Some(Value::Array(many.clone())))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "a large string passes through",
                layers: only_user(json!({"future_text": big_text.clone()})),
                expect: vec![("future_text", Some(json!(big_text.clone())))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "many locked keys are sorted and deduplicated",
                layers: layers(
                    Some(layer(json!({}), &["z", "a", "m"])),
                    vec![group(1, "g", json!({}), &["a", "b"])],
                    None,
                ),
                expect: vec![],
                locked: vec!["a", "b", "m", "z"],
                attempts: vec![],
            },
            Case {
                name: "settings that are not an object count as empty",
                layers: layers(
                    Some(layer(json!([1, 2]), &[])),
                    vec![],
                    Some(layer(json!({"recording": "off"}), &[])),
                ),
                expect: vec![("recording", Some(json!("off")))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "several attempts are listed in layer order",
                layers: layers(
                    Some(layer(json!({"a": 1, "b": 1}), &["a", "b"])),
                    vec![
                        group(1, "x", json!({"a": 2}), &[]),
                        group(2, "y", json!({"b": 2}), &[]),
                    ],
                    Some(layer(json!({"a": 3}), &[])),
                ),
                expect: vec![("a", Some(json!(1))), ("b", Some(json!(1)))],
                locked: vec!["a", "b"],
                attempts: vec![
                    ("a", LayerSource::Group(g1)),
                    ("b", LayerSource::Group(g2)),
                    ("a", LayerSource::User),
                ],
            },
            Case {
                name: "codecs from organisation and user for different contexts are united",
                layers: layers(
                    Some(layer(
                        json!({"codecs": {"mobile_cellular": {"audio": ["opus"]}}}),
                        &[],
                    )),
                    vec![],
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["pcma"]}}}),
                        &[],
                    )),
                ),
                expect: vec![(
                    "codecs",
                    Some(
                        json!({"mobile_cellular": {"audio": ["opus"]}, "desktop": {"audio": ["pcma"]}}),
                    ),
                )],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "a context set below replaces that context as a whole",
                layers: layers(
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["opus"], "video": ["vp8"]}, "mobile_wifi": {"audio": ["pcmu"]}}}),
                        &[],
                    )),
                    vec![group(
                        1,
                        "a",
                        json!({"codecs": {"desktop": {"audio": ["pcma"]}}}),
                        &[],
                    )],
                    None,
                ),
                expect: vec![(
                    "codecs",
                    Some(
                        json!({"desktop": {"audio": ["pcma"]}, "mobile_wifi": {"audio": ["pcmu"]}}),
                    ),
                )],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "locking codecs blocks every context below",
                layers: layers(
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["opus"]}}}),
                        &["codecs"],
                    )),
                    vec![group(
                        1,
                        "a",
                        json!({"codecs": {"mobile_wifi": {"audio": ["pcmu"]}}}),
                        &[],
                    )],
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["pcma"]}}}),
                        &[],
                    )),
                ),
                expect: vec![("codecs", Some(json!({"desktop": {"audio": ["opus"]}})))],
                locked: vec!["codecs"],
                attempts: vec![
                    ("codecs", LayerSource::Group(g1)),
                    ("codecs", LayerSource::User),
                ],
            },
            Case {
                name: "locking one context leaves the other contexts free",
                layers: layers(
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["opus"]}}}),
                        &["codecs.desktop"],
                    )),
                    vec![],
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["pcma"]}, "mobile_wifi": {"audio": ["pcmu"]}}}),
                        &[],
                    )),
                ),
                expect: vec![(
                    "codecs",
                    Some(
                        json!({"desktop": {"audio": ["opus"]}, "mobile_wifi": {"audio": ["pcmu"]}}),
                    ),
                )],
                locked: vec!["codecs.desktop"],
                attempts: vec![("codecs.desktop", LayerSource::User)],
            },
            Case {
                name: "a context lock without a value freezes the context as unset",
                layers: layers(
                    Some(layer(json!({}), &["codecs.mobile_cellular"])),
                    vec![],
                    Some(layer(
                        json!({"codecs": {"mobile_cellular": {"audio": ["opus"]}}}),
                        &[],
                    )),
                ),
                expect: vec![("codecs", None)],
                locked: vec!["codecs.mobile_cellular"],
                attempts: vec![("codecs.mobile_cellular", LayerSource::User)],
            },
            Case {
                name: "a context lock set by a group binds the user but not the group",
                layers: layers(
                    None,
                    vec![group(
                        1,
                        "a",
                        json!({"codecs": {"desktop": {"audio": ["opus"]}}}),
                        &["codecs.desktop"],
                    )],
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["pcma"]}}}),
                        &[],
                    )),
                ),
                expect: vec![("codecs", Some(json!({"desktop": {"audio": ["opus"]}})))],
                locked: vec!["codecs.desktop"],
                attempts: vec![("codecs.desktop", LayerSource::User)],
            },
            Case {
                name: "null context inherits the upper context",
                layers: layers(
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["opus"]}}}),
                        &[],
                    )),
                    vec![],
                    Some(layer(json!({"codecs": {"desktop": null}}), &[])),
                ),
                expect: vec![("codecs", Some(json!({"desktop": {"audio": ["opus"]}})))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "null codecs inherits the whole upper value",
                layers: layers(
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["opus"]}}}),
                        &[],
                    )),
                    vec![],
                    Some(layer(json!({"codecs": null}), &[])),
                ),
                expect: vec![("codecs", Some(json!({"desktop": {"audio": ["opus"]}})))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "an empty list in a context is not inherited",
                layers: layers(
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["opus"], "video": ["vp8"]}}}),
                        &[],
                    )),
                    vec![],
                    Some(layer(json!({"codecs": {"desktop": {"audio": []}}}), &[])),
                ),
                expect: vec![("codecs", Some(json!({"desktop": {"audio": []}})))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "an unknown codec context is kept and can be locked",
                layers: layers(
                    Some(layer(
                        json!({"codecs": {"tv": {"audio": ["opus"]}}}),
                        &["codecs.tv"],
                    )),
                    vec![],
                    Some(layer(
                        json!({"codecs": {"tv": {"audio": ["pcma"]}, "kiosk": {"audio": ["pcmu"]}}}),
                        &[],
                    )),
                ),
                expect: vec![(
                    "codecs",
                    Some(json!({"tv": {"audio": ["opus"]}, "kiosk": {"audio": ["pcmu"]}})),
                )],
                locked: vec!["codecs.tv"],
                attempts: vec![("codecs.tv", LayerSource::User)],
            },
            Case {
                name: "codecs of the wrong type replace the value when no context is locked",
                layers: layers(
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["opus"]}}}),
                        &[],
                    )),
                    vec![],
                    Some(layer(json!({"codecs": "all"}), &[])),
                ),
                expect: vec![("codecs", Some(json!("all")))],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "codecs of the wrong type cannot bypass a context lock",
                layers: layers(
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["opus"]}}}),
                        &["codecs.desktop"],
                    )),
                    vec![],
                    Some(layer(json!({"codecs": "all"}), &[])),
                ),
                expect: vec![("codecs", Some(json!({"desktop": {"audio": ["opus"]}})))],
                locked: vec!["codecs.desktop"],
                attempts: vec![("codecs", LayerSource::User)],
            },
            Case {
                name: "a context of the wrong type replaces only that context",
                layers: layers(
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["opus"]}, "mobile_wifi": {"audio": ["pcmu"]}}}),
                        &[],
                    )),
                    vec![],
                    Some(layer(json!({"codecs": {"desktop": 7}}), &[])),
                ),
                expect: vec![(
                    "codecs",
                    Some(json!({"desktop": 7, "mobile_wifi": {"audio": ["pcmu"]}})),
                )],
                locked: vec![],
                attempts: vec![],
            },
            Case {
                name: "an object over wrongly typed codecs starts afresh",
                layers: layers(
                    Some(layer(json!({"codecs": "all"}), &[])),
                    vec![],
                    Some(layer(
                        json!({"codecs": {"desktop": {"audio": ["pcma"]}}}),
                        &[],
                    )),
                ),
                expect: vec![("codecs", Some(json!({"desktop": {"audio": ["pcma"]}})))],
                locked: vec![],
                attempts: vec![],
            },
        ]
    }

    #[test]
    fn merge_table() {
        let all = cases();
        assert_eq!(all.len(), CASE_COUNT);
        for case in all {
            let merged = merge(&case.layers);
            for (key, expected) in &case.expect {
                assert_eq!(
                    &value(&merged, key),
                    expected,
                    "case `{}`, key `{key}`",
                    case.name
                );
            }
            assert_eq!(
                merged.locked_keys, case.locked,
                "case `{}` locks",
                case.name
            );
            let attempts: Vec<(&str, LayerSource)> = merged
                .overridden_attempts
                .iter()
                .map(|attempt| (attempt.key.as_str(), attempt.source))
                .collect();
            assert_eq!(attempts, case.attempts, "case `{}` attempts", case.name);
            assert_eq!(
                merged.policy.locked, case.locked,
                "case `{}` typed locks",
                case.name
            );
        }
    }

    #[test]
    fn typed_policy_carries_the_merged_values() {
        let merged = merge(&layers(
            Some(layer(
                json!({
                    "manual_accounts": "allow_domains",
                    "manual_account_domains": ["pbx.example"],
                    "recording": "on_demand",
                    "offline_grace_days": 14,
                    "srtp_required": true,
                    "codecs": {"desktop": {"audio": ["opus", "pcmu"]}},
                }),
                &["srtp_required"],
            )),
            vec![],
            Some(layer(
                json!({"recording": "always", "srtp_required": false}),
                &[],
            )),
        ));
        let policy = merged.policy;
        assert_eq!(policy.manual_accounts, Some(ManualAccounts::AllowDomains));
        assert_eq!(policy.manual_account_domains, vec!["pbx.example"]);
        assert_eq!(policy.recording, Some(Recording::Always));
        assert_eq!(policy.offline_grace_days, Some(14));
        assert_eq!(policy.srtp_required, Some(true));
        assert_eq!(
            policy.codecs.clone().unwrap().desktop.unwrap().audio,
            vec![Codec::Opus, Codec::Pcmu]
        );
        assert_eq!(policy.locked, vec!["srtp_required"]);
        assert!(!policy.needs_update());
    }

    #[test]
    fn wrong_shapes_fall_back_and_are_noted() {
        let merged = merge(&only_org(json!({
            "manual_accounts": "sometimes",
            "recording": 5,
            "offline_grace_days": "many",
            "codecs": "all",
        })));
        let policy = merged.policy;
        assert_eq!(policy.manual_accounts, Some(ManualAccounts::Deny));
        assert_eq!(policy.recording, Some(Recording::Off));
        assert_eq!(policy.offline_grace_days, None);
        assert!(policy.codecs.is_none());
        assert!(policy.needs_update());
        let notes = &policy.notes;
        for key in [
            "manual_accounts",
            "recording",
            "offline_grace_days",
            "codecs",
        ] {
            assert!(notes.fell_back_keys.iter().any(|k| k == key), "{key}");
        }
        assert!(notes.dropped_codecs.is_empty());
    }

    #[test]
    fn merged_codecs_reach_the_typed_policy() {
        let merged = merge(&layers(
            Some(layer(
                json!({"codecs": {"mobile_cellular": {"audio": ["opus", "pcmu"]}}}),
                &["codecs.mobile_cellular"],
            )),
            vec![],
            Some(layer(
                json!({"codecs": {"mobile_cellular": {"audio": ["pcma"]}, "desktop": {"audio": ["g722"], "video": ["vp8"]}}}),
                &[],
            )),
        ));
        let codecs = merged.policy.codecs.unwrap();
        assert_eq!(
            codecs.mobile_cellular.unwrap().audio,
            vec![Codec::Opus, Codec::Pcmu]
        );
        let desktop = codecs.desktop.unwrap();
        assert_eq!(desktop.audio, vec![Codec::G722]);
        assert_eq!(desktop.video, vec![Codec::Vp8]);
        assert!(codecs.mobile_wifi.is_none());
    }

    #[test]
    fn a_settings_key_named_locked_cannot_replace_the_computed_locks() {
        let merged = merge(&layers(
            Some(layer(json!({"locked": ["recording"]}), &["srtp_required"])),
            vec![],
            None,
        ));
        assert_eq!(merged.policy.locked, vec!["srtp_required"]);
        assert!(!merged.settings.contains_key("locked"));
    }

    #[test]
    fn merge_does_not_depend_on_the_input_order_of_groups() {
        let a = group(1, "a", json!({"recording": "off", "x": 1}), &["x"]);
        let b = group(2, "b", json!({"recording": "always", "x": 2}), &[]);
        let c = group(3, "c", json!({"srtp_required": true}), &[]);
        let forward = merge(&layers(None, vec![a.clone(), b.clone(), c.clone()], None));
        let backward = merge(&layers(None, vec![c, b, a], None));
        assert_eq!(forward, backward);
    }
}
