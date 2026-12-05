mod cookie;
mod csrf;
mod guard;
mod problem;
mod session;
mod sign_in;

use std::sync::Arc;

use axum::Router;
use axum::handler::Handler;
use axum::http::Method;
use axum::middleware;
use axum::routing::{self, MethodRouter};

use crate::api::never_cached;
use crate::discovery::DiscoveryState;
use crate::store::admin_roles::AdminRole;
use crate::tokens::TokenService;

pub use cookie::{ConsoleSettings, DEFAULT_COOKIE_NAME, SIGN_IN_COOKIE_NAME, SettingsError};

pub const ADMIN_PREFIX: &str = "/api/v1/admin";
pub const SESSION_PATH: &str = "/api/v1/admin/session";
pub const SIGN_OUT_PATH: &str = "/api/v1/admin/session/sign-out";
pub const USERS_PATH: &str = "/api/v1/admin/users";
pub const SIGN_IN_PATH: &str = "/console/sign-in";
pub const CALLBACK_PATH: &str = "/console/callback";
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
    fn get<H, T>(path: &'static str, role: AdminRole, handler: H) -> AdminRoute
    where
        H: Handler<T, AdminState>,
        T: 'static,
    {
        AdminRoute {
            permission: Permission {
                method: Method::GET,
                path,
                role,
            },
            endpoint: routing::get(handler),
        }
    }

    fn post<H, T>(path: &'static str, role: AdminRole, handler: H) -> AdminRoute
    where
        H: Handler<T, AdminState>,
        T: 'static,
    {
        AdminRoute {
            permission: Permission {
                method: Method::POST,
                path,
                role,
            },
            endpoint: routing::post(handler),
        }
    }
}

fn table() -> Vec<AdminRoute> {
    vec![
        AdminRoute::get(SESSION_PATH, AdminRole::Admin, session::show),
        AdminRoute::post(SIGN_OUT_PATH, AdminRole::Admin, session::sign_out),
        AdminRoute::get(USERS_PATH, AdminRole::Admin, session::not_implemented),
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
        let issuer = discovery.config.issuer.url();
        let origin = issuer.origin().ascii_serialization();
        let host = issuer.host_str().unwrap_or_default();
        let server_address = match issuer.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        };
        let state = AdminState {
            tokens,
            settings: Arc::new(settings),
            permissions: permissions().into(),
            callback_url: format!("{origin}{CALLBACK_PATH}").into(),
            sign_in_url: format!("{origin}{SIGN_IN_PATH}").into(),
            origin: origin.into(),
            organisation_name: discovery.config.name.as_str().into(),
            server_address: server_address.into(),
            dev_mode: discovery.dev_mode.0,
        };
        Console { state }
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
