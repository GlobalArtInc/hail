mod admin;
mod audit;
mod avatars;
mod push;
mod signin;

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use hail_proto::discovery::Issuer;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, de};
use sqlx::postgres::PgConnectOptions;
use tracing::level_filters::LevelFilter;
use url::Url;
use zeroize::Zeroizing;

pub use admin::AdminConfig;
pub use audit::AuditConfig;
pub use avatars::AvatarsConfig;
pub use push::{DirectPush, PushConfig};
pub use signin::SigninConfig;

pub const ENV_PREFIX: &str = "HAIL_";

const DEFAULT_LISTEN: &str = "127.0.0.1:8080";
const DEFAULT_MAX_CONNECTIONS: u32 = 10;
const DEFAULT_SHUTDOWN_TIMEOUT_SECS: u64 = 30;
const DEFAULT_DRAIN_SECS: u64 = 5;
const DEFAULT_MIN_CLIENT_VERSION: &str = "1.0.0";
const DEFAULT_SERVER_NAME: &str = "Hail";
const MAX_NAME_CHARS: usize = 100;
const MAX_LOGO_CHARS: usize = 2048;
const DEFAULT_ORGANISATION_SLUG: &str = "default";
const MAX_SLUG_CHARS: usize = 63;
const DEFAULT_ACCESS_TTL_SECS: u64 = 600;
const DEFAULT_REFRESH_TTL_SECS: u64 = 30 * 24 * 3600;
const DEFAULT_SIGNING_KEY_ROTATION_DAYS: u64 = 30;
const DEFAULT_FAILED_ATTEMPTS_PER_MINUTE: u32 = 30;
const DEFAULT_REQUESTS_PER_MINUTE: u32 = 600;
const ACCESS_TTL_SECS: RangeInclusive<u64> = 60..=3600;
const REFRESH_TTL_SECS: RangeInclusive<u64> = 3600..=180 * 24 * 3600;
const SIGNING_KEY_ROTATION_DAYS: RangeInclusive<u64> = 1..=365;
const FAILED_ATTEMPTS_PER_MINUTE: RangeInclusive<u32> = 1..=10_000;
const REQUESTS_PER_MINUTE: RangeInclusive<u32> = 1..=1_000_000;
const SECONDS_PER_DAY: u64 = 24 * 3600;
const MAX_TRUSTED_PROXIES: usize = 64;
const DEFAULT_CREDENTIALS_PER_MINUTE: u32 = 30;
const DEFAULT_CREDENTIALS_PER_USER_PER_MINUTE: u32 = 120;
const DEFAULT_AUDITED_DENIALS_PER_MINUTE: u32 = 10;
const CREDENTIALS_PER_MINUTE: RangeInclusive<u32> = 1..=10_000;
const CREDENTIALS_PER_USER_PER_MINUTE: RangeInclusive<u32> = 1..=100_000;
const AUDITED_DENIALS_PER_MINUTE: RangeInclusive<u32> = 1..=10_000;

const KNOWN_ENV: &[&str] = &[
    "HAIL_CONFIG",
    "HAIL_DEV_MODE",
    "HAIL_DEV_MODE_ALLOW_REMOTE",
    "HAIL_SERVER_LISTEN",
    "HAIL_SERVER_METRICS_LISTEN",
    "HAIL_SERVER_SHUTDOWN_TIMEOUT_SECS",
    "HAIL_SERVER_DRAIN_SECS",
    "HAIL_SERVER_PUBLIC_URL",
    "HAIL_DISCOVERY_MIN_CLIENT_VERSION",
    "HAIL_DISCOVERY_BRANDING_NAME",
    "HAIL_DISCOVERY_BRANDING_LOGO",
    "HAIL_ORGANISATION_NAME",
    "HAIL_ORGANISATION_SLUG",
    "HAIL_DATABASE_URL",
    "HAIL_DATABASE_URL_FILE",
    "HAIL_DATABASE_MAX_CONNECTIONS",
    "HAIL_LOG_LEVEL",
    "HAIL_LOG_FORMAT",
    "HAIL_SECRETS_KEK",
    "HAIL_SECRETS_KEK_FILE",
    "HAIL_SECRETS_PREVIOUS_KEKS_FILES",
    "HAIL_SERVER_TRUSTED_PROXIES",
    "HAIL_TOKENS_ACCESS_TTL_SECS",
    "HAIL_TOKENS_REFRESH_TTL_SECS",
    "HAIL_TOKENS_SIGNING_KEY_ROTATION_DAYS",
    "HAIL_TOKENS_FAILED_ATTEMPTS_PER_MINUTE",
    "HAIL_TOKENS_REQUESTS_PER_MINUTE",
    "HAIL_CREDENTIALS_PER_MINUTE",
    "HAIL_CREDENTIALS_PER_USER_PER_MINUTE",
    "HAIL_CREDENTIALS_AUDITED_DENIALS_PER_MINUTE",
    "HAIL_SIGNIN_ARGON2_MEMORY_KIB",
    "HAIL_SIGNIN_ARGON2_ITERATIONS",
    "HAIL_SIGNIN_ARGON2_PARALLELISM",
    "HAIL_SIGNIN_HASH_CONCURRENCY",
    "HAIL_SIGNIN_HASH_QUEUE",
    "HAIL_SIGNIN_MAX_PASSWORD_BYTES",
    "HAIL_SIGNIN_MIN_PASSWORD_CHARS",
    "HAIL_SIGNIN_FAILED_ATTEMPTS_PER_MINUTE",
    "HAIL_SIGNIN_LOCKOUT_THRESHOLD",
    "HAIL_SIGNIN_NAME_LOCKOUT_THRESHOLD",
    "HAIL_SIGNIN_LOCKOUT_BASE_SECS",
    "HAIL_SIGNIN_LOCKOUT_MAX_SECS",
    "HAIL_SIGNIN_FAILURE_WINDOW_SECS",
    "HAIL_SIGNIN_KNOWN_NETWORK_TTL_DAYS",
    "HAIL_SIGNIN_KNOWN_NETWORKS_PER_USER",
    "HAIL_AUDIT_RETENTION_DAYS",
    "HAIL_ADMIN_SIP_CHECK_ALLOW_PRIVATE",
    "HAIL_ADMIN_SIP_CHECK_PER_MINUTE",
    "HAIL_PUSH_MODE",
    "HAIL_PUSH_KEY_FILE",
    "HAIL_PUSH_KEY_ID",
    "HAIL_PUSH_TEAM_ID",
    "HAIL_PUSH_TOPIC",
    "HAIL_PUSH_BASE_URL",
    "HAIL_AVATARS_GRAVATAR",
];

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read config file {path}: {reason}")]
    ReadFile { path: PathBuf, reason: io::Error },
    #[error("invalid config file {path}: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("cannot read {key} from {path}: {reason}")]
    ReadSecretFile {
        key: &'static str,
        path: PathBuf,
        reason: io::Error,
    },
    #[error("{0}")]
    Invalid(String),
}

#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

#[derive(Clone)]
pub enum KekSource {
    Value(Zeroizing<String>),
    File(PathBuf),
}

