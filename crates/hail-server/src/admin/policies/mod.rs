mod input;
mod stored;
#[cfg(test)]
mod tests;
mod view;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use hail_proto::admin::{PolicyKey, PolicyLayer as LayerBody, PolicyScope};
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::AdminState;
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::wire::{
    DiffRow, admin_event, etag, if_match, json_body, json_response, require_if_match, store_problem,
};
use crate::profile::{GroupLayer, LayerSource, PolicyLayer, PolicyLayers, layers_from};
use crate::store::policies::{self, PolicyScope as StoredScope};
use crate::store::{OrgScope, StoreError, audit, groups, users};
use input::{LayerDraft, from_stored, parse_layer, value_of};
use stored::{combine, unchanged};
use view::{Names, view};

pub const POLICY_ORG_PATH: &str = "/api/v1/admin/policies/org";
pub const POLICY_GROUP_PATH: &str = "/api/v1/admin/policies/groups/{id}";
pub const POLICY_USER_PATH: &str = "/api/v1/admin/policies/users/{id}";
pub const POLICY_ORG_PREVIEW_PATH: &str = "/api/v1/admin/policies/org/preview";
pub const POLICY_GROUP_PREVIEW_PATH: &str = "/api/v1/admin/policies/groups/{id}/preview";
pub const POLICY_USER_PREVIEW_PATH: &str = "/api/v1/admin/policies/users/{id}/preview";
const POLICY_UPDATED: &str = "policy.updated";
const SNAPSHOT: &str = "begin isolation level repeatable read read only";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Org,
    Group(Uuid),
    User(Uuid),
}

impl Target {
    fn stored(self) -> StoredScope {
        match self {
            Target::Org => StoredScope::Org,
            Target::Group(id) => StoredScope::Group(id),
            Target::User(id) => StoredScope::User(id),
        }
    }

    fn source(self) -> LayerSource {
        match self {
            Target::Org => LayerSource::Org,
            Target::Group(id) => LayerSource::Group(id),
            Target::User(_) => LayerSource::User,
        }
    }

    fn label(self) -> String {
        match self {
            Target::Org => "org".to_owned(),
            Target::Group(id) => format!("group:{id}"),
            Target::User(id) => format!("user:{id}"),
        }
    }
}

struct Resolved {
    target: Target,
    name: String,
    org_id: Uuid,
}

impl Resolved {
    fn etag(&self, version: i64) -> String {
        match self.target {
            Target::Org => etag("policy_org", self.org_id, version),
            Target::Group(id) => etag("policy_group", id, version),
            Target::User(id) => etag("policy_user", id, version),
        }
    }

    fn scope(&self) -> PolicyScope {
        match self.target {
            Target::Org => PolicyScope::Org,
            Target::Group(id) => PolicyScope::Group {
                id: id.to_string(),
                name: self.name.clone(),
            },
            Target::User(id) => PolicyScope::User {
                id: id.to_string(),
                name: self.name.clone(),
            },
        }
    }
}

fn parse_id(raw: &str, make: fn(Uuid) -> Target) -> Option<Target> {
    Uuid::try_parse(raw).ok().map(make)
}

async fn resolve(
    connection: &mut PgConnection,
    scope: &OrgScope,
    target: Target,
) -> Result<Option<Resolved>, StoreError> {
    let name = match target {
        Target::Org => Some(String::new()),
        Target::Group(id) => groups::find_by_id(&mut *connection, scope, id)
            .await?
            .map(|group| group.name),
        Target::User(id) => users::find_by_id(&mut *connection, scope, id)
            .await?
            .map(|user| user.display_name.unwrap_or(user.email)),
    };
    Ok(name.map(|name| Resolved {
        target,
        name,
        org_id: scope.org_id(),
    }))
}

async fn upper_layers(
    connection: &mut PgConnection,
    scope: &OrgScope,
    target: Target,
) -> Result<PolicyLayers, StoreError> {
    match target {
        Target::Org => Ok(PolicyLayers::default()),
        Target::Group(_) => {
            let org = policies::find(&mut *connection, scope, StoredScope::Org).await?;
            Ok(PolicyLayers {
                org: org.map(|policy| PolicyLayer {
                    settings: policy.settings,
                    locked_keys: policy.locked_keys,
                }),
                ..PolicyLayers::default()
            })
        }
        Target::User(id) => {
            let stored = policies::layers_for_user(&mut *connection, scope, id).await?;
            let mut layers = layers_from(stored)?;
            layers.user = None;
            Ok(layers)
        }
    }
}

