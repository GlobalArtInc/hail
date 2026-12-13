use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::capabilities::Capability;
use hail_proto::profile::{Account, AccountState, CredentialMode, Profile};
use hail_proto::tolerant::UpdateReason;
use sha2::{Digest, Sha256};

use crate::provisioning::engine::{Line, LinePolicy};

const MAX_ID_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Entry {
    Line {
        id: String,
        label: String,
        edge: bool,
    },
    NeedsUpdate {
        id: Option<String>,
        label: Option<String>,
        reason: UpdateReason,
    },
}

#[derive(Debug, Default)]
pub(crate) struct Desired {
    pub(crate) lines: BTreeMap<String, Line>,
    pub(crate) entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Applied {
    pub(crate) line: Line,
    pub(crate) healthy: bool,
    pub(crate) stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    Remove(String),
    Apply(String),
}

pub(crate) fn usable_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && id != "."
        && id != ".."
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~'))
}

pub(crate) fn account_digest(account: &Account) -> Option<String> {
    let encoded = serde_json::to_vec(account).ok()?;
    Some(URL_SAFE_NO_PAD.encode(Sha256::digest(&encoded)))
}

pub(crate) fn desired(profile: &Profile, capabilities: &[Capability]) -> Desired {
    let policy = LinePolicy::from_policy(&profile.policy);
    let mut desired = Desired::default();
    for state in profile.account_states(capabilities) {
        match state {
            AccountState::Ready(account) => {
                let label = match account.display_name.as_deref().map(str::trim) {
                    Some(name) if !name.is_empty() => name.to_owned(),
                    _ => account.sip_server.label().to_owned(),
                };
                if !usable_id(&account.id) || desired.lines.contains_key(&account.id) {
                    desired.entries.push(Entry::NeedsUpdate {
                        id: Some(account.id.clone()),
                        label: Some(label),
                        reason: UpdateReason::Malformed,
                    });
                    continue;
                }
                desired.entries.push(Entry::Line {
                    id: account.id.clone(),
                    label,
                    edge: account.credential_mode == CredentialMode::Edge,
                });
                desired.lines.insert(
                    account.id.clone(),
                    Line {
                        account: account.clone(),
                        policy: policy.clone(),
                    },
                );
            }
            AccountState::NeedsUpdate(update) => desired.entries.push(Entry::NeedsUpdate {
                id: update.id,
                label: update.label,
                reason: update.reason,
            }),
        }
    }
    desired
}

