use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::time::Duration;

use serde::Deserialize;

use super::{ConfigError, SECONDS_PER_DAY, env_number, within};

const DEFAULT_ARGON2_MEMORY_KIB: u32 = 19 * 1024;
const DEFAULT_ARGON2_ITERATIONS: u32 = 2;
const DEFAULT_ARGON2_PARALLELISM: u32 = 1;
const DEFAULT_HASH_QUEUE: usize = 64;
const DEFAULT_SIGNIN_FAILED_ATTEMPTS_PER_MINUTE: u32 = 20;
const DEFAULT_LOCKOUT_THRESHOLD: u32 = 10;
const DEFAULT_NAME_LOCKOUT_THRESHOLD: u32 = 100;
const DEFAULT_LOCKOUT_BASE_SECS: u64 = 60;
const DEFAULT_LOCKOUT_MAX_SECS: u64 = 900;
const DEFAULT_FAILURE_WINDOW_SECS: u64 = 900;
const DEFAULT_KNOWN_NETWORK_TTL_DAYS: u64 = 90;
const DEFAULT_KNOWN_NETWORKS_PER_USER: u32 = 20;
const ARGON2_MEMORY_KIB: RangeInclusive<u32> = 7 * 1024..=crate::passwords::MAX_MEMORY_KIB;
const ARGON2_ITERATIONS: RangeInclusive<u32> = 1..=crate::passwords::MAX_ITERATIONS;
const ARGON2_PARALLELISM: RangeInclusive<u32> = 1..=crate::passwords::MAX_PARALLELISM;
const ARGON2_MIN_WORK: u64 = 7 * 1024 * 5;
const ARGON2_MAX_WORK: u64 = crate::passwords::MAX_WORK;
const HASH_CONCURRENCY: RangeInclusive<usize> = 1..=256;
const HASH_QUEUE: RangeInclusive<usize> = 0..=10_000;
const MAX_PASSWORD_BYTES: RangeInclusive<usize> = 64..=4096;
const MIN_PASSWORD_CHARS: RangeInclusive<usize> = 8..=128;
const SIGNIN_FAILED_ATTEMPTS_PER_MINUTE: RangeInclusive<u32> = 1..=10_000;
const LOCKOUT_THRESHOLD: RangeInclusive<u32> = 3..=1000;
const NAME_LOCKOUT_THRESHOLD: RangeInclusive<u32> = 3..=100_000;
const LOCKOUT_BASE_SECS: RangeInclusive<u64> = 1..=3600;
const LOCKOUT_MAX_SECS: RangeInclusive<u64> = 1..=SECONDS_PER_DAY;
const FAILURE_WINDOW_SECS: RangeInclusive<u64> = 60..=SECONDS_PER_DAY;
const KNOWN_NETWORK_TTL_DAYS: RangeInclusive<u64> = 1..=365;
const KNOWN_NETWORKS_PER_USER: RangeInclusive<u32> = 1..=1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigninConfig {
    pub argon2_memory_kib: u32,
    pub argon2_iterations: u32,
    pub argon2_parallelism: u32,
    pub hash_concurrency: usize,
    pub hash_queue: usize,
    pub max_password_bytes: usize,
    pub min_password_chars: usize,
    pub failed_attempts_per_minute: u32,
    pub lockout_threshold: u32,
    pub name_lockout_threshold: u32,
    pub lockout_base: Duration,
    pub lockout_max: Duration,
    pub failure_window: Duration,
    pub known_network_ttl: Duration,
    pub known_networks_per_user: u32,
}

fn default_hash_concurrency() -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .clamp(*HASH_CONCURRENCY.start(), *HASH_CONCURRENCY.end())
}