fn lifetime_days(state: &AdminState) -> u32 {
    u32::try_from(state.tokens.settings().session_lifetime.whole_days()).unwrap_or(u32::MAX)
}

fn layer_body(
    resolved: &Resolved,
    mut layers: PolicyLayers,
    own_stored: PolicyLayer,
    version: i64,
    lifetime_days: u32,
) -> LayerBody {
    let own = from_stored(&own_stored.settings, &own_stored.locked_keys);
    let mut names = Names {
        groups: layers
            .groups
            .iter()
            .map(|group| (group.id, group.name.clone()))
            .collect(),
        user: None,
    };
    match resolved.target {
        Target::Org => layers.org = Some(own_stored),
        Target::Group(id) => {
            names.groups.insert(id, resolved.name.clone());
            layers.groups.push(GroupLayer {
                id,
                name: resolved.name.clone(),
                layer: own_stored,
            });
        }
        Target::User(id) => {
            names.user = Some((id, resolved.name.clone()));
            layers.user = Some(own_stored);
        }
    }
    let computed = view(&layers, &names, resolved.target.source(), lifetime_days);
    LayerBody {
        scope: resolved.scope(),
        locked_keys: own.locked_keys(),
        settings: own.settings,
        effective: computed.effective,
        ignored: computed.ignored,
        etag: resolved.etag(version),
    }
}

enum Outcome {
    Done(Box<LayerBody>),
    Refused(Problem<'static>),
}

fn answer(request_id: RequestId, result: Result<Outcome, StoreError>, what: &str) -> Response {
    match result {
        Ok(Outcome::Done(layer)) => {
            let etag = layer.etag.clone();
            json_response(StatusCode::OK, layer.as_ref(), Some(&etag), request_id)
        }
        Ok(Outcome::Refused(problem)) => problem.respond(request_id),
        Err(error) => store_problem(request_id, &error, what),
    }
}

async fn read_layer(
    state: &AdminState,
    scope: &OrgScope,
    target: Target,
    draft: Option<&Map<String, Value>>,
) -> Result<Outcome, StoreError> {
    let mut tx = state.tokens.pool().begin_with(SNAPSHOT).await?;
    let Some(resolved) = resolve(&mut tx, scope, target).await? else {
        return Ok(Outcome::Refused(Problem::not_found()));
    };
    let draft = match draft.map(parse_layer).transpose() {
        Ok(draft) => draft,
        Err(errors) => return Ok(Outcome::Refused(Problem::validation(errors))),
    };
    let stored = policies::find(&mut *tx, scope, target.stored()).await?;
    let layers = upper_layers(&mut tx, scope, target).await?;
    tx.commit().await?;
    let version = stored.as_ref().map_or(0, |policy| policy.version);
    let current = stored.map_or_else(
        || PolicyLayer {
            settings: json!({}),
            locked_keys: Vec::new(),
        },
        |policy| PolicyLayer {
            settings: policy.settings,
            locked_keys: policy.locked_keys,
        },
    );
    let own_stored = match &draft {
        Some(draft) => combine(&current, draft),
        None => current,
    };
    let body = layer_body(&resolved, layers, own_stored, version, lifetime_days(state));
    Ok(Outcome::Done(Box::new(body)))
}

fn diff(before: &LayerDraft, after: &LayerDraft) -> Vec<DiffRow> {
    let mut rows: Vec<DiffRow> = PolicyKey::ALL
        .into_iter()
        .filter_map(|key| {
            let old = value_of(&before.settings, key);
            let new = value_of(&after.settings, key);
            (old != new).then(|| DiffRow {
                field: key.as_str().to_owned(),
                before: old,
                after: new,
            })
        })
        .collect();
    if before.locked != after.locked {
        let names = |draft: &LayerDraft| -> Value {
            draft
                .locked
                .iter()
                .map(|key| Value::from(key.as_str()))
                .collect()
        };
        rows.push(DiffRow {
            field: "locked_keys".to_owned(),
            before: names(before),
            after: names(after),
        });
    }
    rows
}

async fn write_layer(
    state: &AdminState,
    context: &AdminContext,
    request_id: RequestId,
    target: Target,
    headers: &HeaderMap,
    body: &Map<String, Value>,
) -> Result<Outcome, StoreError> {
    let scope = &context.scope;
    let mut tx = state.tokens.pool().begin().await?;
    let Some(resolved) = resolve(&mut tx, scope, target).await? else {
        return Ok(Outcome::Refused(Problem::not_found()));
    };
    let current = match policies::lock_for_write(&mut tx, scope, target.stored()).await {
        Ok(current) => current,
        Err(StoreError::Reference { .. }) => return Ok(Outcome::Refused(Problem::not_found())),
        Err(error) => return Err(error),
    };
    if let Err(problem) = if_match(headers, &resolved.etag(current.version)) {
        return Ok(Outcome::Refused(problem));
    }
    let draft = match parse_layer(body) {
        Ok(draft) => draft,
        Err(errors) => return Ok(Outcome::Refused(Problem::validation(errors))),
    };
    let before = PolicyLayer {
        settings: current.settings,
        locked_keys: current.locked_keys,
    };
    let next = combine(&before, &draft);
    let days = lifetime_days(state);
    if unchanged(&before, &next) {
        let layers = upper_layers(&mut tx, scope, target).await?;
        tx.rollback().await?;
        let body = layer_body(&resolved, layers, before, current.version, days);
        return Ok(Outcome::Done(Box::new(body)));
    }
    let saved = policies::replace(
        &mut tx,
        scope,
        current.id,
        &next.settings,
        &next.locked_keys,
    )
    .await?;
    let event = admin_event(
        context,
        request_id,
        POLICY_UPDATED,
        format!("policy:{}", target.label()),
        diff(
            &from_stored(&before.settings, &before.locked_keys),
            &from_stored(&saved.settings, &saved.locked_keys),
        ),
        json!({}),
    );
    audit::append(&mut *tx, scope, &event).await?;
    let layers = upper_layers(&mut tx, scope, target).await?;
    let own_stored = PolicyLayer {
        settings: saved.settings,
        locked_keys: saved.locked_keys,
    };
    let body = layer_body(&resolved, layers, own_stored, saved.version, days);
    tx.commit().await?;
    Ok(Outcome::Done(Box::new(body)))
}

async fn show(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    target: Option<Target>,
) -> Response {
    let Some(target) = target else {
        return Problem::not_found().respond(request_id);
    };
    answer(
        request_id,
        read_layer(state, &context.scope, target, None).await,
        "read a policy layer",
    )
}

async fn object_of(
    headers: &HeaderMap,
    body: Body,
) -> Result<Map<String, Value>, Problem<'static>> {
    match json_body(headers, body).await? {
        Value::Object(map) => Ok(map),
        _ => Err(Problem::bad_request("The body must be a JSON object")),
    }
}

