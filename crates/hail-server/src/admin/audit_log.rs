use std::net::IpAddr;

use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::problem::RequestId;
use crate::store::audit::{self, AuditActor, NewAuditEvent};
use crate::store::{OrgScope, StoreError};

pub const USER_CREATED: &str = crate::bootstrap::USER_CREATED;
pub const USER_UPDATED: &str = "user.updated";
pub const USER_DISABLED: &str = "user.disabled";
pub const USER_ENABLED: &str = "user.enabled";
pub const USER_UNLOCKED: &str = "user.unlocked";
pub const USER_ROLE_GRANTED: &str = "user.role_granted";
pub const USER_ROLE_REVOKED: &str = "user.role_revoked";
pub const USER_AVATAR_SET: &str = "user.avatar_set";
pub const USER_AVATAR_CLEARED: &str = "user.avatar_cleared";
pub const ACCOUNT_ORDER_UPDATED: &str = "account_order.updated";
pub const GROUP_CREATED: &str = "group.created";
pub const GROUP_UPDATED: &str = "group.updated";
pub const GROUP_DELETED: &str = "group.deleted";
pub const GROUP_MEMBER_ADDED: &str = "group.member_added";
pub const GROUP_MEMBER_REMOVED: &str = "group.member_removed";
pub const DEVICE_REVOKED: &str = "device.revoked";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actor {
    pub user_id: Uuid,
    pub request_id: RequestId,
    pub address: Option<IpAddr>,
}

impl Actor {
    pub fn context(&self) -> Map<String, Value> {
        let mut context = Map::new();
        context.insert(
            "request_id".to_owned(),
            Value::String(self.request_id.to_string()),
        );
        if let Some(address) = self.address {
            context.insert(
                "client_address".to_owned(),
                Value::String(address.to_string()),
            );
        }
        context
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub action: &'static str,
    pub target: String,
    pub diff: Vec<(&'static str, Value, Value)>,
    pub params: Vec<(&'static str, String)>,
    pub extra: Vec<(&'static str, Value)>,
}

impl Change {
    pub fn new(action: &'static str, target: String) -> Change {
        Change {
            action,
            target,
            diff: Vec::new(),
            params: Vec::new(),
            extra: Vec::new(),
        }
    }

    pub fn param(mut self, name: &'static str, value: impl Into<String>) -> Change {
        self.params.push((name, value.into()));
        self
    }

    pub fn field(mut self, name: &'static str, before: Value, after: Value) -> Change {
        if before != after {
            self.diff.push((name, before, after));
        }
        self
    }

    pub fn extra(mut self, name: &'static str, value: Value) -> Change {
        self.extra.push((name, value));
        self
    }
}

pub fn user_target(id: Uuid) -> String {
    format!("user:{id}")
}

pub fn group_target(id: Uuid) -> String {
    format!("group:{id}")
}

pub fn device_target(id: Uuid) -> String {
    format!("device:{id}")
}

pub async fn record(
    connection: &mut PgConnection,
    scope: &OrgScope,
    actor: &Actor,
    change: Change,
) -> Result<(), StoreError> {
    let mut details = actor.context();
    let diff: Vec<Value> = change
        .diff
        .into_iter()
        .map(|(field, before, after)| json!({"field": field, "before": before, "after": after}))
        .collect();
    let params: Map<String, Value> = change
        .params
        .into_iter()
        .map(|(name, value)| (name.to_owned(), Value::String(value)))
        .collect();
    for (name, value) in change.extra {
        details.insert(name.to_owned(), value);
    }
    details.insert("diff".to_owned(), Value::Array(diff));
    details.insert("params".to_owned(), Value::Object(params));
    audit::append(
        connection,
        scope,
        &NewAuditEvent {
            actor: AuditActor::User(actor.user_id).to_string(),
            action: change.action.to_owned(),
            target: Some(change.target),
            details: Value::Object(details),
        },
    )
    .await?;
    Ok(())
}