pub(crate) fn changes(
    applied: &BTreeMap<String, Applied>,
    desired: &BTreeMap<String, Line>,
) -> Vec<Change> {
    let removals = applied
        .keys()
        .filter(|key| !desired.contains_key(*key))
        .map(|key| Change::Remove(key.clone()));
    let applies = desired
        .iter()
        .filter(|(key, line)| {
            applied
                .get(*key)
                .is_none_or(|current| !current.healthy || current.stale || current.line != **line)
        })
        .map(|(key, _)| Change::Apply(key.clone()));
    removals.chain(applies).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn account(id: &str, domain: &str, requires: &[&str]) -> serde_json::Value {
        json!({
            "id": id,
            "aor": format!("sip:{id}@{domain}"),
            "credential_mode": "static",
            "requires": requires,
            "sip_server": { "id": "pbx", "domain": domain }
        })
    }

    fn profile(accounts: Vec<serde_json::Value>) -> Profile {
        serde_json::from_value(json!({
            "schema_version": 1,
            "organisation": { "name": "Example" },
            "policy": {},
            "accounts": accounts
        }))
        .unwrap()
    }

    fn applied(profile: &Profile, healthy: bool) -> BTreeMap<String, Applied> {
        desired(profile, &[])
            .lines
            .into_iter()
            .map(|(key, line)| {
                (
                    key,
                    Applied {
                        line,
                        healthy,
                        stale: false,
                    },
                )
            })
            .collect()
    }

    #[test]
    fn new_changed_failed_and_dropped_accounts_produce_their_changes() {
        let before = profile(vec![
            account("same", "a.example", &[]),
            account("changed", "a.example", &[]),
            account("dropped", "a.example", &[]),
        ]);
        let after = profile(vec![
            account("same", "a.example", &[]),
            account("changed", "b.example", &[]),
            account("new", "a.example", &[]),
        ]);
        let plan = changes(&applied(&before, true), &desired(&after, &[]).lines);
        assert_eq!(
            plan,
            vec![
                Change::Remove("dropped".to_owned()),
                Change::Apply("changed".to_owned()),
                Change::Apply("new".to_owned()),
            ]
        );
        let retry = changes(&applied(&after, false), &desired(&after, &[]).lines);
        assert_eq!(retry.len(), 3);
        assert!(changes(&applied(&after, true), &desired(&after, &[]).lines).is_empty());
    }

    #[test]
    fn a_line_on_stale_credentials_is_applied_again_until_they_are_renewed() {
        let current = profile(vec![account("moved", "b.example", &[])]);
        let mut stale = applied(&current, true);
        if let Some(line) = stale.get_mut("moved") {
            line.stale = true;
        }
        assert_eq!(
            changes(&stale, &desired(&current, &[]).lines),
            vec![Change::Apply("moved".to_owned())]
        );
        let before = desired(&profile(vec![account("moved", "a.example", &[])]), &[]);
        let after = desired(&current, &[]);
        let digest = |wanted: &Desired| account_digest(&wanted.lines["moved"].account);
        assert_ne!(digest(&before), digest(&after));
        assert_eq!(digest(&after), digest(&desired(&current, &[])));
    }

    #[test]
    fn an_account_needing_an_unknown_capability_is_listed_but_never_a_line() {
        let wanted = desired(
            &profile(vec![
                account("plain", "a.example", &[]),
                account("video", "a.example", &["video"]),
                account("future", "a.example", &["teleport"]),
            ]),
            &[Capability::Video],
        );
        assert_eq!(
            wanted.lines.keys().collect::<Vec<_>>(),
            vec!["plain", "video"]
        );
        assert!(matches!(
            &wanted.entries[2],
            Entry::NeedsUpdate { id: Some(id), reason: UpdateReason::UnsupportedRequires { .. }, .. }
                if id == "future"
        ));
        let stage_one = desired(
            &profile(vec![account("video", "a.example", &["video"])]),
            &[],
        );
        assert!(stage_one.lines.is_empty());
    }

    #[test]
    fn the_line_is_labelled_with_the_trimmed_account_name() {
        let mut named = account("named", "a.example", &[]);
        named["display_name"] = json!("  KMPS 100 ");
        named["sip_server"]["label"] = json!("Kompaas.tech");
        let wanted = desired(&profile(vec![named]), &[]);
        assert!(matches!(
            &wanted.entries[0],
            Entry::Line { label, .. } if label == "KMPS 100"
        ));
    }

    #[test]
    fn only_an_account_in_the_edge_credential_mode_is_an_edge_line() {
        let mut edge = account("edge", "a.example", &["edge"]);
        edge["credential_mode"] = json!("edge");
        edge["edge"] = json!({ "uri": "sips:edge.example:5061" });
        let wanted = desired(
            &profile(vec![edge, account("fixed", "a.example", &[])]),
            &[Capability::Edge],
        );
        let flags: Vec<(&str, bool)> = wanted
            .entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Line { id, edge, .. } => Some((id.as_str(), *edge)),
                Entry::NeedsUpdate { .. } => None,
            })
            .collect();
        assert_eq!(flags, [("edge", true), ("fixed", false)]);
    }

    #[test]
    fn a_blank_or_missing_account_name_falls_back_to_the_server_label() {
        for name in [json!(""), json!("   "), json!(null)] {
            let mut blank = account("blank", "a.example", &[]);
            blank["display_name"] = name.clone();
            blank["sip_server"]["label"] = json!("Kompaas.tech");
            let wanted = desired(&profile(vec![blank]), &[]);
            assert!(
                matches!(&wanted.entries[0], Entry::Line { label, .. } if label == "Kompaas.tech"),
                "{name}"
            );
        }
    }

    #[test]
    fn unusable_and_repeated_ids_need_an_update() {
        let wanted = desired(
            &profile(vec![
                account("../oauth", "a.example", &[]),
                account("twice", "a.example", &[]),
                account("twice", "b.example", &[]),
                account("..", "a.example", &[]),
            ]),
            &[],
        );
        assert_eq!(wanted.lines.keys().collect::<Vec<_>>(), vec!["twice"]);
        assert_eq!(wanted.lines["twice"].account.sip_server.domain, "a.example");
        let refused = wanted
            .entries
            .iter()
            .filter(|entry| matches!(entry, Entry::NeedsUpdate { .. }))
            .count();
        assert_eq!(refused, 3);
        assert!(usable_id("0193b6f2-6f43-7c1e-a3a5-6f1f2e8d9c10"));
        assert!(!usable_id(&"a".repeat(MAX_ID_LEN + 1)));
        assert!(!usable_id("a b"));
    }
}
