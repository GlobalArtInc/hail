mod account_order;
mod addresses;
mod admins;
mod assignments;
mod audit;
mod audit_log;
mod call;
mod common;
mod cookie;
mod csrf;
mod cursor;
mod devices;
mod fields;
mod group_members;
mod groups;
mod guard;
mod idempotency;
mod methods;
mod page;
mod policies;
mod problem;
mod request;
mod secret_calls;
mod session;
mod sign_in;
mod sip_account_update;
mod sip_account_views;
mod sip_accounts;
mod sip_check;
mod sip_check_limits;
mod sip_check_wire;
mod sip_rules;
mod sip_server_fields;
mod sip_servers;
mod user_actions;
mod user_avatar;
mod user_create;
mod user_roles;
mod user_update;
mod users;
mod validate;
mod views;
mod wire;

use std::sync::Arc;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::handler::Handler;
use axum::http::Method;
use axum::middleware;
use axum::routing::{self, MethodRouter};
use hail_proto::admin::PasswordSettings;

use tokio::sync::Semaphore;

use crate::api::{Limiter, never_cached};
use crate::avatar::MAX_INPUT_BYTES;
use crate::config::TrustedProxies;
use crate::discovery::DiscoveryState;
use crate::http::MAX_CONCURRENT_BODIES;
use crate::oauth::authorize::CONSOLE_CALLBACK_PATH;
use crate::passwords::PasswordPolicy;
use crate::passwords::method;
use crate::signin::LockoutPolicy;
use crate::signin::SigninService;
use crate::store::admin_roles::AdminRole;
use crate::tokens::TokenService;
use addresses::Addresses;

pub use audit::{AdminCleanup, CLEANUP_INTERVAL as ADMIN_CLEANUP_INTERVAL, clean_up};
pub use cookie::{ConsoleSettings, DEFAULT_COOKIE_NAME, SIGN_IN_COOKIE_NAME, SettingsError};
pub use methods::{METHOD_PATH, METHODS_PATH, ORDER_PATH};
pub use policies::{
    POLICY_GROUP_PATH, POLICY_GROUP_PREVIEW_PATH, POLICY_ORG_PATH, POLICY_ORG_PREVIEW_PATH,
    POLICY_USER_PATH, POLICY_USER_PREVIEW_PATH,
};
pub use sip_check::{CHECKED as SIP_SERVER_CHECKED, SipChecks};

pub const ADMIN_PREFIX: &str = "/api/v1/admin";
pub const SESSION_PATH: &str = "/api/v1/admin/session";
pub const SIGN_OUT_PATH: &str = "/api/v1/admin/session/sign-out";
pub const USERS_PATH: &str = "/api/v1/admin/users";
pub const USER_PATH: &str = "/api/v1/admin/users/{id}";
pub const USER_DISABLE_PATH: &str = "/api/v1/admin/users/{id}/disable";
pub const USER_ENABLE_PATH: &str = "/api/v1/admin/users/{id}/enable";
pub const USER_UNLOCK_PATH: &str = "/api/v1/admin/users/{id}/unlock";
pub const USER_RESET_PASSWORD_PATH: &str = "/api/v1/admin/users/{id}/reset-password";
pub const USER_ACCOUNT_ORDER_PATH: &str = "/api/v1/admin/users/{id}/account-order";
pub const USER_ADMIN_ROLE_PATH: &str = "/api/v1/admin/users/{id}/roles/admin";
pub const USER_AVATAR_PATH: &str = "/api/v1/admin/users/{id}/avatar";
pub const GROUPS_PATH: &str = "/api/v1/admin/groups";
pub const GROUP_PATH: &str = "/api/v1/admin/groups/{id}";
pub const GROUP_MEMBERS_PATH: &str = "/api/v1/admin/groups/{id}/members";
pub const GROUP_MEMBER_PATH: &str = "/api/v1/admin/groups/{id}/members/{user_id}";
pub const DEVICES_PATH: &str = "/api/v1/admin/devices";
pub const DEVICE_REVOKE_PATH: &str = "/api/v1/admin/devices/{id}/revoke";
pub const AUDIT_PATH: &str = "/api/v1/admin/audit";
pub const SIP_SERVERS_PATH: &str = "/api/v1/admin/sip-servers";
pub const SIP_SERVER_PATH: &str = "/api/v1/admin/sip-servers/{id}";
pub const SIP_SERVERS_CHECK_PATH: &str = "/api/v1/admin/sip-servers/check";
pub const SIP_SERVER_CHECK_PATH: &str = "/api/v1/admin/sip-servers/{id}/check";
pub const SIP_ACCOUNTS_PATH: &str = "/api/v1/admin/sip-accounts";
pub const SIP_ACCOUNT_PATH: &str = "/api/v1/admin/sip-accounts/{id}";
pub const ACCOUNT_ASSIGNMENTS_PATH: &str = "/api/v1/admin/sip-accounts/{id}/assignments";
pub const ASSIGNMENT_PATH: &str = "/api/v1/admin/assignments/{id}";
pub const SIGN_IN_PATH: &str = "/console/sign-in";
pub const CALLBACK_PATH: &str = CONSOLE_CALLBACK_PATH;
pub const CONSOLE_HOME: &str = "/console/";
const ADMIN_ROOT: &str = "/api/v1/admin/";
const OTHER_ADMIN_PATHS: &str = "/api/v1/admin/{*rest}";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permission {
    pub method: Method,
    pub path: &'static str,
    pub role: AdminRole,
}

