mod addresses;
mod cookie;
mod csrf;
mod guard;
mod methods;
mod policies;
mod problem;
mod request;
mod session;
mod sign_in;

use std::sync::Arc;

use axum::Router;
use axum::handler::Handler;
use axum::http::Method;
use axum::middleware;
use axum::routing::{self, MethodRouter};
use hail_proto::admin::PasswordSettings;

use crate::api::never_cached;
use crate::discovery::DiscoveryState;
use crate::oauth::authorize::CONSOLE_CALLBACK_PATH;
use crate::passwords::PasswordPolicy;
use crate::passwords::method;
use crate::signin::LockoutPolicy;
use crate::store::admin_roles::AdminRole;
use crate::tokens::TokenService;
use addresses::Addresses;

pub use cookie::{ConsoleSettings, DEFAULT_COOKIE_NAME, SIGN_IN_COOKIE_NAME, SettingsError};
pub use methods::{METHOD_PATH, METHODS_PATH, ORDER_PATH};
pub use policies::{
    GROUP_PATH, GROUP_PREVIEW_PATH, ORG_PATH, ORG_PREVIEW_PATH, USER_PATH, USER_PREVIEW_PATH,
};
pub use request::MAX_BODY_BYTES;

pub const ADMIN_PREFIX: &str = "/api/v1/admin";
pub const SESSION_PATH: &str = "/api/v1/admin/session";
pub const SIGN_OUT_PATH: &str = "/api/v1/admin/session/sign-out";
pub const USERS_PATH: &str = "/api/v1/admin/users";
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
    fn new(
        method: Method,
        path: &'static str,
        role: AdminRole,
        endpoint: MethodRouter<AdminState>,
    ) -> AdminRoute {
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
        AdminRoute::new(Method::GET, path, role, routing::get(handler))
    }

    fn post<H, T>(path: &'static str, role: AdminRole, handler: H) -> AdminRoute
    where
        H: Handler<T, AdminState>,
        T: 'static,
    {
        AdminRoute::new(Method::POST, path, role, routing::post(handler))
    }

    fn put<H, T>(path: &'static str, role: AdminRole, handler: H) -> AdminRoute
    where
        H: Handler<T, AdminState>,
        T: 'static,
    {
        AdminRoute::new(Method::PUT, path, role, routing::put(handler))
    }

    fn patch<H, T>(path: &'static str, role: AdminRole, handler: H) -> AdminRoute
    where
        H: Handler<T, AdminState>,
        T: 'static,
    {
        AdminRoute::new(Method::PATCH, path, role, routing::patch(handler))
    }
}

fn table() -> Vec<AdminRoute> {
    let admin = AdminRole::Admin;
    vec![
        AdminRoute::get(SESSION_PATH, admin, session::show),
        AdminRoute::post(SIGN_OUT_PATH, admin, session::sign_out),
        AdminRoute::get(USERS_PATH, admin, session::not_implemented),
        AdminRoute::get(ORG_PATH, admin, policies::get_org),
        AdminRoute::put(ORG_PATH, admin, policies::put_org),
        AdminRoute::post(ORG_PREVIEW_PATH, admin, policies::preview_org),
        AdminRoute::get(GROUP_PATH, admin, policies::get_group),
        AdminRoute::put(GROUP_PATH, admin, policies::put_group),
        AdminRoute::post(GROUP_PREVIEW_PATH, admin, policies::preview_group),
        AdminRoute::get(USER_PATH, admin, policies::get_user),
        AdminRoute::put(USER_PATH, admin, policies::put_user),
        AdminRoute::post(USER_PREVIEW_PATH, admin, policies::preview_user),
        AdminRoute::get(METHODS_PATH, admin, methods::list),
        AdminRoute::put(ORDER_PATH, admin, methods::order),
        AdminRoute::patch(METHOD_PATH, admin, methods::update),
    ]
}

pub fn permissions() -> Vec<Permission> {
    table().into_iter().map(|route| route.permission).collect()
}

#[derive(Clone)]
pub struct AdminState {
    tokens: TokenService,
    settings: Arc<ConsoleSettings>,
    permissions: Arc<[Permission]>,
    origin: Arc<str>,
    callback_url: Arc<str>,
    sign_in_url: Arc<str>,
    organisation_name: Arc<str>,
    server_address: Arc<str>,
    dev_mode: bool,
    password_defaults: PasswordSettings,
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
            password_defaults: method::defaults(
                &PasswordPolicy::default(),
                &LockoutPolicy::default(),
            ),
        };
        Console { state }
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
