use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use argon2::password_hash::Error as PhcError;
use argon2::password_hash::phc::{Output, ParamsString, Salt};
use argon2::{
    ARGON2ID_IDENT, Algorithm, Argon2, Params, PasswordHash, PasswordHasher as _, PasswordVerifier,
    Version,
};
use ring::rand::{SecureRandom, SystemRandom};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use zeroize::Zeroizing;

pub const ALGORITHM: &str = "argon2id";
pub const SALT_BYTES: usize = 16;
pub const OUTPUT_BYTES: usize = 32;
pub const MAX_MEMORY_KIB: u32 = 256 * 1024;
pub const MAX_ITERATIONS: u32 = 10;
pub const MAX_PARALLELISM: u32 = 16;
pub const MAX_WORK: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HashSettings {
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
    pub concurrency: usize,
    pub queue: usize,
    pub max_password_bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HashError {
    #[error("the password hashing queue is full")]
    Busy,
    #[error("the password is longer than the configured limit")]
    TooLong,
    #[error("the Argon2 settings are invalid")]
    InvalidSettings,
    #[error("the stored password hash is malformed or uses unsupported parameters")]
    Malformed,
    #[error("the system random number generator failed")]
    Random,
    #[error("password hashing failed")]
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HashCall {
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
}

pub type HashHook = Arc<dyn Fn(HashCall) + Send + Sync>;

pub fn within_limits(memory_kib: u32, iterations: u32, parallelism: u32) -> bool {
    memory_kib <= MAX_MEMORY_KIB
        && iterations <= MAX_ITERATIONS
        && parallelism <= MAX_PARALLELISM
        && u64::from(memory_kib) * u64::from(iterations) <= MAX_WORK
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Check {
    pub matches: bool,
    pub outdated: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Verdict {
    pub matches: bool,
    pub rehash: Option<String>,
}

impl fmt::Debug for Verdict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Verdict")
            .field("matches", &self.matches)
            .field("rehash", &self.rehash.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Replacement {
    Reused,
    Hashed(String),
}

impl fmt::Debug for Replacement {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Replacement::Reused => formatter.write_str("Reused"),
            Replacement::Hashed(_) => formatter.write_str("Hashed(<redacted>)"),
        }
    }
}

struct Engine {
    params: Params,
    dummy: String,
    hook: Option<HashHook>,
}

impl Engine {
    fn argon2(&self) -> Argon2<'static> {
        Argon2::new(Algorithm::Argon2id, Version::V0x13, self.params.clone())
    }

    fn report(&self, params: &Params) {
        if let Some(hook) = &self.hook {
            hook(HashCall {
                memory_kib: params.m_cost(),
                iterations: params.t_cost(),
                parallelism: params.p_cost(),
            });
        }
    }

    fn hash(&self, password: &[u8]) -> Result<String, HashError> {
        self.report(&self.params);
        let mut salt = [0_u8; SALT_BYTES];
        SystemRandom::new()
            .fill(&mut salt)
            .map_err(|_| HashError::Random)?;
        let phc = self
            .argon2()
            .hash_password_with_salt(password, &salt)
            .map_err(|_| HashError::Failed)?;
        Ok(phc.to_string())
    }

    fn check(&self, stored: &str, password: &[u8]) -> Result<Check, HashError> {
        let phc = PasswordHash::new(stored).map_err(|_| HashError::Malformed)?;
        let params = Params::try_from(&phc).map_err(|_| HashError::Malformed)?;
        let salt_len = phc.salt.as_ref().map_or(0, |salt| salt.len());
        let output_len = phc.hash.as_ref().map_or(0, |hash| hash.len());
        let supported = phc.algorithm.as_str() == ALGORITHM
            && phc.version == Some(Version::V0x13 as u32)
            && within_limits(params.m_cost(), params.t_cost(), params.p_cost())
            && salt_len > 0
            && output_len > 0;
        if !supported {
            return Err(HashError::Malformed);
        }
        self.report(&params);
        let matches = match self.argon2().verify_password(password, &phc) {
            Ok(()) => true,
            Err(PhcError::PasswordInvalid) => false,
            Err(_) => return Err(HashError::Malformed),
        };
        let outdated = params.m_cost() != self.params.m_cost()
            || params.t_cost() != self.params.t_cost()
            || params.p_cost() != self.params.p_cost()
            || !params.keyid().is_empty()
            || !params.data().is_empty()
            || salt_len < SALT_BYTES
            || output_len != OUTPUT_BYTES;
        Ok(Check { matches, outdated })
    }

    fn verify(&self, stored: Option<&str>, password: &[u8]) -> Result<Verdict, HashError> {
        let Some(stored) = stored else {
            self.check(&self.dummy, password)?;
            return Ok(Verdict {
                matches: false,
                rehash: None,
            });
        };
        let check = self.check(stored, password)?;
        let rehash = if check.matches && check.outdated {
            Some(self.hash(password)?)
        } else {
            None
        };
        Ok(Verdict {
            matches: check.matches,
            rehash,
        })
    }

    fn replace(&self, stored: &str, password: &[u8]) -> Result<Replacement, HashError> {
        if self.check(stored, password)?.matches {
            return Ok(Replacement::Reused);
        }
        self.hash(password).map(Replacement::Hashed)
    }
}

fn unreachable_hash(params: &Params) -> Result<String, HashError> {
    let mut salt = [0_u8; SALT_BYTES];
    let mut output = [0_u8; OUTPUT_BYTES];
    let random = SystemRandom::new();
    random.fill(&mut salt).map_err(|_| HashError::Random)?;
    random.fill(&mut output).map_err(|_| HashError::Random)?;
    let phc = PasswordHash {
        algorithm: ARGON2ID_IDENT,
        version: Some(Version::V0x13 as u32),
        params: ParamsString::try_from(params).map_err(|_| HashError::InvalidSettings)?,
        salt: Some(Salt::new(&salt).map_err(|_| HashError::InvalidSettings)?),
        hash: Some(Output::new(&output).map_err(|_| HashError::InvalidSettings)?),
    };
    Ok(phc.to_string())
}

struct Shared {
    engine: Engine,
    max_password_bytes: usize,
    workers: Arc<Semaphore>,
    queue: Arc<Semaphore>,
    jobs: AtomicU64,
}

#[derive(Clone)]
pub struct PasswordHasher {
    shared: Arc<Shared>,
}

impl fmt::Debug for PasswordHasher {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let params = &self.shared.engine.params;
        formatter
            .debug_struct("PasswordHasher")
            .field("memory_kib", &params.m_cost())
            .field("iterations", &params.t_cost())
            .field("parallelism", &params.p_cost())
            .finish_non_exhaustive()
    }
}

pub struct HashTicket {
    queue: OwnedSemaphorePermit,
    shared: Arc<Shared>,
}

impl fmt::Debug for HashTicket {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("HashTicket")
    }
}