async fn preview(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    target: Option<Target>,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    let draft = match object_of(headers, body).await {
        Ok(draft) => draft,
        Err(problem) => return problem.respond(request_id),
    };
    let Some(target) = target else {
        return Problem::not_found().respond(request_id);
    };
    answer(
        request_id,
        read_layer(state, &context.scope, target, Some(&draft)).await,
        "preview a policy layer",
    )
}

async fn save(
    state: &AdminState,
    request_id: RequestId,
    context: &AdminContext,
    target: Option<Target>,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    if let Err(problem) = require_if_match(headers) {
        return problem.respond(request_id);
    }
    let draft = match object_of(headers, body).await {
        Ok(draft) => draft,
        Err(problem) => return problem.respond(request_id),
    };
    let Some(target) = target else {
        return Problem::not_found().respond(request_id);
    };
    answer(
        request_id,
        write_layer(state, context, request_id, target, headers, &draft).await,
        "save a policy layer",
    )
}

pub async fn get_org(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
) -> Response {
    show(&state, request_id, &context, Some(Target::Org)).await
}

pub async fn get_group(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
) -> Response {
    show(&state, request_id, &context, parse_id(&id, Target::Group)).await
}

pub async fn get_user(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
) -> Response {
    show(&state, request_id, &context, parse_id(&id, Target::User)).await
}

pub async fn put_org(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    headers: HeaderMap,
    body: Body,
) -> Response {
    save(
        &state,
        request_id,
        &context,
        Some(Target::Org),
        &headers,
        body,
    )
    .await
}

pub async fn put_group(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let target = parse_id(&id, Target::Group);
    save(&state, request_id, &context, target, &headers, body).await
}

pub async fn put_user(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let target = parse_id(&id, Target::User);
    save(&state, request_id, &context, target, &headers, body).await
}

pub async fn preview_org(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    headers: HeaderMap,
    body: Body,
) -> Response {
    preview(
        &state,
        request_id,
        &context,
        Some(Target::Org),
        &headers,
        body,
    )
    .await
}

pub async fn preview_group(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let target = parse_id(&id, Target::Group);
    preview(&state, request_id, &context, target, &headers, body).await
}

pub async fn preview_user(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let target = parse_id(&id, Target::User);
    preview(&state, request_id, &context, target, &headers, body).await
}
