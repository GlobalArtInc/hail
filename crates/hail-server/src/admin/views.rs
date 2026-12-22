use std::collections::BTreeMap;

use hail_proto::Timestamp;
use hail_proto::admin::{
    self, AuditActor, AuditActorType, AuditDetails, AuditDiffRow, AuditEntry, AuditResult,
    GroupRef, UserAttributes, UserRef,
};
use hail_proto::device::DeviceStatus;
use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use super::wire::etag;
use crate::store::admin_devices::{AdminDevice, Person};
use crate::store::admin_groups::GroupSummary;
use crate::store::admin_roles::AdminRole;
use crate::store::admin_users::{AdminUser, Membership, NameCounter};
use crate::store::audit_query::{ActionSet, AuditRow};
use crate::store::devices;
use crate::store::groups::GroupSource;
use crate::store::users::UserStatus;

const FAILURE_ACTIONS: &[&str] = &[
    "sign_in_failed",
    "sign_in_locked",
    "credentials_denied",
    "refresh_reuse_detected",
    "authorization_code_reuse",
    "authorization_code_abuse",
    "auth.sign_in_failed",
    "auth.token_reuse",
    crate::push::PUSH_FAILED,
];
const SIGN_IN_ACTIONS: &[&str] = &[
    "sign_in_succeeded",
    "sign_in_failed",
    "sign_in_locked",
    "password_changed",
    "console_session_created",
    "console_sign_out",
    "token_issued",
    "token_refreshed",
    "refresh_reuse_detected",
    "session_revoked",
    "device_session_replaced",
    "authorization_code_reuse",
    "authorization_code_abuse",
];
const DEVICE_ACTIONS: &[&str] = &[
    "device_updated",
    crate::push::PUSH_SENT,
    crate::push::PUSH_FAILED,
];
pub const CONTRACT_CODES: &[(&str, &str)] = &[
    (crate::signin::SIGN_IN_SUCCEEDED, "auth.sign_in"),
    (crate::signin::SIGN_IN_FAILED, "auth.sign_in_failed"),
    ("refresh_reuse_detected", "auth.token_reuse"),
    (crate::signin::PASSWORD_CHANGED, "auth.password_changed"),
    ("credentials_delivered", "credentials.delivered"),
];
const CREDENTIAL_ACTIONS: &[&str] = &["credentials_delivered", "credentials_denied"];
const SERVER_ACTIONS: &[&str] = &[
    "server.started",
    crate::bootstrap::DEV_MODE_ENABLED,
    "signing_key_rotated",
    "signing_key_rotation_requested",
    "signing_keys_purged",
];

fn set(codes: &[&[&str]], prefixes: &[&str], negate: bool) -> ActionSet {
    ActionSet {
        codes: codes
            .iter()
            .flat_map(|list| list.iter())
            .map(|code| (*code).to_owned())
            .collect(),
        prefixes: prefixes.iter().map(|prefix| (*prefix).to_owned()).collect(),
        negate,
    }
}

pub fn category(category: admin::AuditCategory) -> ActionSet {
    match category {
        admin::AuditCategory::SignIn => set(&[SIGN_IN_ACTIONS], &["auth."], false),
        admin::AuditCategory::Devices => set(&[DEVICE_ACTIONS], &["device."], false),
        admin::AuditCategory::Credentials => set(&[CREDENTIAL_ACTIONS], &["credentials."], false),
        admin::AuditCategory::Server => set(&[SERVER_ACTIONS], &[], false),
        admin::AuditCategory::Admin => set(
            &[
                SIGN_IN_ACTIONS,
                DEVICE_ACTIONS,
                CREDENTIAL_ACTIONS,
                SERVER_ACTIONS,
            ],
            &["auth.", "device.", "credentials."],
            true,
        ),
    }
}

pub fn contract_code(action: &str) -> &str {
    CONTRACT_CODES
        .iter()
        .find(|(stored, _)| *stored == action)
        .map_or(action, |(_, shown)| shown)
}

pub fn result(result: AuditResult) -> ActionSet {
    set(&[FAILURE_ACTIONS], &[], result == AuditResult::Ok)
}

fn timestamp(value: OffsetDateTime) -> Timestamp {
    Timestamp::new(value)
}

pub fn person(person: &Person) -> UserRef {
    UserRef {
        id: person.id.to_string(),
        display_name: person
            .display_name
            .clone()
            .unwrap_or_else(|| person.email.clone()),
        email: person.email.clone(),
    }
}

pub fn device(device: &AdminDevice) -> admin::AdminDevice {
    admin::AdminDevice {
        id: device.id.to_string(),
        user: person(&device.user),
        platform: device.platform.clone(),
        os_version: device.os_version.clone(),
        model: device.model.clone(),
        app_version: device.app_version.clone(),
        core_version: device.core_version.clone(),
        status: match device.status {
            devices::DeviceStatus::Active => DeviceStatus::Active,
            devices::DeviceStatus::Revoked => DeviceStatus::Revoked,
        },
        last_seen: timestamp(device.last_seen),
        push_registered: device.push_registered,
        revoked_at: device.revoked_at.map(timestamp),
        revoked_by: device.revoked_by.as_ref().map(person),
        etag: etag("device", device.id, device.version),
    }
}