impl PasswordHasher {
    pub fn new(settings: &HashSettings) -> Result<PasswordHasher, HashError> {
        PasswordHasher::observed(settings, None)
    }

    pub fn observed(
        settings: &HashSettings,
        hook: Option<HashHook>,
    ) -> Result<PasswordHasher, HashError> {
        if settings.concurrency == 0
            || settings.max_password_bytes == 0
            || !within_limits(
                settings.memory_kib,
                settings.iterations,
                settings.parallelism,
            )
        {
            return Err(HashError::InvalidSettings);
        }
        let params = Params::new(
            settings.memory_kib,
            settings.iterations,
            settings.parallelism,
            Some(OUTPUT_BYTES),
        )
        .map_err(|_| HashError::InvalidSettings)?;
        let dummy = unreachable_hash(&params)?;
        let engine = Engine {
            params,
            dummy,
            hook,
        };
        let slots = settings
            .concurrency
            .checked_add(settings.queue)
            .filter(|slots| *slots <= Semaphore::MAX_PERMITS)
            .ok_or(HashError::InvalidSettings)?;
        Ok(PasswordHasher {
            shared: Arc::new(Shared {
                engine,
                max_password_bytes: settings.max_password_bytes,
                workers: Arc::new(Semaphore::new(settings.concurrency)),
                queue: Arc::new(Semaphore::new(slots)),
                jobs: AtomicU64::new(0),
            }),
        })
    }

    pub fn ticket(&self) -> Result<HashTicket, HashError> {
        let queue = self
            .shared
            .queue
            .clone()
            .try_acquire_owned()
            .map_err(|_| HashError::Busy)?;
        Ok(HashTicket {
            queue,
            shared: self.shared.clone(),
        })
    }

    pub fn max_password_bytes(&self) -> usize {
        self.shared.max_password_bytes
    }

