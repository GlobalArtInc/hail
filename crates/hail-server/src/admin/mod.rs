mod addresses;
mod audit;
mod audit_log;
mod common;
mod cookie;
mod csrf;
mod cursor;
mod devices;
mod group_members;
mod groups;
mod guard;
mod idempotency;
mod problem;
mod request;
mod session;
mod sign_in;
mod user_actions;
mod user_create;
mod user_update;
mod users;
mod validate;
mod views;

use std::sync::Arc;

use axum::Router;
use axum::handler::Handler;
use axum::http::Method;
use axum::middleware;
use axum::routing::{self, MethodRouter};

use tokio::sync::Semaphore;

use crate::api::never_cached;
use crate::config::TrustedProxies;
use crate::discovery::DiscoveryState;
use crate::http::MAX_CONCURRENT_BODIES;
use crate::oauth::authorize::CONSOLE_CALLBACK_PATH;
use crate::signin::SigninService;
use crate::store::admin_roles::AdminRole;
use crate::tokens::TokenService;
use addresses::Addresses;

pub use audit::{AdminCleanup, CLEANUP_INTERVAL as ADMIN_CLEANUP_INTERVAL, clean_up};
pub use cookie::{ConsoleSettings, DEFAULT_COOKIE_NAME, SIGN_IN_COOKIE_NAME, SettingsError};

pub const ADMIN_PREFIX: &str = "/api/v1/admin";
pub const SESSION_PATH: &str = "/api/v1/admin/session";
pub const SIGN_OUT_PATH: &str = "/api/v1/admin/session/sign-out";
pub const USERS_PATH: &str = "/api/v1/admin/users";
pub const USER_PATH: &str = "/api/v1/admin/users/{id}";
pub const USER_DISABLE_PATH: &str = "/api/v1/admin/users/{id}/disable";
pub const USER_ENABLE_PATH: &str = "/api/v1/admin/users/{id}/enable";
pub const USER_UNLOCK_PATH: &str = "/api/v1/admin/users/{id}/unlock";
pub const USER_RESET_PASSWORD_PATH: &str = "/api/v1/admin/users/{id}/reset-password";
pub const GROUPS_PATH: &str = "/api/v1/admin/groups";
pub const GROUP_PATH: &str = "/api/v1/admin/groups/{id}";
pub const GROUP_MEMBERS_PATH: &str = "/api/v1/admin/groups/{id}/members";
pub const GROUP_MEMBER_PATH: &str = "/api/v1/admin/groups/{id}/members/{user_id}";
pub const DEVICES_PATH: &str = "/api/v1/admin/devices";
pub const DEVICE_REVOKE_PATH: &str = "/api/v1/admin/devices/{id}/revoke";
pub const AUDIT_PATH: &str = "/api/v1/admin/audit";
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
        };
        Console { state }
    }

    pub fn with_services(mut self, services: AdminServices) -> Console {
        self.state.services = services;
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