struct AdminRoute {
    permission: Permission,
    endpoint: MethodRouter<AdminState>,
}

impl AdminRoute {
    fn new<H, T>(method: Method, path: &'static str, role: AdminRole, handler: H) -> AdminRoute
    where
        H: Handler<T, AdminState>,
        T: 'static,
    {
        let endpoint = match method {
            Method::POST => routing::post(handler),
            Method::PUT => routing::put(handler),
            Method::PATCH => routing::patch(handler),
            Method::DELETE => routing::delete(handler),
            _ => routing::get(handler),
        };
        AdminRoute {
            permission: Permission { method, path, role },
            endpoint,
        }
    }

    fn get<H, T>(path: &'static str, role: AdminRole, handler: H) -> AdminRoute
    where
        H: Handler<T, AdminState>,
        T: 'static,
    {
        AdminRoute::new(Method::GET, path, role, handler)
    }

    fn post<H, T>(path: &'static str, role: AdminRole, handler: H) -> AdminRoute
    where
        H: Handler<T, AdminState>,
        T: 'static,
    {
        AdminRoute::new(Method::POST, path, role, handler)
    }

    fn put<H, T>(path: &'static str, role: AdminRole, handler: H) -> AdminRoute
    where
        H: Handler<T, AdminState>,
        T: 'static,
    {
        AdminRoute::new(Method::PUT, path, role, handler)
    }

    fn patch<H, T>(path: &'static str, role: AdminRole, handler: H) -> AdminRoute
    where
        H: Handler<T, AdminState>,
        T: 'static,
    {
        AdminRoute::new(Method::PATCH, path, role, handler)
    }

    fn delete<H, T>(path: &'static str, role: AdminRole, handler: H) -> AdminRoute
    where
        H: Handler<T, AdminState>,
        T: 'static,
    {
        AdminRoute::new(Method::DELETE, path, role, handler)
    }

    fn body_limit(self, bytes: usize) -> AdminRoute {
        AdminRoute {
            permission: self.permission,
            endpoint: self.endpoint.layer(DefaultBodyLimit::max(bytes)),
        }
    }
}

fn table() -> Vec<AdminRoute> {
    let admin = AdminRole::Admin;
    vec![
        AdminRoute::get(SESSION_PATH, admin, session::show),
        AdminRoute::post(SIGN_OUT_PATH, admin, session::sign_out),
        AdminRoute::get(USERS_PATH, admin, users::list),
        AdminRoute::post(USERS_PATH, admin, user_create::create),
        AdminRoute::get(USER_PATH, admin, users::show),
        AdminRoute::new(Method::PATCH, USER_PATH, admin, user_update::update),
        AdminRoute::post(USER_DISABLE_PATH, admin, user_actions::disable),
        AdminRoute::post(USER_ENABLE_PATH, admin, user_actions::enable),
        AdminRoute::post(USER_UNLOCK_PATH, admin, user_actions::unlock),
        AdminRoute::post(
            USER_RESET_PASSWORD_PATH,
            admin,
            user_actions::reset_password,
        ),
        AdminRoute::put(USER_ACCOUNT_ORDER_PATH, admin, account_order::set),
        AdminRoute::put(USER_ADMIN_ROLE_PATH, admin, user_roles::grant),
        AdminRoute::delete(USER_ADMIN_ROLE_PATH, admin, user_roles::revoke),
        AdminRoute::get(USER_AVATAR_PATH, admin, user_avatar::show),
        AdminRoute::put(USER_AVATAR_PATH, admin, user_avatar::upload).body_limit(MAX_INPUT_BYTES),
        AdminRoute::delete(USER_AVATAR_PATH, admin, user_avatar::clear),
        AdminRoute::get(GROUPS_PATH, admin, groups::list),
        AdminRoute::post(GROUPS_PATH, admin, groups::create),
        AdminRoute::get(GROUP_PATH, admin, groups::show),
        AdminRoute::new(Method::PATCH, GROUP_PATH, admin, groups::update),
        AdminRoute::new(Method::DELETE, GROUP_PATH, admin, groups::delete),
        AdminRoute::get(GROUP_MEMBERS_PATH, admin, group_members::list),
        AdminRoute::new(Method::PUT, GROUP_MEMBER_PATH, admin, group_members::add),
        AdminRoute::new(
            Method::DELETE,
            GROUP_MEMBER_PATH,
            admin,
            group_members::remove,
        ),
        AdminRoute::get(DEVICES_PATH, admin, devices::list),
        AdminRoute::post(DEVICE_REVOKE_PATH, admin, devices::revoke),
        AdminRoute::get(AUDIT_PATH, admin, audit::list),
        AdminRoute::get(SIP_SERVERS_PATH, admin, sip_servers::list),
        AdminRoute::post(SIP_SERVERS_PATH, admin, sip_servers::create),
        AdminRoute::get(SIP_SERVER_PATH, admin, sip_servers::show),
        AdminRoute::put(SIP_SERVER_PATH, admin, sip_servers::replace),
        AdminRoute::delete(SIP_SERVER_PATH, admin, sip_servers::remove),
        AdminRoute::post(SIP_SERVERS_CHECK_PATH, admin, sip_check::check_settings),
        AdminRoute::post(SIP_SERVER_CHECK_PATH, admin, sip_check::check_saved),
        AdminRoute::get(SIP_ACCOUNTS_PATH, admin, sip_account_views::list),
        AdminRoute::post(SIP_ACCOUNTS_PATH, admin, sip_accounts::create),
        AdminRoute::get(SIP_ACCOUNT_PATH, admin, sip_account_views::show),
        AdminRoute::put(SIP_ACCOUNT_PATH, admin, sip_account_update::replace),
        AdminRoute::delete(SIP_ACCOUNT_PATH, admin, sip_accounts::remove),
        AdminRoute::post(ACCOUNT_ASSIGNMENTS_PATH, admin, assignments::create),
        AdminRoute::patch(ASSIGNMENT_PATH, admin, assignments::update),
        AdminRoute::delete(ASSIGNMENT_PATH, admin, assignments::remove),
        AdminRoute::get(POLICY_ORG_PATH, admin, policies::get_org),
        AdminRoute::put(POLICY_ORG_PATH, admin, policies::put_org),
        AdminRoute::post(POLICY_ORG_PREVIEW_PATH, admin, policies::preview_org),
        AdminRoute::get(POLICY_GROUP_PATH, admin, policies::get_group),
        AdminRoute::put(POLICY_GROUP_PATH, admin, policies::put_group),
        AdminRoute::post(POLICY_GROUP_PREVIEW_PATH, admin, policies::preview_group),
        AdminRoute::get(POLICY_USER_PATH, admin, policies::get_user),
        AdminRoute::put(POLICY_USER_PATH, admin, policies::put_user),
        AdminRoute::post(POLICY_USER_PREVIEW_PATH, admin, policies::preview_user),
        AdminRoute::get(METHODS_PATH, admin, methods::list),
        AdminRoute::put(ORDER_PATH, admin, methods::order),
        AdminRoute::patch(METHOD_PATH, admin, methods::update),
    ]
}

pub fn permissions() -> Vec<Permission> {
    table().into_iter().map(|route| route.permission).collect()
}

#[derive(Clone)]
pub struct AdminServices {
    signin: Option<SigninService>,
    readers: Arc<Semaphore>,
    trusted_proxies: Arc<TrustedProxies>,
}

impl AdminServices {
    pub fn new(
        signin: Option<SigninService>,
        readers: Arc<Semaphore>,
        trusted_proxies: Arc<TrustedProxies>,
    ) -> AdminServices {
        AdminServices {
            signin,
            readers,
            trusted_proxies,
        }
    }
}

impl Default for AdminServices {
    fn default() -> AdminServices {
        AdminServices::new(
            None,
            Arc::new(Semaphore::new(MAX_CONCURRENT_BODIES)),
            Arc::new(TrustedProxies::default()),
        )
    }
}

#[derive(Clone)]
pub struct AdminState {
    tokens: TokenService,
    services: AdminServices,
    settings: Arc<ConsoleSettings>,
    permissions: Arc<[Permission]>,
    origin: Arc<str>,
    callback_url: Arc<str>,
    sign_in_url: Arc<str>,
    organisation_name: Arc<str>,
    server_address: Arc<str>,
    dev_mode: bool,
    password_defaults: PasswordSettings,
    avatar_uploads: Arc<Limiter>,
}

impl AdminState {
    fn required_role(&self, method: &Method, path: Option<&str>) -> AdminRole {
        let method = if *method == Method::HEAD {
            &Method::GET
        } else {
            method
        };
        self.permissions
            .iter()
            .find(|permission| permission.method == *method && Some(permission.path) == path)
            .map_or(AdminRole::Admin, |permission| permission.role)
    }
}

#[derive(Clone)]
pub struct Console {
    state: AdminState,
}

impl Console {
    pub fn new(
        tokens: TokenService,
        discovery: &DiscoveryState,
        settings: ConsoleSettings,
    ) -> Console {
        let addresses = Addresses::of(&discovery.config.issuer);
        let state = AdminState {
            tokens,
            settings: Arc::new(settings),
            permissions: permissions().into(),
            callback_url: addresses.callback_url.into(),
            sign_in_url: addresses.sign_in_url.into(),
            origin: addresses.origin.into(),
            organisation_name: discovery.config.name.as_str().into(),
            server_address: addresses.server_address.into(),
            dev_mode: discovery.dev_mode.0,
            services: AdminServices::default(),
            password_defaults: method::defaults(
                &PasswordPolicy::default(),
                &LockoutPolicy::default(),
            ),
            avatar_uploads: Arc::new(Limiter::new(
                user_avatar::UPLOADS_PER_MINUTE,
                user_avatar::TRACKED_ADMINISTRATORS,
            )),
        };
        Console { state }
    }

    pub fn with_services(mut self, services: AdminServices) -> Console {
        self.state.services = services;
        self
    }

    pub fn with_password_defaults(
        mut self,
        policy: &PasswordPolicy,
        lockout: &LockoutPolicy,
    ) -> Console {
        self.state.password_defaults = method::defaults(policy, lockout);
        self
    }

    pub fn routes<S>(&self) -> Router<S>
    where
        S: Clone + Send + Sync + 'static,
    {
        let mut admin = Router::new();
        for route in table() {
            admin = admin.route(route.permission.path, route.endpoint);
        }
        let admin = admin
            .route(ADMIN_PREFIX, routing::any(session::not_found))
            .route(ADMIN_ROOT, routing::any(session::not_found))
            .route(OTHER_ADMIN_PATHS, routing::any(session::not_found))
            .with_state(self.state.clone());
        let sign_in = Router::new()
            .route(SIGN_IN_PATH, routing::get(sign_in::start))
            .route(
                CALLBACK_PATH,
                routing::get(sign_in::finish).head(sign_in::refuse_head),
            )
            .layer(middleware::map_response(never_cached))
            .with_state(self.state.clone());
        admin.merge(sign_in)
    }

    pub fn guard<S>(self, app: Router<S>) -> Router<S>
    where
        S: Clone + Send + Sync + 'static,
    {
        app.layer(middleware::from_fn_with_state(self.state, guard::require))
    }
}