    pub fn jobs(&self) -> u64 {
        self.shared.jobs.load(Ordering::SeqCst)
    }

    pub fn is_current(&self, stored: &str) -> bool {
        let Ok(phc) = PasswordHash::new(stored) else {
            return false;
        };
        let Ok(params) = Params::try_from(&phc) else {
            return false;
        };
        let current = &self.shared.engine.params;
        phc.algorithm.as_str() == ALGORITHM
            && phc.version == Some(Version::V0x13 as u32)
            && params.m_cost() == current.m_cost()
            && params.t_cost() == current.t_cost()
            && params.p_cost() == current.p_cost()
    }
}

impl HashTicket {
    async fn run<T, F>(self, password: Zeroizing<Vec<u8>>, job: F) -> Result<T, HashError>
    where
        T: Send + 'static,
        F: FnOnce(&Engine, &[u8]) -> Result<T, HashError> + Send + 'static,
    {
        if password.len() > self.shared.max_password_bytes {
            return Err(HashError::TooLong);
        }
        let worker = self
            .shared
            .workers
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| HashError::Failed)?;
        let HashTicket { queue, shared } = self;
        let task = tokio::task::spawn_blocking(move || {
            let held = (queue, worker);
            shared.jobs.fetch_add(1, Ordering::SeqCst);
            let result = job(&shared.engine, &password);
            drop(password);
            drop(held);
            result
        });
        task.await.map_err(|_| HashError::Failed)?
    }

    pub async fn hash(self, password: Zeroizing<Vec<u8>>) -> Result<String, HashError> {
        self.run(password, |engine, password| engine.hash(password))
            .await
    }

    pub async fn verify(
        self,
        stored: Option<String>,
        password: Zeroizing<Vec<u8>>,
    ) -> Result<Verdict, HashError> {
        self.run(password, move |engine, password| {
            engine.verify(stored.as_deref(), password)
        })
        .await
    }

    pub async fn check(
        self,
        stored: String,
        password: Zeroizing<Vec<u8>>,
    ) -> Result<Check, HashError> {
        self.run(password, move |engine, password| {
            engine.check(&stored, password)
        })
        .await
    }

    pub async fn replace(
        self,
        stored: String,
        password: Zeroizing<Vec<u8>>,
    ) -> Result<Replacement, HashError> {
        self.run(password, move |engine, password| {
            engine.replace(&stored, password)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: HashSettings = HashSettings {
        memory_kib: 64,
        iterations: 1,
        parallelism: 1,
        concurrency: 1,
        queue: 0,
        max_password_bytes: 1024,
    };

    fn bytes(text: &str) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(text.as_bytes().to_vec())
    }

    #[tokio::test]
    async fn hashes_are_salted_argon2id_and_verify_only_the_right_password() {
        let hasher = PasswordHasher::new(&FAST).unwrap();
        let first = hasher
            .ticket()
            .unwrap()
            .hash(bytes("correct horse battery"))
            .await
            .unwrap();
        let second = hasher
            .ticket()
            .unwrap()
            .hash(bytes("correct horse battery"))
            .await
            .unwrap();
        assert!(first.starts_with("$argon2id$v=19$m=64,t=1,p=1$"), "{first}");
        assert_ne!(first, second);
        let right = hasher
            .ticket()
            .unwrap()
            .verify(Some(first.clone()), bytes("correct horse battery"))
            .await
            .unwrap();
        assert!(right.matches && right.rehash.is_none());
        let wrong = hasher
            .ticket()
            .unwrap()
            .verify(Some(first), bytes("correct horse batterz"))
            .await
            .unwrap();
        assert!(!wrong.matches);
        assert_eq!(hasher.jobs(), 4);
    }

    #[tokio::test]
    async fn the_dummy_check_runs_argon2_and_never_matches() {
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded = calls.clone();
        let hook: HashHook = Arc::new(move |call| recorded.lock().unwrap().push(call));
        let observed = PasswordHasher::observed(&FAST, Some(hook)).unwrap();
        assert!(calls.lock().unwrap().is_empty());
        let verdict = observed
            .ticket()
            .unwrap()
            .verify(None, bytes("anything"))
            .await
            .unwrap();
        assert!(!verdict.matches);
        let seen = calls.lock().unwrap().clone();
        assert_eq!(
            seen,
            vec![HashCall {
                memory_kib: FAST.memory_kib,
                iterations: FAST.iterations,
                parallelism: FAST.parallelism,
            }]
        );
        let hasher = PasswordHasher::new(&FAST).unwrap();
        let verdict = hasher
            .ticket()
            .unwrap()
            .verify(None, bytes(""))
            .await
            .unwrap();
        assert!(!verdict.matches);
        assert_eq!(hasher.jobs(), 1);
    }

    #[tokio::test]
    async fn outdated_parameters_are_rehashed_after_a_match() {
        let old = PasswordHasher::new(&FAST).unwrap();
        let stored = old
            .ticket()
            .unwrap()
            .hash(bytes("long enough password"))
            .await
            .unwrap();
        let current = PasswordHasher::new(&HashSettings {
            memory_kib: 128,
            ..FAST
        })
        .unwrap();
        assert!(!current.is_current(&stored));
        let verdict = current
            .ticket()
            .unwrap()
            .verify(Some(stored), bytes("long enough password"))
            .await
            .unwrap();
        let rehashed = verdict.rehash.unwrap();
        assert!(rehashed.contains("$m=128,t=1,p=1$"), "{rehashed}");
        assert!(current.is_current(&rehashed));
    }

    fn stored(memory_kib: u32, iterations: u32) -> String {
        format!(
            "$argon2id$v=19$m={memory_kib},t={iterations},p=1$c29tZXNhbHRzb21lc2FsdA$aW5wdXRpbnB1dGlucHV0aW5wdXRpbnB1dGlucHV0aW4"
        )
    }

    #[test]
    fn foreign_or_oversized_hashes_are_refused_before_hashing() {
        let calls = Arc::new(AtomicU64::new(0));
        let counted = calls.clone();
        let hook: HashHook = Arc::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        let hasher = PasswordHasher::observed(&FAST, Some(hook)).unwrap();
        let engine = &hasher.shared.engine;
        let argon2i = "$argon2i$v=19$m=64,t=1,p=1$c29tZXNhbHRzb21lc2FsdA$aW5wdXRpbnB1dGlucHV0aW5wdXRpbnB1dGlucHV0aW4";
        let refused = [
            argon2i.to_owned(),
            stored(MAX_MEMORY_KIB + 1, 1),
            stored(64, MAX_ITERATIONS + 1),
            stored(MAX_MEMORY_KIB, 5),
            "not a hash".to_owned(),
            String::new(),
        ];
        for text in &refused {
            assert_eq!(
                engine.check(text, b"password").unwrap_err(),
                HashError::Malformed,
                "{text}"
            );
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(within_limits(MAX_MEMORY_KIB, 4, 1));
        assert!(!within_limits(MAX_MEMORY_KIB, 5, 1));
        assert!(!within_limits(64, 1, MAX_PARALLELISM + 1));
    }

    #[tokio::test]
    async fn passwords_over_the_limit_are_refused_without_hashing() {
        let hasher = PasswordHasher::new(&FAST).unwrap();
        let refused = hasher
            .ticket()
            .unwrap()
            .verify(None, Zeroizing::new(vec![b'a'; 1025]))
            .await
            .unwrap_err();
        assert_eq!(refused, HashError::TooLong);
        assert_eq!(hasher.jobs(), 0);
        let accepted = hasher
            .ticket()
            .unwrap()
            .hash(Zeroizing::new(vec![b'a'; 1024]))
            .await;
        assert!(accepted.is_ok());
        assert_eq!(hasher.jobs(), 1);
    }

    #[tokio::test]
    async fn a_full_queue_refuses_tickets_instead_of_waiting() {
        let hasher = PasswordHasher::new(&HashSettings { queue: 1, ..FAST }).unwrap();
        let first = hasher.ticket().unwrap();
        let second = hasher.ticket().unwrap();
        assert_eq!(hasher.ticket().unwrap_err(), HashError::Busy);
        drop(first);
        let third = hasher.ticket().unwrap();
        drop((second, third));
    }

    #[test]
    fn debug_output_hides_hashes() {
        let verdict = Verdict {
            matches: true,
            rehash: Some("$argon2id$secret-hash".to_owned()),
        };
        let replacement = Replacement::Hashed("$argon2id$secret-hash".to_owned());
        let hasher = PasswordHasher::new(&FAST).unwrap();
        for text in [
            format!("{verdict:?}"),
            format!("{replacement:?}"),
            format!("{hasher:?}"),
        ] {
            assert!(!text.contains("argon2id$"), "{text}");
        }
    }
}