pub fn attributes(value: &Value) -> UserAttributes {
    UserAttributes {
        extension: value
            .get("extension")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Lockout {
    pub failed_attempts: u32,
    pub locked_until: Option<OffsetDateTime>,
}

impl Lockout {
    pub fn of(
        counter: Option<&NameCounter>,
        now: OffsetDateTime,
        window: time::Duration,
    ) -> Lockout {
        let Some(counter) = counter else {
            return Lockout::default();
        };
        let stale_before = now - window;
        let stale = counter.last_failure_at <= stale_before
            && counter
                .locked_until
                .is_none_or(|until| until <= stale_before);
        if stale {
            return Lockout::default();
        }
        Lockout {
            failed_attempts: u32::try_from(counter.count).unwrap_or(0),
            locked_until: counter.locked_until.filter(|until| *until > now),
        }
    }
}

pub fn role(role: AdminRole) -> admin::AdminRole {
    match role {
        AdminRole::Admin => admin::AdminRole::Admin,
    }
}

pub fn user(
    user: &AdminUser,
    groups: &[Membership],
    lockout: Lockout,
    avatar: Option<String>,
) -> admin::User {
    admin::User {
        id: user.id.to_string(),
        email: user.email.clone(),
        display_name: user.name().to_owned(),
        status: match user.status {
            UserStatus::Active => admin::UserStatus::Active,
            UserStatus::Disabled => admin::UserStatus::Disabled,
        },
        roles: user.roles.iter().copied().map(role).collect(),
        locked_until: lockout.locked_until.map(timestamp),
        must_change_password: user.must_change_password,
        groups: groups
            .iter()
            .filter(|membership| membership.user_id == user.id)
            .map(|membership| GroupRef {
                id: membership.group_id.to_string(),
                name: membership.name.clone(),
            })
            .collect(),
        account_count: u32::try_from(user.account_count).unwrap_or(u32::MAX),
        device_count: u32::try_from(user.device_count).unwrap_or(u32::MAX),
        last_sign_in: user.last_sign_in.map(timestamp),
        etag: etag("user", user.id, user.version),
        attributes: attributes(&user.attributes),
        created_at: timestamp(user.created_at),
        password_changed_at: user.password_changed_at.map(timestamp),
        failed_attempts: lockout.failed_attempts,
        avatar,
    }
}

pub fn group_summary(group: &GroupSummary) -> admin::GroupSummary {
    admin::GroupSummary {
        id: group.id.to_string(),
        name: group.name.clone(),
        source: match group.source {
            GroupSource::Local => admin::GroupSource::Local,
            GroupSource::Claim => admin::GroupSource::Claim,
            GroupSource::Ldap => admin::GroupSource::Ldap,
        },
        member_count: u32::try_from(group.member_count).unwrap_or(u32::MAX),
        line_count: u32::try_from(group.line_count).unwrap_or(u32::MAX),
        override_count: u32::try_from(group.override_count).unwrap_or(u32::MAX),
        etag: etag("group", group.id, group.version),
    }
}

fn actor(row: &AuditRow) -> AuditActor {
    if row.actor == "system" {
        return AuditActor {
            actor_type: AuditActorType::Server,
            id: None,
            name: None,
        };
    }
    match row
        .actor
        .strip_prefix("user:")
        .and_then(|id| Uuid::try_parse(id).ok())
    {
        Some(id) => AuditActor {
            actor_type: AuditActorType::User,
            id: Some(id.to_string()),
            name: row.actor_name.clone(),
        },
        None => AuditActor {
            actor_type: AuditActorType::Unknown,
            id: None,
            name: None,
        },
    }
}

fn text(details: &Value, key: &str) -> Option<String> {
    details.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn diff(details: &Value) -> Vec<AuditDiffRow> {
    details
        .get("diff")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    Some(AuditDiffRow {
                        field: row.get("field")?.as_str()?.to_owned(),
                        before: row.get("before").cloned().unwrap_or(Value::Null),
                        after: row.get("after").cloned().unwrap_or(Value::Null),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn params(details: &Value) -> BTreeMap<String, String> {
    details
        .get("params")
        .and_then(Value::as_object)
        .map(|params| {
            params
                .iter()
                .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

pub fn audit_entry(row: &AuditRow) -> AuditEntry {
    AuditEntry {
        id: row.id.to_string(),
        time: timestamp(row.at),
        actor: actor(row),
        action: contract_code(&row.action).to_owned(),
        target: row.target.clone(),
        source_ip: text(&row.details, "client_address"),
        result: if FAILURE_ACTIONS.contains(&row.action.as_str()) {
            AuditResult::Fail
        } else {
            AuditResult::Ok
        },
        request_id: text(&row.details, "request_id"),
        details: AuditDetails {
            diff: diff(&row.details),
            params: params(&row.details),
        },
    }
}