impl fmt::Debug for KekSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KekSource::Value(_) => f.write_str("Value(<redacted>)"),
            KekSource::File(path) => f.debug_tuple("File").field(path).finish(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SecretsConfig {
    pub kek: Option<KekSource>,
    pub previous_keks_files: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Json,
    Text,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub server: ServerConfig,
    pub discovery: DiscoverySettings,
    pub organisation: OrganisationConfig,
    pub database: DatabaseConfig,
    pub log: LogConfig,
    pub secrets: SecretsConfig,
    pub tokens: TokenConfig,
    pub credentials: CredentialsConfig,
    pub signin: SigninConfig,
    pub audit: AuditConfig,
    pub admin: AdminConfig,
    pub push: PushConfig,
    pub avatars: AvatarsConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialsConfig {
    pub per_minute: u32,
    pub per_user_per_minute: u32,
    pub audited_denials_per_minute: u32,
}

impl Default for CredentialsConfig {
    fn default() -> CredentialsConfig {
        CredentialsConfig {
            per_minute: DEFAULT_CREDENTIALS_PER_MINUTE,
            per_user_per_minute: DEFAULT_CREDENTIALS_PER_USER_PER_MINUTE,
            audited_denials_per_minute: DEFAULT_AUDITED_DENIALS_PER_MINUTE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenConfig {
    pub access_ttl: Duration,
    pub refresh_ttl: Duration,
    pub signing_key_rotation: Duration,
    pub failed_attempts_per_minute: u32,
    pub requests_per_minute: u32,
}

impl Default for TokenConfig {
    fn default() -> TokenConfig {
        TokenConfig {
            access_ttl: Duration::from_secs(DEFAULT_ACCESS_TTL_SECS),
            refresh_ttl: Duration::from_secs(DEFAULT_REFRESH_TTL_SECS),
            signing_key_rotation: Duration::from_secs(
                DEFAULT_SIGNING_KEY_ROTATION_DAYS * SECONDS_PER_DAY,
            ),
            failed_attempts_per_minute: DEFAULT_FAILED_ATTEMPTS_PER_MINUTE,
            requests_per_minute: DEFAULT_REQUESTS_PER_MINUTE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpNetwork {
    address: IpAddr,
    prefix: u8,
}

fn canonical(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(address, IpAddr::V4),
        IpAddr::V4(_) => address,
    }
}

fn masked(address: IpAddr, prefix: u8) -> IpAddr {
    match address {
        IpAddr::V4(v4) => {
            let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
            IpAddr::V4(Ipv4Addr::from(u32::from(v4) & mask))
        }
        IpAddr::V6(v6) => {
            let mask = u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0);
            IpAddr::V6(Ipv6Addr::from(u128::from(v6) & mask))
        }
    }
}

impl IpNetwork {
    pub fn contains(&self, address: IpAddr) -> bool {
        let address = canonical(address);
        address.is_ipv4() == self.address.is_ipv4() && masked(address, self.prefix) == self.address
    }
}

impl FromStr for IpNetwork {
    type Err = ConfigError;

    fn from_str(text: &str) -> Result<IpNetwork, ConfigError> {
        let invalid = || {
            ConfigError::Invalid(format!(
                "server.trusted_proxies entry `{text}` must be an address or a network like 10.0.0.0/8 without host bits"
            ))
        };
        let text = text.trim();
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text, None),
        };
        let address = canonical(address.parse::<IpAddr>().map_err(|_| invalid())?);
        let width = if address.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(prefix) => prefix.parse::<u8>().map_err(|_| invalid())?,
            None => width,
        };
        if prefix > width || masked(address, prefix) != address {
            return Err(invalid());
        }
        Ok(IpNetwork { address, prefix })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustedProxies(Vec<IpNetwork>);

impl TrustedProxies {
    pub fn new(networks: Vec<IpNetwork>) -> TrustedProxies {
        TrustedProxies(networks)
    }

    pub fn contains(&self, address: IpAddr) -> bool {
        self.0.iter().any(|network| network.contains(address))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub listen: SocketAddr,
    pub metrics_listen: Option<SocketAddr>,
    pub shutdown_timeout: Duration,
    pub drain: Duration,
    pub public_url: Option<Issuer>,
    pub trusted_proxies: TrustedProxies,
}

#[derive(Debug, Clone)]
pub struct DiscoverySettings {
    pub name: String,
    pub min_client_version: String,
    pub logo: Option<String>,
}

#[derive(Debug, Clone)]
pub struct OrganisationConfig {
    pub name: String,
    pub slug: String,
}

#[derive(Debug, Clone)]
pub struct DiscoveryConfig {
    pub issuer: Issuer,
    pub name: String,
    pub min_client_version: String,
    pub logo: Option<String>,
    pub direct_push: bool,
    pub gravatar: bool,
}

#[derive(Debug, Clone)]
pub struct DatabaseConfig {
    pub url: Secret,
    pub max_connections: u32,
}

#[derive(Debug, Clone)]
pub struct LogConfig {
    pub level: LevelFilter,
    pub format: LogFormat,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct RawConfig {
    server: RawServer,
    discovery: RawDiscovery,
    organisation: RawOrganisation,
    database: RawDatabase,
    log: RawLog,
    secrets: RawSecrets,
    tokens: RawTokens,
    credentials: RawCredentials,
    signin: signin::RawSignin,
    audit: audit::RawAudit,
    admin: admin::RawAdmin,
    push: push::RawPush,
    avatars: avatars::RawAvatars,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct RawCredentials {
    per_minute: Option<u32>,
    per_user_per_minute: Option<u32>,
    audited_denials_per_minute: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct RawTokens {
    access_ttl_secs: Option<u64>,
    refresh_ttl_secs: Option<u64>,
    signing_key_rotation_days: Option<u64>,
    failed_attempts_per_minute: Option<u32>,
    requests_per_minute: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct RawServer {
    listen: Option<String>,
    metrics_listen: Option<String>,
    shutdown_timeout_secs: Option<u64>,
    drain_secs: Option<u64>,
    public_url: Option<String>,
    trusted_proxies: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct RawDiscovery {
    min_client_version: Option<String>,
    branding: RawBranding,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct RawOrganisation {
    name: Option<String>,
    slug: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct RawBranding {
    name: Option<String>,
    logo: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct RawDatabase {
    #[serde(deserialize_with = "secret_string")]
    url: Option<String>,
    url_file: Option<PathBuf>,
    max_connections: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct RawLog {
    level: Option<String>,
    format: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct RawSecrets {
    #[serde(deserialize_with = "wiped_secret_string")]
    kek: Option<Zeroizing<String>>,
    kek_file: Option<PathBuf>,
    previous_keks_files: Option<Vec<PathBuf>>,
}

fn secret_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<toml::Value>::deserialize(deserializer)? {
        None => Ok(None),
        Some(toml::Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(de::Error::custom("must be a string")),
    }
}

fn wiped_secret_string<'de, D>(deserializer: D) -> Result<Option<Zeroizing<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(secret_string(deserializer)?.map(Zeroizing::new))
}

impl RawConfig {
    fn overlay(self, top: RawConfig) -> RawConfig {
        let database = if top.database.url.is_some() || top.database.url_file.is_some() {
            RawDatabase {
                url: top.database.url,
                url_file: top.database.url_file,
                max_connections: top
                    .database
                    .max_connections
                    .or(self.database.max_connections),
            }
        } else {
            RawDatabase {
                url: self.database.url,
                url_file: self.database.url_file,
                max_connections: top
                    .database
                    .max_connections
                    .or(self.database.max_connections),
            }
        };
        let (kek, kek_file) = if top.secrets.kek.is_some() || top.secrets.kek_file.is_some() {
            (top.secrets.kek, top.secrets.kek_file)
        } else {
            (self.secrets.kek, self.secrets.kek_file)
        };
        RawConfig {
            server: RawServer {
                listen: top.server.listen.or(self.server.listen),
                metrics_listen: top.server.metrics_listen.or(self.server.metrics_listen),
                shutdown_timeout_secs: top
                    .server
                    .shutdown_timeout_secs
                    .or(self.server.shutdown_timeout_secs),
                drain_secs: top.server.drain_secs.or(self.server.drain_secs),
                public_url: top.server.public_url.or(self.server.public_url),
                trusted_proxies: top.server.trusted_proxies.or(self.server.trusted_proxies),
            },
            discovery: RawDiscovery {
                min_client_version: top
                    .discovery
                    .min_client_version
                    .or(self.discovery.min_client_version),
                branding: RawBranding {
                    name: top.discovery.branding.name.or(self.discovery.branding.name),
                    logo: top.discovery.branding.logo.or(self.discovery.branding.logo),
                },
            },
            organisation: RawOrganisation {
                name: top.organisation.name.or(self.organisation.name),
                slug: top.organisation.slug.or(self.organisation.slug),
            },
            database,
            log: RawLog {
                level: top.log.level.or(self.log.level),
                format: top.log.format.or(self.log.format),
            },
            secrets: RawSecrets {
                kek,
                kek_file,
                previous_keks_files: top
                    .secrets
                    .previous_keks_files
                    .or(self.secrets.previous_keks_files),
            },
            tokens: RawTokens {
                access_ttl_secs: top.tokens.access_ttl_secs.or(self.tokens.access_ttl_secs),
                refresh_ttl_secs: top.tokens.refresh_ttl_secs.or(self.tokens.refresh_ttl_secs),
                signing_key_rotation_days: top
                    .tokens
                    .signing_key_rotation_days
                    .or(self.tokens.signing_key_rotation_days),
                failed_attempts_per_minute: top
                    .tokens
                    .failed_attempts_per_minute
                    .or(self.tokens.failed_attempts_per_minute),
                requests_per_minute: top
                    .tokens
                    .requests_per_minute
                    .or(self.tokens.requests_per_minute),
            },
            credentials: RawCredentials {
                per_minute: top.credentials.per_minute.or(self.credentials.per_minute),
                per_user_per_minute: top
                    .credentials
                    .per_user_per_minute
                    .or(self.credentials.per_user_per_minute),
                audited_denials_per_minute: top
                    .credentials
                    .audited_denials_per_minute
                    .or(self.credentials.audited_denials_per_minute),
            },
            signin: self.signin.overlay(top.signin),
            audit: self.audit.overlay(top.audit),
            admin: self.admin.overlay(top.admin),
            push: self.push.overlay(top.push),
            avatars: self.avatars.overlay(top.avatars),
        }
    }

    fn check_secret_exclusive(&self, source: &str) -> Result<(), ConfigError> {
        if self.database.url.is_some() && self.database.url_file.is_some() {
            return Err(ConfigError::Invalid(format!(
                "database url and url_file are both set in {source}; set only one"
            )));
        }
        Ok(())
    }

    fn check_kek_exclusive(&self, source: &str) -> Result<(), ConfigError> {
        if self.secrets.kek.is_some() && self.secrets.kek_file.is_some() {
            return Err(ConfigError::Invalid(format!(
                "secrets kek and kek_file are both set in {source}; set only one"
            )));
        }
        Ok(())
    }
}

pub fn process_env() -> Result<BTreeMap<String, String>, ConfigError> {
    let mut env = BTreeMap::new();
    for (key, value) in std::env::vars_os() {
        let Some(key) = key.to_str() else {
            continue;
        };
        if !key.starts_with(ENV_PREFIX) {
            continue;
        }
        let value = value.into_string().map_err(|_| {
            ConfigError::Invalid(format!("environment variable {key} is not valid UTF-8"))
        })?;
        env.insert(key.to_owned(), value);
    }
    Ok(env)
}

pub fn forget_secret_env(env: &mut BTreeMap<String, String>) {
    if let Some(value) = env.remove("HAIL_SECRETS_KEK") {
        drop(Zeroizing::new(value));
    }
}

pub fn unknown_env_keys(env: &BTreeMap<String, String>) -> Vec<&str> {
    env.keys()
        .map(String::as_str)
        .filter(|key| !KNOWN_ENV.contains(key))
        .collect()
}

fn env_number<T: FromStr>(
    env: &BTreeMap<String, String>,
    name: &str,
) -> Result<Option<T>, ConfigError> {
    env.get(name)
        .map(|value| {
            value
                .trim()
                .parse::<T>()
                .map_err(|_| ConfigError::Invalid(format!("{name} must be a non-negative integer")))
        })
        .transpose()
}

fn env_flag(env: &BTreeMap<String, String>, name: &str) -> Result<Option<bool>, ConfigError> {
    env.get(name)
        .map(|value| match value.trim() {
            "true" | "1" => Ok(true),
            "false" | "0" => Ok(false),
            _ => Err(ConfigError::Invalid(format!(
                "{name} must be true or false"
            ))),
        })
        .transpose()
}

fn env_path_list(
    env: &BTreeMap<String, String>,
    name: &str,
) -> Result<Option<Vec<PathBuf>>, ConfigError> {
    let Some(value) = env.get(name) else {
        return Ok(None);
    };
    if value.trim().is_empty() {
        return Ok(Some(Vec::new()));
    }
    let paths: Vec<PathBuf> = std::env::split_paths(value).collect();
    if paths.iter().any(|path| path.as_os_str().is_empty()) {
        return Err(ConfigError::Invalid(format!(
            "{name} has an empty entry; separate paths with the platform path separator (`:` on Unix)"
        )));
    }
    Ok(Some(paths))
}

fn env_layer(env: &BTreeMap<String, String>) -> Result<RawConfig, ConfigError> {
    let text = |name: &str| env.get(name).cloned();
    let layer = RawConfig {
        server: RawServer {
            listen: text("HAIL_SERVER_LISTEN"),
            metrics_listen: text("HAIL_SERVER_METRICS_LISTEN"),
            shutdown_timeout_secs: env_number(env, "HAIL_SERVER_SHUTDOWN_TIMEOUT_SECS")?,
            drain_secs: env_number(env, "HAIL_SERVER_DRAIN_SECS")?,
            public_url: text("HAIL_SERVER_PUBLIC_URL"),
            trusted_proxies: env.get("HAIL_SERVER_TRUSTED_PROXIES").map(|value| {
                value
                    .split(',')
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty())
                    .map(str::to_owned)
                    .collect()
            }),
        },
        discovery: RawDiscovery {
            min_client_version: text("HAIL_DISCOVERY_MIN_CLIENT_VERSION"),
            branding: RawBranding {
                name: text("HAIL_DISCOVERY_BRANDING_NAME"),
                logo: text("HAIL_DISCOVERY_BRANDING_LOGO"),
            },
        },
        organisation: RawOrganisation {
            name: text("HAIL_ORGANISATION_NAME"),
            slug: text("HAIL_ORGANISATION_SLUG"),
        },
        database: RawDatabase {
            url: text("HAIL_DATABASE_URL"),
            url_file: text("HAIL_DATABASE_URL_FILE").map(PathBuf::from),
            max_connections: env_number(env, "HAIL_DATABASE_MAX_CONNECTIONS")?,
        },
        log: RawLog {
            level: text("HAIL_LOG_LEVEL"),
            format: text("HAIL_LOG_FORMAT"),
        },
        secrets: RawSecrets {
            kek: text("HAIL_SECRETS_KEK").map(Zeroizing::new),
            kek_file: text("HAIL_SECRETS_KEK_FILE").map(PathBuf::from),
            previous_keks_files: env_path_list(env, "HAIL_SECRETS_PREVIOUS_KEKS_FILES")?,
        },
        tokens: RawTokens {
            access_ttl_secs: env_number(env, "HAIL_TOKENS_ACCESS_TTL_SECS")?,
            refresh_ttl_secs: env_number(env, "HAIL_TOKENS_REFRESH_TTL_SECS")?,
            signing_key_rotation_days: env_number(env, "HAIL_TOKENS_SIGNING_KEY_ROTATION_DAYS")?,
            failed_attempts_per_minute: env_number(env, "HAIL_TOKENS_FAILED_ATTEMPTS_PER_MINUTE")?,
            requests_per_minute: env_number(env, "HAIL_TOKENS_REQUESTS_PER_MINUTE")?,
        },
        credentials: RawCredentials {
            per_minute: env_number(env, "HAIL_CREDENTIALS_PER_MINUTE")?,
            per_user_per_minute: env_number(env, "HAIL_CREDENTIALS_PER_USER_PER_MINUTE")?,
            audited_denials_per_minute: env_number(
                env,
                "HAIL_CREDENTIALS_AUDITED_DENIALS_PER_MINUTE",
            )?,
        },
        signin: signin::from_env(env)?,
        audit: audit::from_env(env)?,
        admin: admin::from_env(env)?,
        push: push::from_env(env),
        avatars: avatars::from_env(env)?,
    };
    layer.check_secret_exclusive("environment (HAIL_DATABASE_URL and HAIL_DATABASE_URL_FILE)")?;
    layer.check_kek_exclusive("environment (HAIL_SECRETS_KEK and HAIL_SECRETS_KEK_FILE)")?;
    Ok(layer)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ListenOnly {
    server: ListenOnlyServer,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ListenOnlyServer {
    listen: Option<String>,
}

pub fn load_listen(
    path: Option<&Path>,
    env: &BTreeMap<String, String>,
) -> Result<SocketAddr, ConfigError> {
    let from_file = match path {
        Some(path) => read_toml::<ListenOnly>(path)?.server.listen,
        None => None,
    };
    let value = env.get("HAIL_SERVER_LISTEN").cloned().or(from_file);
    parse_addr("server.listen", value.as_deref().unwrap_or(DEFAULT_LISTEN))
}

fn file_layer(path: &Path) -> Result<RawConfig, ConfigError> {
    let layer: RawConfig = read_toml(path)?;
    layer.check_secret_exclusive("the config file")?;
    layer.check_kek_exclusive("the config file")?;
    Ok(layer)
}

fn read_toml<T: DeserializeOwned>(path: &Path) -> Result<T, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|reason| ConfigError::ReadFile {
        path: path.to_owned(),
        reason,
    })?;
    toml::from_str(&text).map_err(|error| {
        let location = error
            .span()
            .map(|span| {
                let before = &text[..span.start.min(text.len())];
                let line = before.matches('\n').count() + 1;
                let column = before.rsplit('\n').next().map_or(0, str::len) + 1;
                format!(" at line {line}, column {column}")
            })
            .unwrap_or_default();
        ConfigError::Parse {
            path: path.to_owned(),
            message: format!("{}{location}", error.message()),
        }
    })
}

fn read_secret_file(key: &'static str, path: &Path) -> Result<String, ConfigError> {
    let content = std::fs::read_to_string(path).map_err(|reason| ConfigError::ReadSecretFile {
        key,
        path: path.to_owned(),
        reason,
    })?;
    Ok(content.trim().to_owned())
}

fn parse_addr(key: &str, value: &str) -> Result<SocketAddr, ConfigError> {
    value.trim().parse().map_err(|_| {
        ConfigError::Invalid(format!(
            "{key} must be a socket address like 127.0.0.1:8080, got `{value}`"
        ))
    })
}

fn resolve_database_url(database: &RawDatabase) -> Result<Secret, ConfigError> {
    let value = match (&database.url, &database.url_file) {
        (Some(url), None) => url.trim().to_owned(),
        (None, Some(path)) => read_secret_file("database.url_file", path)?,
        (None, None) => {
            return Err(ConfigError::Invalid(
                "database.url or database.url_file is required".to_owned(),
            ));
        }
        (Some(_), Some(_)) => {
            return Err(ConfigError::Invalid(
                "database url and url_file are both set; set only one".to_owned(),
            ));
        }
    };
    if value.is_empty() {
        return Err(ConfigError::Invalid("database url is empty".to_owned()));
    }
    let postgres_scheme = value.starts_with("postgres://") || value.starts_with("postgresql://");
    if !postgres_scheme || PgConnectOptions::from_str(&value).is_err() {
        return Err(ConfigError::Invalid(
            "database url is not a valid PostgreSQL connection URL".to_owned(),
        ));
    }
    Ok(Secret(value))
}

fn resolve_secrets(secrets: RawSecrets) -> Result<SecretsConfig, ConfigError> {
    let kek = match (secrets.kek, secrets.kek_file) {
        (Some(value), None) => Some(KekSource::Value(value)),
        (None, Some(path)) => Some(KekSource::File(path)),
        (None, None) => None,
        (Some(_), Some(_)) => {
            return Err(ConfigError::Invalid(
                "secrets kek and kek_file are both set; set only one".to_owned(),
            ));
        }
    };
    Ok(SecretsConfig {
        kek,
        previous_keks_files: secrets.previous_keks_files.unwrap_or_default(),
    })
}

fn parse_public_url(value: &str) -> Result<Issuer, ConfigError> {
    value.trim().parse().map_err(|_| {
        ConfigError::Invalid(
            "server.public_url must be an https URL like https://hail.example.com (http only for localhost or loopback addresses) without credentials, query or fragment"
                .to_owned(),
        )
    })
}

fn has_unsafe_char(value: &str) -> bool {
    value.chars().any(char::is_control)
}

fn parse_name(key: &str, value: &str) -> Result<String, ConfigError> {
    let name = value.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS || has_unsafe_char(name) {
        return Err(ConfigError::Invalid(format!(
            "{key} must be 1 to {MAX_NAME_CHARS} characters without control characters"
        )));
    }
    Ok(name.to_owned())
}

fn slug_from_name(name: &str) -> String {
    let mut slug = String::new();
    for character in name.chars().flat_map(char::to_lowercase) {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    let end = slug.len().min(MAX_SLUG_CHARS);
    slug[..end].trim_end_matches('-').to_owned()
}

fn parse_slug(value: &str) -> Result<String, ConfigError> {
    let slug = value.trim();
    let valid = !slug.is_empty()
        && slug.len() <= MAX_SLUG_CHARS
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if valid {
        Ok(slug.to_owned())
    } else {
        Err(ConfigError::Invalid(format!(
            "organisation.slug must be 1 to {MAX_SLUG_CHARS} characters of a-z, 0-9 and `-`, not starting or ending with `-`"
        )))
    }
}

fn parse_organisation(raw: &RawOrganisation) -> Result<OrganisationConfig, ConfigError> {
    let name = raw
        .name
        .as_deref()
        .map(|value| parse_name("organisation.name", value))
        .transpose()?;
    let slug = match (raw.slug.as_deref(), name.as_deref()) {
        (Some(value), _) => parse_slug(value)?,
        (None, Some(name)) => Some(slug_from_name(name))
            .filter(|derived| !derived.is_empty())
            .unwrap_or_else(|| DEFAULT_ORGANISATION_SLUG.to_owned()),
        (None, None) => DEFAULT_ORGANISATION_SLUG.to_owned(),
    };
    Ok(OrganisationConfig {
        name: name.unwrap_or_else(|| DEFAULT_SERVER_NAME.to_owned()),
        slug,
    })
}

fn parse_min_client_version(value: &str) -> Result<String, ConfigError> {
    let version = value.trim();
    let parts: Vec<&str> = version.split('.').collect();
    let numeric = parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit())
        });
    if !numeric {
        return Err(ConfigError::Invalid(
            "discovery.min_client_version must look like 1.0.0".to_owned(),
        ));
    }
    Ok(version.to_owned())
}

fn parse_logo(value: &str) -> Result<String, ConfigError> {
    let logo = value.trim();
    let invalid = || {
        ConfigError::Invalid(
            "discovery.branding.logo must be an absolute https URL or a path starting with a single `/`"
                .to_owned(),
        )
    };
    if logo.is_empty()
        || logo.len() > MAX_LOGO_CHARS
        || logo.chars().any(|c| c.is_whitespace() || c == '\\')
        || has_unsafe_char(logo)
    {
        return Err(invalid());
    }
    if let Some(rest) = logo.strip_prefix('/') {
        if rest.starts_with('/') {
            return Err(invalid());
        }
        return Ok(logo.to_owned());
    }
    let url = Url::parse(logo).map_err(|_| invalid())?;
    let acceptable = url.scheme() == "https"
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none();
    if acceptable {
        Ok(logo.to_owned())
    } else {
        Err(invalid())
    }
}

fn within<T>(
    key: &str,
    value: Option<T>,
    default: T,
    range: &RangeInclusive<T>,
) -> Result<T, ConfigError>
where
    T: PartialOrd + fmt::Display + Copy,
{
    let value = value.unwrap_or(default);
    if range.contains(&value) {
        Ok(value)
    } else {
        Err(ConfigError::Invalid(format!(
            "{key} must be between {} and {}, got {value}",
            range.start(),
            range.end()
        )))
    }
}

fn parse_tokens(raw: &RawTokens) -> Result<TokenConfig, ConfigError> {
    let access_ttl = within(
        "tokens.access_ttl_secs",
        raw.access_ttl_secs,
        DEFAULT_ACCESS_TTL_SECS,
        &ACCESS_TTL_SECS,
    )?;
    let refresh_ttl = within(
        "tokens.refresh_ttl_secs",
        raw.refresh_ttl_secs,
        DEFAULT_REFRESH_TTL_SECS,
        &REFRESH_TTL_SECS,
    )?;
    let rotation_days = within(
        "tokens.signing_key_rotation_days",
        raw.signing_key_rotation_days,
        DEFAULT_SIGNING_KEY_ROTATION_DAYS,
        &SIGNING_KEY_ROTATION_DAYS,
    )?;
    let failed_attempts_per_minute = within(
        "tokens.failed_attempts_per_minute",
        raw.failed_attempts_per_minute,
        DEFAULT_FAILED_ATTEMPTS_PER_MINUTE,
        &FAILED_ATTEMPTS_PER_MINUTE,
    )?;
    let requests_per_minute = within(
        "tokens.requests_per_minute",
        raw.requests_per_minute,
        DEFAULT_REQUESTS_PER_MINUTE,
        &REQUESTS_PER_MINUTE,
    )?;
    if refresh_ttl <= access_ttl {
        return Err(ConfigError::Invalid(
            "tokens.refresh_ttl_secs must be longer than tokens.access_ttl_secs".to_owned(),
        ));
    }
    Ok(TokenConfig {
        access_ttl: Duration::from_secs(access_ttl),
        refresh_ttl: Duration::from_secs(refresh_ttl),
        signing_key_rotation: Duration::from_secs(rotation_days * SECONDS_PER_DAY),
        failed_attempts_per_minute,
        requests_per_minute,
    })
}

fn parse_credentials(raw: &RawCredentials) -> Result<CredentialsConfig, ConfigError> {
    Ok(CredentialsConfig {
        per_minute: within(
            "credentials.per_minute",
            raw.per_minute,
            DEFAULT_CREDENTIALS_PER_MINUTE,
            &CREDENTIALS_PER_MINUTE,
        )?,
        per_user_per_minute: within(
            "credentials.per_user_per_minute",
            raw.per_user_per_minute,
            DEFAULT_CREDENTIALS_PER_USER_PER_MINUTE,
            &CREDENTIALS_PER_USER_PER_MINUTE,
        )?,
        audited_denials_per_minute: within(
            "credentials.audited_denials_per_minute",
            raw.audited_denials_per_minute,
            DEFAULT_AUDITED_DENIALS_PER_MINUTE,
            &AUDITED_DENIALS_PER_MINUTE,
        )?,
    })
}

fn parse_trusted_proxies(entries: Option<&[String]>) -> Result<TrustedProxies, ConfigError> {
    let entries = entries.unwrap_or_default();
    if entries.len() > MAX_TRUSTED_PROXIES {
        return Err(ConfigError::Invalid(format!(
            "server.trusted_proxies lists more than {MAX_TRUSTED_PROXIES} networks"
        )));
    }
    entries
        .iter()
        .map(|entry| entry.parse())
        .collect::<Result<Vec<_>, _>>()
        .map(TrustedProxies::new)
}

fn parse_format(value: &str) -> Result<LogFormat, ConfigError> {
    match value.trim() {
        "json" => Ok(LogFormat::Json),
        "text" => Ok(LogFormat::Text),
        other => Err(ConfigError::Invalid(format!(
            "log.format must be `json` or `text`, got `{other}`"
        ))),
    }
}

impl DiscoveryConfig {
    pub fn new(issuer: Issuer) -> DiscoveryConfig {
        DiscoveryConfig {
            issuer,
            name: DEFAULT_SERVER_NAME.to_owned(),
            min_client_version: DEFAULT_MIN_CLIENT_VERSION.to_owned(),
            logo: None,
            direct_push: false,
            gravatar: false,
        }
    }
}

impl Config {
    pub fn discovery_config(&self) -> Result<DiscoveryConfig, ConfigError> {
        let issuer = self.server.public_url.clone().ok_or_else(|| {
            ConfigError::Invalid(
                "server.public_url (HAIL_SERVER_PUBLIC_URL) is required, for example https://hail.example.com"
                    .to_owned(),
            )
        })?;
        Ok(DiscoveryConfig {
            issuer,
            name: self.discovery.name.clone(),
            min_client_version: self.discovery.min_client_version.clone(),
            logo: self.discovery.logo.clone(),
            direct_push: self.push.is_direct(),
            gravatar: self.avatars.gravatar,
        })
    }

    pub fn load(
        path: Option<&Path>,
        env: &BTreeMap<String, String>,
    ) -> Result<Config, ConfigError> {
        let base = match path {
            Some(path) => file_layer(path)?,
            None => RawConfig::default(),
        };
        let raw = base.overlay(env_layer(env)?);

        let listen = parse_addr(
            "server.listen",
            raw.server.listen.as_deref().unwrap_or(DEFAULT_LISTEN),
        )?;
        let metrics_listen = raw
            .server
            .metrics_listen
            .as_deref()
            .map(|value| parse_addr("server.metrics_listen", value))
            .transpose()?;
        if metrics_listen == Some(listen) {
            return Err(ConfigError::Invalid(
                "server.metrics_listen must differ from server.listen; omit it to serve metrics on the main listener"
                    .to_owned(),
            ));
        }
        let shutdown_timeout = Duration::from_secs(
            raw.server
                .shutdown_timeout_secs
                .unwrap_or(DEFAULT_SHUTDOWN_TIMEOUT_SECS),
        );
        let drain = Duration::from_secs(raw.server.drain_secs.unwrap_or(DEFAULT_DRAIN_SECS));

        let public_url = raw
            .server
            .public_url
            .as_deref()
            .map(parse_public_url)
            .transpose()?;
        let discovery = DiscoverySettings {
            name: match raw.discovery.branding.name.as_deref() {
                Some(value) => parse_name("discovery.branding.name", value)?,
                None => DEFAULT_SERVER_NAME.to_owned(),
            },
            min_client_version: match raw.discovery.min_client_version.as_deref() {
                Some(value) => parse_min_client_version(value)?,
                None => DEFAULT_MIN_CLIENT_VERSION.to_owned(),
            },
            logo: raw
                .discovery
                .branding
                .logo
                .as_deref()
                .map(parse_logo)
                .transpose()?,
        };

        let organisation = parse_organisation(&raw.organisation)?;

        let max_connections = raw
            .database
            .max_connections
            .unwrap_or(DEFAULT_MAX_CONNECTIONS);
        if max_connections == 0 {
            return Err(ConfigError::Invalid(
                "database.max_connections must be at least 1".to_owned(),
            ));
        }
        let url = resolve_database_url(&raw.database)?;

        let level = match raw.log.level.as_deref() {
            None => LevelFilter::INFO,
            Some(value) => LevelFilter::from_str(value.trim()).map_err(|_| {
                ConfigError::Invalid(format!(
                    "log.level must be one of error, warn, info, debug, trace, got `{value}`"
                ))
            })?,
        };
        let format = match raw.log.format.as_deref() {
            None => LogFormat::Json,
            Some(value) => parse_format(value)?,
        };
        let secrets = resolve_secrets(raw.secrets)?;
        let tokens = parse_tokens(&raw.tokens)?;
        let credentials = parse_credentials(&raw.credentials)?;
        let signin = signin::parse(&raw.signin)?;
        let audit = audit::parse(&raw.audit)?;
        let admin = admin::parse(&raw.admin)?;
        let push = push::parse(&raw.push)?;
        let avatars = avatars::parse(&raw.avatars);
        let trusted_proxies = parse_trusted_proxies(raw.server.trusted_proxies.as_deref())?;

        Ok(Config {
            server: ServerConfig {
                listen,
                metrics_listen,
                shutdown_timeout,
                drain,
                public_url,
                trusted_proxies,
            },
            discovery,
            organisation,
            database: DatabaseConfig {
                url,
                max_connections,
            },
            log: LogConfig { level, format },
            secrets,
            tokens,
            credentials,
            signin,
            audit,
            admin,
            push,
            avatars,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE_URL: &str = "postgres://file_user:file_pass_9f3@db-file:5432/hail";
    const ENV_URL: &str = "postgres://env_user:env_pass_4c1@db-env:5432/hail";

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn write(dir: &tempfile::TempDir, name: &str, content: &str) -> PathBuf {
        let path = dir.path().join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn env_overrides_file_and_defaults_apply() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "hail.toml",
            &format!(
                "[server]\nlisten = \"127.0.0.1:9000\"\n[database]\nurl = \"{FILE_URL}\"\nmax_connections = 3\n[log]\nlevel = \"debug\"\n"
            ),
        );
        let config = Config::load(
            Some(&path),
            &env(&[
                ("HAIL_SERVER_LISTEN", "127.0.0.1:9100"),
                ("HAIL_DATABASE_URL", ENV_URL),
            ]),
        )
        .unwrap();
        assert_eq!(config.server.listen.port(), 9100);
        assert_eq!(config.database.url.expose(), ENV_URL);
        assert_eq!(config.database.max_connections, 3);
        assert_eq!(config.log.level, LevelFilter::DEBUG);
        assert_eq!(config.log.format, LogFormat::Json);
        assert_eq!(config.server.metrics_listen, None);
        assert_eq!(config.server.drain, Duration::from_secs(5));
    }

    #[test]
    fn url_file_is_read_and_trimmed() {
        let dir = tempfile::tempdir().unwrap();
        let secret = write(&dir, "db_url", &format!("  {ENV_URL}\n"));
        let config = Config::load(
            None,
            &env(&[("HAIL_DATABASE_URL_FILE", secret.to_str().unwrap())]),
        )
        .unwrap();
        assert_eq!(config.database.url.expose(), ENV_URL);
    }

    #[test]
    fn env_url_file_replaces_file_url() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "hail.toml",
            &format!("[database]\nurl = \"{FILE_URL}\"\n"),
        );
        let secret = write(&dir, "db_url", ENV_URL);
        let config = Config::load(
            Some(&path),
            &env(&[("HAIL_DATABASE_URL_FILE", secret.to_str().unwrap())]),
        )
        .unwrap();
        assert_eq!(config.database.url.expose(), ENV_URL);
    }

    #[test]
    fn value_and_file_together_is_an_error_without_leaking() {
        let dir = tempfile::tempdir().unwrap();
        let secret = write(&dir, "db_url", ENV_URL);
        let error = Config::load(
            None,
            &env(&[
                ("HAIL_DATABASE_URL", FILE_URL),
                ("HAIL_DATABASE_URL_FILE", secret.to_str().unwrap()),
            ]),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("both set"));
        assert!(!error.contains("file_pass_9f3") && !error.contains("env_pass_4c1"));

        let path = write(
            &dir,
            "hail.toml",
            &format!(
                "[database]\nurl = \"{FILE_URL}\"\nurl_file = \"{}\"\n",
                secret.display()
            ),
        );
        let error = Config::load(Some(&path), &BTreeMap::new())
            .unwrap_err()
            .to_string();
        assert!(error.contains("both set"));
    }

    #[test]
    fn file_with_url_and_url_file_is_rejected_even_when_env_sets_url() {
        let dir = tempfile::tempdir().unwrap();
        let secret = write(&dir, "db_url", FILE_URL);
        let path = write(
            &dir,
            "hail.toml",
            &format!(
                "[database]\nurl = \"{FILE_URL}\"\nurl_file = \"{}\"\n",
                secret.display()
            ),
        );
        let error = Config::load(Some(&path), &env(&[("HAIL_DATABASE_URL", ENV_URL)]))
            .unwrap_err()
            .to_string();
        assert!(error.contains("both set in the config file"));
    }

    #[test]
    fn listen_alone_loads_without_the_rest_of_the_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "hail.toml",
            "[server]\nlisten = \"0.0.0.0:9300\"\n[database]\nurl = 42\n",
        );
        let from_file = load_listen(Some(&path), &BTreeMap::new()).unwrap();
        assert_eq!(from_file.port(), 9300);
        let from_env = load_listen(
            Some(&path),
            &env(&[("HAIL_SERVER_LISTEN", "127.0.0.1:9400")]),
        )
        .unwrap();
        assert_eq!(from_env.port(), 9400);
        assert_eq!(load_listen(None, &BTreeMap::new()).unwrap().port(), 8080);
    }

    #[test]
    fn unknown_env_keys_are_listed_by_name() {
        let env = env(&[
            ("HAIL_DATABASE_URL", ENV_URL),
            ("HAIL_SERVER_LISTN", "127.0.0.1:1"),
            ("HAIL_SERVER_DRAIN_SECS", "0"),
        ]);
        assert_eq!(unknown_env_keys(&env), vec!["HAIL_SERVER_LISTN"]);
        let config = Config::load(None, &env).unwrap();
        assert_eq!(config.server.drain, Duration::ZERO);
    }

    #[test]
    fn invalid_values_are_reported_without_secrets() {
        let missing = Config::load(None, &BTreeMap::new())
            .unwrap_err()
            .to_string();
        assert!(missing.contains("database.url"));

        let bad_url = Config::load(
            None,
            &env(&[("HAIL_DATABASE_URL", "mysql://u:hunter2@h/db")]),
        )
        .unwrap_err()
        .to_string();
        assert!(!bad_url.contains("hunter2"));

        let bad_format = Config::load(
            None,
            &env(&[("HAIL_DATABASE_URL", ENV_URL), ("HAIL_LOG_FORMAT", "xml")]),
        )
        .unwrap_err()
        .to_string();
        assert!(bad_format.contains("log.format"));

        let dir = tempfile::tempdir().unwrap();
        let path = write(&dir, "hail.toml", "[database]\nurl = 42\n");
        let wrong_type = Config::load(Some(&path), &BTreeMap::new())
            .unwrap_err()
            .to_string();
        assert!(wrong_type.contains("must be a string"));
        assert!(wrong_type.contains("line 2"));

        let path = write(&dir, "unknown.toml", "[server]\nlistn = \"x\"\n");
        let unknown = Config::load(Some(&path), &env(&[("HAIL_DATABASE_URL", ENV_URL)]))
            .unwrap_err()
            .to_string();
        assert!(unknown.contains("unknown field"));
    }

    #[test]
    fn discovery_keys_load_from_file_and_env_with_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "hail.toml",
            "[server]\npublic_url = \"https://hail.example.com/\"\n[discovery]\nmin_client_version = \"1.2.3\"\n[discovery.branding]\nname = \"Example Corp\"\nlogo = \"/branding/logo.svg\"\n",
        );
        let config = Config::load(
            Some(&path),
            &env(&[
                ("HAIL_DATABASE_URL", ENV_URL),
                (
                    "HAIL_DISCOVERY_BRANDING_LOGO",
                    "https://cdn.example.com/logo.svg",
                ),
            ]),
        )
        .unwrap();
        let discovery = config.discovery_config().unwrap();
        assert_eq!(discovery.issuer.as_str(), "https://hail.example.com");
        assert_eq!(discovery.name, "Example Corp");
        assert_eq!(discovery.min_client_version, "1.2.3");
        assert_eq!(
            discovery.logo.as_deref(),
            Some("https://cdn.example.com/logo.svg")
        );

        let defaults = Config::load(
            None,
            &env(&[
                ("HAIL_DATABASE_URL", ENV_URL),
                ("HAIL_SERVER_PUBLIC_URL", "http://localhost:8080"),
            ]),
        )
        .unwrap()
        .discovery_config()
        .unwrap();
        assert_eq!(defaults.name, "Hail");
        assert_eq!(defaults.min_client_version, "1.0.0");
        assert_eq!(defaults.logo, None);
    }

    #[test]
    fn public_url_is_needed_only_by_the_discovery_config() {
        let config = Config::load(None, &env(&[("HAIL_DATABASE_URL", ENV_URL)])).unwrap();
        assert!(config.server.public_url.is_none());
        let error = config.discovery_config().unwrap_err().to_string();
        assert!(error.contains("server.public_url") && error.contains("required"));
    }

    #[test]
    fn invalid_public_url_and_discovery_values_are_rejected_clearly() {
        let load = |pairs: &[(&str, &str)]| {
            let mut all = vec![("HAIL_DATABASE_URL", ENV_URL)];
            all.extend_from_slice(pairs);
            Config::load(None, &env(&all)).unwrap_err().to_string()
        };
        for bad in [
            "http://hail.example.com",
            "ftp://hail.example.com",
            "https://user:hunter2@hail.example.com",
            "https://hail.example.com/?x=1",
            "hail.example.com",
        ] {
            let error = load(&[("HAIL_SERVER_PUBLIC_URL", bad)]);
            assert!(error.contains("server.public_url"), "{bad}: {error}");
            assert!(!error.contains("hunter2"));
        }
        assert!(
            load(&[("HAIL_DISCOVERY_MIN_CLIENT_VERSION", "1.0")]).contains("min_client_version")
        );
        assert!(load(&[("HAIL_DISCOVERY_BRANDING_NAME", "  ")]).contains("branding.name"));
        for bad in [
            "http://cdn.example.com/l.svg",
            "//cdn.example.com/l.svg",
            "logo.svg",
        ] {
            assert!(
                load(&[("HAIL_DISCOVERY_BRANDING_LOGO", bad)]).contains("branding.logo"),
                "{bad}"
            );
        }
    }

    #[test]
    fn secrets_load_from_file_and_env_with_one_kek_source_per_layer() {
        const KEK: &str = "q83vASNFZ4mrze8BI0VniavN7wEjRWeJq83vASNFZ4k=";
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "hail.toml",
            &format!(
                "[database]\nurl = \"{ENV_URL}\"\n[secrets]\nkek = \"{KEK}\"\nprevious_keks_files = [\"/run/old-1\", \"/run/old-2\"]\n"
            ),
        );
        let from_file = Config::load(Some(&path), &BTreeMap::new()).unwrap();
        assert!(
            matches!(&from_file.secrets.kek, Some(KekSource::Value(value)) if value.as_str() == KEK)
        );
        assert_eq!(
            from_file.secrets.previous_keks_files,
            vec![PathBuf::from("/run/old-1"), PathBuf::from("/run/old-2")]
        );
        assert!(!format!("{from_file:?}").contains(&KEK[..20]));

        let overridden = Config::load(
            Some(&path),
            &env(&[
                ("HAIL_SECRETS_KEK_FILE", "/run/kek"),
                ("HAIL_SECRETS_PREVIOUS_KEKS_FILES", "/run/a:/run/b"),
            ]),
        )
        .unwrap();
        assert!(
            matches!(&overridden.secrets.kek, Some(KekSource::File(file)) if file == Path::new("/run/kek"))
        );
        assert_eq!(
            overridden.secrets.previous_keks_files,
            vec![PathBuf::from("/run/a"), PathBuf::from("/run/b")]
        );
        let cleared = Config::load(
            Some(&path),
            &env(&[("HAIL_SECRETS_PREVIOUS_KEKS_FILES", "")]),
        )
        .unwrap();
        assert!(cleared.secrets.previous_keks_files.is_empty());

        let none = Config::load(None, &env(&[("HAIL_DATABASE_URL", ENV_URL)])).unwrap();
        assert!(none.secrets.kek.is_none() && none.secrets.previous_keks_files.is_empty());

        let both = Config::load(
            None,
            &env(&[
                ("HAIL_DATABASE_URL", ENV_URL),
                ("HAIL_SECRETS_KEK", KEK),
                ("HAIL_SECRETS_KEK_FILE", "/run/kek"),
            ]),
        )
        .unwrap_err()
        .to_string();
        assert!(
            both.contains("both set") && !both.contains(&KEK[..20]),
            "{both}"
        );
        let empty_entry = Config::load(
            None,
            &env(&[
                ("HAIL_DATABASE_URL", ENV_URL),
                ("HAIL_SECRETS_PREVIOUS_KEKS_FILES", "/run/a::/run/b"),
            ]),
        )
        .unwrap_err()
        .to_string();
        assert!(empty_entry.contains("empty entry"), "{empty_entry}");
        let path = write(&dir, "wrong.toml", "[secrets]\nkek = 918273645546372819\n");
        let wrong_type = Config::load(Some(&path), &env(&[("HAIL_DATABASE_URL", ENV_URL)]))
            .unwrap_err()
            .to_string();
        assert!(
            wrong_type.contains("must be a string") && !wrong_type.contains("918273645546372819"),
            "{wrong_type}"
        );
    }

    #[test]
    fn the_kek_value_leaves_the_environment_map_once_loaded() {
        const KEK: &str = "q83vASNFZ4mrze8BI0VniavN7wEjRWeJq83vASNFZ4k=";
        let mut variables = env(&[("HAIL_DATABASE_URL", ENV_URL), ("HAIL_SECRETS_KEK", KEK)]);
        let config = Config::load(None, &variables).unwrap();
        forget_secret_env(&mut variables);
        assert!(!variables.contains_key("HAIL_SECRETS_KEK"));
        assert!(variables.contains_key("HAIL_DATABASE_URL"));
        assert!(
            matches!(&config.secrets.kek, Some(KekSource::Value(value)) if value.as_str() == KEK)
        );
        assert!(!format!("{variables:?} {config:?}").contains(&KEK[..20]));
    }

    #[test]
    fn token_settings_default_and_load_from_file_and_env() {
        let defaults = Config::load(None, &env(&[("HAIL_DATABASE_URL", ENV_URL)])).unwrap();
        assert_eq!(defaults.tokens, TokenConfig::default());
        assert_eq!(defaults.tokens.access_ttl, Duration::from_secs(600));
        assert_eq!(defaults.tokens.refresh_ttl, Duration::from_secs(2_592_000));
        assert_eq!(defaults.tokens.failed_attempts_per_minute, 30);
        assert_eq!(defaults.tokens.requests_per_minute, 600);
        assert!(defaults.server.trusted_proxies.is_empty());

        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "hail.toml",
            "[server]\ntrusted_proxies = [\"10.0.0.0/8\"]\n[tokens]\naccess_ttl_secs = 300\nsigning_key_rotation_days = 7\nfailed_attempts_per_minute = 10\n",
        );
        let config = Config::load(
            Some(&path),
            &env(&[
                ("HAIL_DATABASE_URL", ENV_URL),
                ("HAIL_TOKENS_FAILED_ATTEMPTS_PER_MINUTE", "20"),
                ("HAIL_TOKENS_REQUESTS_PER_MINUTE", "900"),
                ("HAIL_TOKENS_REFRESH_TTL_SECS", "7200"),
            ]),
        )
        .unwrap();
        assert_eq!(config.tokens.access_ttl, Duration::from_secs(300));
        assert_eq!(config.tokens.refresh_ttl, Duration::from_secs(7200));
        assert_eq!(
            config.tokens.signing_key_rotation,
            Duration::from_secs(7 * 86_400)
        );
        assert_eq!(config.tokens.failed_attempts_per_minute, 20);
        assert_eq!(config.tokens.requests_per_minute, 900);
        assert!(
            config
                .server
                .trusted_proxies
                .contains("10.1.2.3".parse().unwrap())
        );
        assert!(
            !config
                .server
                .trusted_proxies
                .contains("11.1.2.3".parse().unwrap())
        );
    }

    #[test]
    fn token_settings_outside_their_bounds_are_rejected() {
        let load = |pairs: &[(&str, &str)]| {
            let mut all = vec![("HAIL_DATABASE_URL", ENV_URL)];
            all.extend_from_slice(pairs);
            Config::load(None, &env(&all)).map(|config| config.tokens)
        };
        assert!(load(&[("HAIL_TOKENS_ACCESS_TTL_SECS", "60")]).is_ok());
        assert!(load(&[("HAIL_TOKENS_ACCESS_TTL_SECS", "3600")]).is_ok());
        for (key, value, name) in [
            (
                "HAIL_TOKENS_ACCESS_TTL_SECS",
                "59",
                "tokens.access_ttl_secs",
            ),
            (
                "HAIL_TOKENS_ACCESS_TTL_SECS",
                "3601",
                "tokens.access_ttl_secs",
            ),
            (
                "HAIL_TOKENS_REFRESH_TTL_SECS",
                "3599",
                "tokens.refresh_ttl_secs",
            ),
            (
                "HAIL_TOKENS_REFRESH_TTL_SECS",
                "15552001",
                "tokens.refresh_ttl_secs",
            ),
            (
                "HAIL_TOKENS_SIGNING_KEY_ROTATION_DAYS",
                "0",
                "tokens.signing_key_rotation_days",
            ),
            (
                "HAIL_TOKENS_FAILED_ATTEMPTS_PER_MINUTE",
                "0",
                "tokens.failed_attempts_per_minute",
            ),
            (
                "HAIL_TOKENS_REQUESTS_PER_MINUTE",
                "0",
                "tokens.requests_per_minute",
            ),
        ] {
            let error = load(&[(key, value)]).unwrap_err().to_string();
            assert!(error.contains(name), "{key}={value}: {error}");
        }
        let error = load(&[
            ("HAIL_TOKENS_ACCESS_TTL_SECS", "3600"),
            ("HAIL_TOKENS_REFRESH_TTL_SECS", "3600"),
        ])
        .unwrap_err()
        .to_string();
        assert!(error.contains("longer than"));
    }

    #[test]
    fn credential_limits_default_load_and_stay_within_bounds() {
        let load = |file: &str, pairs: &[(&str, &str)]| {
            let dir = tempfile::tempdir().unwrap();
            let path = write(&dir, "hail.toml", file);
            let mut all = vec![("HAIL_DATABASE_URL", ENV_URL)];
            all.extend_from_slice(pairs);
            Config::load(Some(&path), &env(&all)).map(|config| config.credentials)
        };
        let defaults = load("", &[]).unwrap();
        assert_eq!(defaults, CredentialsConfig::default());
        assert_eq!(
            (
                defaults.per_minute,
                defaults.per_user_per_minute,
                defaults.audited_denials_per_minute
            ),
            (30, 120, 10)
        );
        let loaded = load(
            "[credentials]\nper_minute = 5\nper_user_per_minute = 9\naudited_denials_per_minute = 2\n",
            &[("HAIL_CREDENTIALS_PER_USER_PER_MINUTE", "100000")],
        )
        .unwrap();
        assert_eq!(
            (
                loaded.per_minute,
                loaded.per_user_per_minute,
                loaded.audited_denials_per_minute
            ),
            (5, 100_000, 2)
        );
        for (key, value, name) in [
            ("HAIL_CREDENTIALS_PER_MINUTE", "0", "credentials.per_minute"),
            (
                "HAIL_CREDENTIALS_PER_MINUTE",
                "10001",
                "credentials.per_minute",
            ),
            (
                "HAIL_CREDENTIALS_PER_USER_PER_MINUTE",
                "100001",
                "credentials.per_user_per_minute",
            ),
            (
                "HAIL_CREDENTIALS_AUDITED_DENIALS_PER_MINUTE",
                "0",
                "credentials.audited_denials_per_minute",
            ),
            (
                "HAIL_CREDENTIALS_PER_MINUTE",
                "-1",
                "HAIL_CREDENTIALS_PER_MINUTE",
            ),
        ] {
            let error = load("", &[(key, value)]).unwrap_err().to_string();
            assert!(error.contains(name), "{key}={value}: {error}");
        }
        let error = load("[credentials]\nper_hour = 1\n", &[])
            .unwrap_err()
            .to_string();
        assert!(error.contains("per_hour"), "{error}");
        assert!(unknown_env_keys(&env(&[("HAIL_CREDENTIALS_PER_MINUTE", "1")])).is_empty());
    }

    #[test]
    fn signin_settings_default_to_owasp_argon2_and_load_from_file_and_env() {
        let defaults = Config::load(None, &env(&[("HAIL_DATABASE_URL", ENV_URL)])).unwrap();
        assert_eq!(defaults.signin, SigninConfig::default());
        assert_eq!(
            (
                defaults.signin.argon2_memory_kib,
                defaults.signin.argon2_iterations,
                defaults.signin.argon2_parallelism
            ),
            (19_456, 2, 1)
        );
        assert_eq!(defaults.signin.max_password_bytes, 1024);
        assert_eq!(defaults.signin.min_password_chars, 12);
        assert_eq!(defaults.signin.failed_attempts_per_minute, 20);
        assert_eq!(defaults.signin.lockout_threshold, 10);
        assert_eq!(defaults.signin.name_lockout_threshold, 100);
        assert_eq!(
            defaults.signin.known_network_ttl,
            Duration::from_secs(90 * 24 * 3600)
        );
        assert_eq!(defaults.signin.known_networks_per_user, 20);
        assert!(defaults.signin.hash_concurrency >= 1);

        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "hail.toml",
            "[signin]\nargon2_memory_kib = 47104\nargon2_iterations = 1\nlockout_threshold = 5\nhash_queue = 8\nknown_network_ttl_days = 30\n",
        );
        let config = Config::load(
            Some(&path),
            &env(&[
                ("HAIL_DATABASE_URL", ENV_URL),
                ("HAIL_SIGNIN_LOCKOUT_THRESHOLD", "7"),
                ("HAIL_SIGNIN_HASH_CONCURRENCY", "3"),
                ("HAIL_SIGNIN_LOCKOUT_MAX_SECS", "600"),
                ("HAIL_SIGNIN_KNOWN_NETWORKS_PER_USER", "5"),
            ]),
        )
        .unwrap();
        assert_eq!(config.signin.argon2_memory_kib, 47_104);
        assert_eq!(config.signin.argon2_iterations, 1);
        assert_eq!(config.signin.lockout_threshold, 7);
        assert_eq!(config.signin.hash_concurrency, 3);
        assert_eq!(config.signin.hash_queue, 8);
        assert_eq!(config.signin.lockout_max, Duration::from_secs(600));
        let hash = config.signin.hash_settings();
        assert_eq!((hash.memory_kib, hash.concurrency), (47_104, 3));
        assert_eq!(config.signin.settings().lockout.threshold, 7);
        let lockout = config.signin.settings().lockout;
        assert_eq!(lockout.known_network_ttl, time::Duration::days(30));
        assert_eq!(lockout.known_networks_per_user, 5);
    }

    #[test]
    fn signin_settings_outside_their_bounds_are_rejected() {
        let load = |pairs: &[(&str, &str)]| {
            let mut all = vec![("HAIL_DATABASE_URL", ENV_URL)];
            all.extend_from_slice(pairs);
            Config::load(None, &env(&all)).map(|config| config.signin)
        };
        assert!(
            load(&[
                ("HAIL_SIGNIN_ARGON2_MEMORY_KIB", "7168"),
                ("HAIL_SIGNIN_ARGON2_ITERATIONS", "5")
            ])
            .is_ok()
        );
        for (days, kept) in [("1", "1"), ("365", "1000")] {
            let edge = load(&[
                ("HAIL_SIGNIN_KNOWN_NETWORK_TTL_DAYS", days),
                ("HAIL_SIGNIN_KNOWN_NETWORKS_PER_USER", kept),
            ]);
            assert!(edge.is_ok(), "{days} {kept}");
        }
        for (pairs, name) in [
            (
                vec![("HAIL_SIGNIN_ARGON2_MEMORY_KIB", "7167")],
                "signin.argon2_memory_kib",
            ),
            (
                vec![("HAIL_SIGNIN_ARGON2_MEMORY_KIB", "262145")],
                "signin.argon2_memory_kib",
            ),
            (
                vec![("HAIL_SIGNIN_ARGON2_ITERATIONS", "11")],
                "signin.argon2_iterations",
            ),
            (
                vec![
                    ("HAIL_SIGNIN_ARGON2_MEMORY_KIB", "262144"),
                    ("HAIL_SIGNIN_ARGON2_ITERATIONS", "5"),
                ],
                "at most",
            ),
            (
                vec![("HAIL_SIGNIN_NAME_LOCKOUT_THRESHOLD", "100001")],
                "signin.name_lockout_threshold",
            ),
            (
                vec![
                    ("HAIL_SIGNIN_LOCKOUT_THRESHOLD", "50"),
                    ("HAIL_SIGNIN_NAME_LOCKOUT_THRESHOLD", "20"),
                ],
                "signin.name_lockout_threshold",
            ),
            (
                vec![("HAIL_SIGNIN_ARGON2_ITERATIONS", "0")],
                "signin.argon2_iterations",
            ),
            (
                vec![("HAIL_SIGNIN_ARGON2_PARALLELISM", "17")],
                "signin.argon2_parallelism",
            ),
            (
                vec![
                    ("HAIL_SIGNIN_ARGON2_MEMORY_KIB", "7168"),
                    ("HAIL_SIGNIN_ARGON2_ITERATIONS", "4"),
                ],
                "OWASP",
            ),
            (
                vec![("HAIL_SIGNIN_HASH_CONCURRENCY", "0")],
                "signin.hash_concurrency",
            ),
            (
                vec![("HAIL_SIGNIN_KNOWN_NETWORK_TTL_DAYS", "0")],
                "signin.known_network_ttl_days",
            ),
            (
                vec![("HAIL_SIGNIN_KNOWN_NETWORK_TTL_DAYS", "366")],
                "signin.known_network_ttl_days",
            ),
            (
                vec![("HAIL_SIGNIN_KNOWN_NETWORKS_PER_USER", "0")],
                "signin.known_networks_per_user",
            ),
            (
                vec![("HAIL_SIGNIN_KNOWN_NETWORKS_PER_USER", "1001")],
                "signin.known_networks_per_user",
            ),
            (
                vec![("HAIL_SIGNIN_HASH_QUEUE", "10001")],
                "signin.hash_queue",
            ),
            (
                vec![("HAIL_SIGNIN_MAX_PASSWORD_BYTES", "63")],
                "signin.max_password_bytes",
            ),
            (
                vec![("HAIL_SIGNIN_MAX_PASSWORD_BYTES", "4097")],
                "signin.max_password_bytes",
            ),
            (
                vec![("HAIL_SIGNIN_MIN_PASSWORD_CHARS", "7")],
                "signin.min_password_chars",
            ),
            (
                vec![("HAIL_SIGNIN_FAILED_ATTEMPTS_PER_MINUTE", "0")],
                "signin.failed_attempts_per_minute",
            ),
            (
                vec![("HAIL_SIGNIN_LOCKOUT_THRESHOLD", "2")],
                "signin.lockout_threshold",
            ),
            (
                vec![("HAIL_SIGNIN_LOCKOUT_BASE_SECS", "0")],
                "signin.lockout_base_secs",
            ),
            (
                vec![
                    ("HAIL_SIGNIN_LOCKOUT_BASE_SECS", "120"),
                    ("HAIL_SIGNIN_LOCKOUT_MAX_SECS", "60"),
                ],
                "signin.lockout_max_secs",
            ),
            (
                vec![("HAIL_SIGNIN_FAILURE_WINDOW_SECS", "59")],
                "signin.failure_window_secs",
            ),
            (
                vec![
                    ("HAIL_SIGNIN_MIN_PASSWORD_CHARS", "100"),
                    ("HAIL_SIGNIN_MAX_PASSWORD_BYTES", "64"),
                ],
                "signin.min_password_chars",
            ),
        ] {
            let error = load(&pairs).unwrap_err().to_string();
            assert!(error.contains(name), "{pairs:?}: {error}");
        }
    }

    #[test]
    fn trusted_proxies_are_networks_without_host_bits() {
        let proxies = |value: &str| {
            Config::load(
                None,
                &env(&[
                    ("HAIL_DATABASE_URL", ENV_URL),
                    ("HAIL_SERVER_TRUSTED_PROXIES", value),
                ]),
            )
            .map(|config| config.server.trusted_proxies)
        };
        let parsed = proxies("10.0.0.0/8, 2001:db8::/32 ,192.0.2.7").unwrap();
        assert!(parsed.contains("10.255.0.1".parse().unwrap()));
        assert!(parsed.contains("::ffff:10.0.0.1".parse().unwrap()));
        assert!(parsed.contains("2001:db8:1::1".parse().unwrap()));
        assert!(parsed.contains("192.0.2.7".parse().unwrap()));
        assert!(!parsed.contains("192.0.2.8".parse().unwrap()));
        assert!(proxies("").unwrap().is_empty());
        for bad in ["10.0.0.1/8", "10.0.0.0/33", "proxy.local", "::/129"] {
            let error = proxies(bad).unwrap_err().to_string();
            assert!(error.contains("server.trusted_proxies"), "{bad}: {error}");
        }
    }

    #[test]
    fn debug_output_redacts_the_database_url() {
        let config = Config::load(None, &env(&[("HAIL_DATABASE_URL", ENV_URL)])).unwrap();
        let printed = format!("{config:?}");
        assert!(!printed.contains("env_pass_4c1"));
    }

    #[test]
    fn organisation_defaults_derive_the_slug_and_validate() {
        let load = |pairs: &[(&str, &str)]| {
            let mut all = vec![("HAIL_DATABASE_URL", ENV_URL)];
            all.extend_from_slice(pairs);
            Config::load(None, &env(&all))
        };
        let defaults = load(&[]).unwrap().organisation;
        assert_eq!(
            (defaults.name.as_str(), defaults.slug.as_str()),
            ("Hail", "default")
        );
        let derived = load(&[("HAIL_ORGANISATION_NAME", "  Acme Telecom, Inc.  ")])
            .unwrap()
            .organisation;
        assert_eq!(
            (derived.name.as_str(), derived.slug.as_str()),
            ("Acme Telecom, Inc.", "acme-telecom-inc")
        );
        let unconvertible = load(&[("HAIL_ORGANISATION_NAME", "Телеком")])
            .unwrap()
            .organisation;
        assert_eq!(unconvertible.slug, "default");
        let explicit = load(&[
            ("HAIL_ORGANISATION_NAME", "Acme"),
            ("HAIL_ORGANISATION_SLUG", "acme-eu"),
        ])
        .unwrap()
        .organisation;
        assert_eq!(explicit.slug, "acme-eu");
        for bad in ["", "Acme", "-acme", "acme-", "a_b", &"a".repeat(64)] {
            let error = load(&[("HAIL_ORGANISATION_SLUG", bad)])
                .unwrap_err()
                .to_string();
            assert!(error.contains("organisation.slug"), "{bad}: {error}");
        }
        let error = load(&[("HAIL_ORGANISATION_NAME", " ")])
            .unwrap_err()
            .to_string();
        assert!(error.contains("organisation.name"), "{error}");
    }

    #[test]
    fn organisation_toml_layer_loses_to_env_per_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "hail.toml",
            "[database]\nurl = \"postgres://u:p@h/db\"\n[organisation]\nname = \"From File\"\nslug = \"from-file\"\n",
        );
        let from_file = Config::load(Some(&path), &BTreeMap::new())
            .unwrap()
            .organisation;
        assert_eq!(
            (from_file.name.as_str(), from_file.slug.as_str()),
            ("From File", "from-file")
        );
        let mixed = Config::load(Some(&path), &env(&[("HAIL_ORGANISATION_NAME", "From Env")]))
            .unwrap()
            .organisation;
        assert_eq!(
            (mixed.name.as_str(), mixed.slug.as_str()),
            ("From Env", "from-file")
        );
        let derived = write(
            &dir,
            "name-only.toml",
            "[database]\nurl = \"postgres://u:p@h/db\"\n[organisation]\nname = \"Derived Name\"\n",
        );
        let slug_from_env = Config::load(
            Some(&derived),
            &env(&[("HAIL_ORGANISATION_SLUG", "env-slug")]),
        )
        .unwrap()
        .organisation;
        assert_eq!(slug_from_env.slug, "env-slug");
        let unknown = write(
            &dir,
            "unknown.toml",
            "[database]\nurl = \"postgres://u:p@h/db\"\n[organisation]\nlabel = \"x\"\n",
        );
        assert!(Config::load(Some(&unknown), &BTreeMap::new()).is_err());
    }

    #[test]
    fn organisation_name_length_boundary_is_one_hundred_characters() {
        let load = |name: &str| {
            Config::load(
                None,
                &env(&[
                    ("HAIL_DATABASE_URL", ENV_URL),
                    ("HAIL_ORGANISATION_NAME", name),
                ]),
            )
        };
        let longest = "a".repeat(100);
        assert_eq!(load(&longest).unwrap().organisation.name, longest);
        let error = load(&"a".repeat(101)).unwrap_err().to_string();
        assert!(error.contains("organisation.name"), "{error}");
    }
}