impl Default for SigninConfig {
    fn default() -> SigninConfig {
        SigninConfig {
            argon2_memory_kib: DEFAULT_ARGON2_MEMORY_KIB,
            argon2_iterations: DEFAULT_ARGON2_ITERATIONS,
            argon2_parallelism: DEFAULT_ARGON2_PARALLELISM,
            hash_concurrency: default_hash_concurrency(),
            hash_queue: DEFAULT_HASH_QUEUE,
            max_password_bytes: crate::passwords::DEFAULT_MAX_BYTES,
            min_password_chars: crate::passwords::DEFAULT_MIN_CHARS,
            failed_attempts_per_minute: DEFAULT_SIGNIN_FAILED_ATTEMPTS_PER_MINUTE,
            lockout_threshold: DEFAULT_LOCKOUT_THRESHOLD,
            name_lockout_threshold: DEFAULT_NAME_LOCKOUT_THRESHOLD,
            lockout_base: Duration::from_secs(DEFAULT_LOCKOUT_BASE_SECS),
            lockout_max: Duration::from_secs(DEFAULT_LOCKOUT_MAX_SECS),
            failure_window: Duration::from_secs(DEFAULT_FAILURE_WINDOW_SECS),
            known_network_ttl: Duration::from_secs(
                DEFAULT_KNOWN_NETWORK_TTL_DAYS * SECONDS_PER_DAY,
            ),
            known_networks_per_user: DEFAULT_KNOWN_NETWORKS_PER_USER,
        }
    }
}

fn signed(value: Duration) -> time::Duration {
    time::Duration::seconds(i64::try_from(value.as_secs()).unwrap_or(i64::MAX))
}

impl SigninConfig {
    pub fn hash_settings(&self) -> crate::passwords::HashSettings {
        crate::passwords::HashSettings {
            memory_kib: self.argon2_memory_kib,
            iterations: self.argon2_iterations,
            parallelism: self.argon2_parallelism,
            concurrency: self.hash_concurrency,
            queue: self.hash_queue,
            max_password_bytes: self.max_password_bytes,
        }
    }

    pub fn settings(&self) -> crate::signin::SigninSettings {
        crate::signin::SigninSettings {
            policy: crate::passwords::PasswordPolicy {
                min_chars: self.min_password_chars,
                max_bytes: self.max_password_bytes,
            },
            lockout: crate::signin::LockoutPolicy {
                threshold: self.lockout_threshold,
                name_threshold: self.name_lockout_threshold,
                base: signed(self.lockout_base),
                max: signed(self.lockout_max),
                window: signed(self.failure_window),
                known_network_ttl: signed(self.known_network_ttl),
                known_networks_per_user: self.known_networks_per_user,
            },
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub(super) struct RawSignin {
    argon2_memory_kib: Option<u32>,
    argon2_iterations: Option<u32>,
    argon2_parallelism: Option<u32>,
    hash_concurrency: Option<usize>,
    hash_queue: Option<usize>,
    max_password_bytes: Option<usize>,
    min_password_chars: Option<usize>,
    failed_attempts_per_minute: Option<u32>,
    lockout_threshold: Option<u32>,
    name_lockout_threshold: Option<u32>,
    lockout_base_secs: Option<u64>,
    lockout_max_secs: Option<u64>,
    failure_window_secs: Option<u64>,
    known_network_ttl_days: Option<u64>,
    known_networks_per_user: Option<u32>,
}

impl RawSignin {
    pub(super) fn overlay(self, top: RawSignin) -> RawSignin {
        RawSignin {
            argon2_memory_kib: top.argon2_memory_kib.or(self.argon2_memory_kib),
            argon2_iterations: top.argon2_iterations.or(self.argon2_iterations),
            argon2_parallelism: top.argon2_parallelism.or(self.argon2_parallelism),
            hash_concurrency: top.hash_concurrency.or(self.hash_concurrency),
            hash_queue: top.hash_queue.or(self.hash_queue),
            max_password_bytes: top.max_password_bytes.or(self.max_password_bytes),
            min_password_chars: top.min_password_chars.or(self.min_password_chars),
            failed_attempts_per_minute: top
                .failed_attempts_per_minute
                .or(self.failed_attempts_per_minute),
            lockout_threshold: top.lockout_threshold.or(self.lockout_threshold),
            name_lockout_threshold: top.name_lockout_threshold.or(self.name_lockout_threshold),
            lockout_base_secs: top.lockout_base_secs.or(self.lockout_base_secs),
            lockout_max_secs: top.lockout_max_secs.or(self.lockout_max_secs),
            failure_window_secs: top.failure_window_secs.or(self.failure_window_secs),
            known_network_ttl_days: top.known_network_ttl_days.or(self.known_network_ttl_days),
            known_networks_per_user: top.known_networks_per_user.or(self.known_networks_per_user),
        }
    }
}

pub(super) fn from_env(env: &BTreeMap<String, String>) -> Result<RawSignin, ConfigError> {
    Ok(RawSignin {
        argon2_memory_kib: env_number(env, "HAIL_SIGNIN_ARGON2_MEMORY_KIB")?,
        argon2_iterations: env_number(env, "HAIL_SIGNIN_ARGON2_ITERATIONS")?,
        argon2_parallelism: env_number(env, "HAIL_SIGNIN_ARGON2_PARALLELISM")?,
        hash_concurrency: env_number(env, "HAIL_SIGNIN_HASH_CONCURRENCY")?,
        hash_queue: env_number(env, "HAIL_SIGNIN_HASH_QUEUE")?,
        max_password_bytes: env_number(env, "HAIL_SIGNIN_MAX_PASSWORD_BYTES")?,
        min_password_chars: env_number(env, "HAIL_SIGNIN_MIN_PASSWORD_CHARS")?,
        failed_attempts_per_minute: env_number(env, "HAIL_SIGNIN_FAILED_ATTEMPTS_PER_MINUTE")?,
        lockout_threshold: env_number(env, "HAIL_SIGNIN_LOCKOUT_THRESHOLD")?,
        name_lockout_threshold: env_number(env, "HAIL_SIGNIN_NAME_LOCKOUT_THRESHOLD")?,
        lockout_base_secs: env_number(env, "HAIL_SIGNIN_LOCKOUT_BASE_SECS")?,
        lockout_max_secs: env_number(env, "HAIL_SIGNIN_LOCKOUT_MAX_SECS")?,
        failure_window_secs: env_number(env, "HAIL_SIGNIN_FAILURE_WINDOW_SECS")?,
        known_network_ttl_days: env_number(env, "HAIL_SIGNIN_KNOWN_NETWORK_TTL_DAYS")?,
        known_networks_per_user: env_number(env, "HAIL_SIGNIN_KNOWN_NETWORKS_PER_USER")?,
    })
}

pub(super) fn parse(raw: &RawSignin) -> Result<SigninConfig, ConfigError> {
    let defaults = SigninConfig::default();
    let argon2_memory_kib = within(
        "signin.argon2_memory_kib",
        raw.argon2_memory_kib,
        DEFAULT_ARGON2_MEMORY_KIB,
        &ARGON2_MEMORY_KIB,
    )?;
    let argon2_iterations = within(
        "signin.argon2_iterations",
        raw.argon2_iterations,
        DEFAULT_ARGON2_ITERATIONS,
        &ARGON2_ITERATIONS,
    )?;
    let argon2_parallelism = within(
        "signin.argon2_parallelism",
        raw.argon2_parallelism,
        DEFAULT_ARGON2_PARALLELISM,
        &ARGON2_PARALLELISM,
    )?;
    let work = u64::from(argon2_memory_kib) * u64::from(argon2_iterations);
    if work < ARGON2_MIN_WORK {
        return Err(ConfigError::Invalid(format!(
            "signin.argon2_memory_kib times signin.argon2_iterations must be at least {ARGON2_MIN_WORK} (OWASP minimum, for example 19456 KiB with 2 iterations)"
        )));
    }
    if work > ARGON2_MAX_WORK {
        return Err(ConfigError::Invalid(format!(
            "signin.argon2_memory_kib times signin.argon2_iterations must be at most {ARGON2_MAX_WORK}"
        )));
    }
    let hash_concurrency = within(
        "signin.hash_concurrency",
        raw.hash_concurrency,
        defaults.hash_concurrency,
        &HASH_CONCURRENCY,
    )?;
    let hash_queue = within(
        "signin.hash_queue",
        raw.hash_queue,
        DEFAULT_HASH_QUEUE,
        &HASH_QUEUE,
    )?;
    let max_password_bytes = within(
        "signin.max_password_bytes",
        raw.max_password_bytes,
        defaults.max_password_bytes,
        &MAX_PASSWORD_BYTES,
    )?;
    let min_password_chars = within(
        "signin.min_password_chars",
        raw.min_password_chars,
        defaults.min_password_chars,
        &MIN_PASSWORD_CHARS,
    )?;
    if min_password_chars > max_password_bytes {
        return Err(ConfigError::Invalid(
            "signin.min_password_chars must not exceed signin.max_password_bytes".to_owned(),
        ));
    }
    let failed_attempts_per_minute = within(
        "signin.failed_attempts_per_minute",
        raw.failed_attempts_per_minute,
        DEFAULT_SIGNIN_FAILED_ATTEMPTS_PER_MINUTE,
        &SIGNIN_FAILED_ATTEMPTS_PER_MINUTE,
    )?;
    let lockout_threshold = within(
        "signin.lockout_threshold",
        raw.lockout_threshold,
        DEFAULT_LOCKOUT_THRESHOLD,
        &LOCKOUT_THRESHOLD,
    )?;
    let name_lockout_threshold = within(
        "signin.name_lockout_threshold",
        raw.name_lockout_threshold,
        DEFAULT_NAME_LOCKOUT_THRESHOLD,
        &NAME_LOCKOUT_THRESHOLD,
    )?;
    if name_lockout_threshold < lockout_threshold {
        return Err(ConfigError::Invalid(
            "signin.name_lockout_threshold must not be lower than signin.lockout_threshold"
                .to_owned(),
        ));
    }
    let lockout_base = within(
        "signin.lockout_base_secs",
        raw.lockout_base_secs,
        DEFAULT_LOCKOUT_BASE_SECS,
        &LOCKOUT_BASE_SECS,
    )?;
    let lockout_max = within(
        "signin.lockout_max_secs",
        raw.lockout_max_secs,
        DEFAULT_LOCKOUT_MAX_SECS,
        &LOCKOUT_MAX_SECS,
    )?;
    if lockout_max < lockout_base {
        return Err(ConfigError::Invalid(
            "signin.lockout_max_secs must not be shorter than signin.lockout_base_secs".to_owned(),
        ));
    }
    let failure_window = within(
        "signin.failure_window_secs",
        raw.failure_window_secs,
        DEFAULT_FAILURE_WINDOW_SECS,
        &FAILURE_WINDOW_SECS,
    )?;
    let known_network_ttl_days = within(
        "signin.known_network_ttl_days",
        raw.known_network_ttl_days,
        DEFAULT_KNOWN_NETWORK_TTL_DAYS,
        &KNOWN_NETWORK_TTL_DAYS,
    )?;
    let known_networks_per_user = within(
        "signin.known_networks_per_user",
        raw.known_networks_per_user,
        DEFAULT_KNOWN_NETWORKS_PER_USER,
        &KNOWN_NETWORKS_PER_USER,
    )?;
    Ok(SigninConfig {
        argon2_memory_kib,
        argon2_iterations,
        argon2_parallelism,
        hash_concurrency,
        hash_queue,
        max_password_bytes,
        min_password_chars,
        failed_attempts_per_minute,
        lockout_threshold,
        name_lockout_threshold,
        lockout_base: Duration::from_secs(lockout_base),
        lockout_max: Duration::from_secs(lockout_max),
        failure_window: Duration::from_secs(failure_window),
        known_network_ttl: Duration::from_secs(known_network_ttl_days * SECONDS_PER_DAY),
        known_networks_per_user,
    })
}
