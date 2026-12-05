use std::cell::Cell;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::Context;
use hail_proto::Secret;
use sqlx::PgPool;
use zeroize::Zeroizing;

use super::seed::{self, FirstAdmin, PasswordSource, SeedError};
use crate::config::Config;
use crate::db;
use crate::passwords::{PasswordHasher, PolicyViolation, normalize_password, normalize_username};
use crate::secrets::shared_mode;
use crate::serve::{self, Signals};
use crate::signin::MAX_USERNAME_BYTES;

pub const ONE_TIME_PASSWORD_CHARS: usize = 24;
const ALPHABET: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const UNBIASED_BELOW: usize = ALPHABET.len() * (256 / ALPHABET.len());
const MAX_PASSWORD_FILE_BYTES: u64 = 16 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum InitError {
    #[error(
        "the database already has an account, so it is initialised; `admin init` creates only the first administrator"
    )]
    AlreadyInitialised,
    #[error("--email must be an e-mail address like admin@example.com")]
    InvalidEmail,
    #[error("cannot read the password file {path}: {reason}")]
    ReadPassword { path: PathBuf, reason: io::Error },
    #[error("the password file {path} is not UTF-8 text")]
    NotUtf8 { path: PathBuf },
    #[error("the password file {path} is larger than {MAX_PASSWORD_FILE_BYTES} bytes")]
    PasswordFileTooLarge { path: PathBuf },
    #[error("the password in {path} breaks the password policy ({})", .violation.label())]
    Policy {
        path: PathBuf,
        violation: PolicyViolation,
    },
    #[error("the system random number generator failed")]
    Random,
    #[error("cannot create the first administrator")]
    Seed(#[from] SeedError),
    #[error("interrupted by a signal, so nothing was created")]
    Interrupted,
    #[error(
        "interrupted by a signal while committing the first administrator; it may or may not exist, and the password printed above works only if it does; run `admin init` again to find out"
    )]
    InterruptedWhileCommitting,
}

pub fn one_time_password() -> Result<Secret, InitError> {
    let mut password = Zeroizing::new(String::with_capacity(ONE_TIME_PASSWORD_CHARS));
    let mut random = Zeroizing::new([0_u8; 64]);
    while password.len() < ONE_TIME_PASSWORD_CHARS {
        getrandom::fill(&mut random[..]).map_err(|_| InitError::Random)?;
        push_unbiased(&mut password, &random[..]);
    }
    Ok(Secret::new(std::mem::take(&mut *password)))
}

fn push_unbiased(password: &mut String, random: &[u8]) {
    for byte in random.iter().map(|byte| usize::from(*byte)) {
        if password.len() == ONE_TIME_PASSWORD_CHARS {
            break;
        }
        if byte < UNBIASED_BELOW {
            password.push(char::from(ALPHABET[byte % ALPHABET.len()]));
        }
    }
}

pub fn read_password_file(path: &Path) -> Result<Secret, InitError> {
    let unreadable = |reason| InitError::ReadPassword {
        path: path.to_owned(),
        reason,
    };
    let file = std::fs::File::open(path).map_err(unreadable)?;
    match shared_mode(&file) {
        Ok(Some(mode)) => tracing::warn!(
            path = %path.display(),
            mode = format!("{mode:o}"),
            "the password file is readable by group or others; make it readable only by its owner (0400 or 0600)"
        ),
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "cannot read the mode of the password file");
        }
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_PASSWORD_FILE_BYTES as usize + 1));
    file.take(MAX_PASSWORD_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() as u64 > MAX_PASSWORD_FILE_BYTES {
        return Err(InitError::PasswordFileTooLarge {
            path: path.to_owned(),
        });
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| InitError::NotUtf8 {
        path: path.to_owned(),
    })?;
    Ok(Secret::new(text))
}

pub fn admin_email(input: &str) -> Result<String, InitError> {
    let email = normalize_username(input);
    let shaped = match email.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && domain.split('.').all(|label| !label.is_empty())
        }
        None => false,
    };
    let clean = !email.chars().any(|c| c.is_control() || c.is_whitespace());
    if shaped && clean && email.len() <= MAX_USERNAME_BYTES {
        Ok(email)
    } else {
        Err(InitError::InvalidEmail)
    }
}

fn first_password(
    config: &Config,
    email: &str,
    password_file: Option<&Path>,
) -> Result<(Secret, PasswordSource), InitError> {
    let Some(path) = password_file else {
        return Ok((one_time_password()?, PasswordSource::Generated));
    };
    let password = read_password_file(path)?;
    config
        .signin
        .settings()
        .policy
        .check(&normalize_password(password.expose()), email)
        .map_err(|violation| InitError::Policy {
            path: path.to_owned(),
            violation,
        })?;
    Ok((password, PasswordSource::File))
}

fn announce(
    out: &mut impl Write,
    email: &str,
    password: &Secret,
    source: PasswordSource,
) -> io::Result<()> {
    writeln!(
        out,
        "created the administrator {email}; the first sign-in asks for a new password"
    )?;
    if source == PasswordSource::Generated {
        writeln!(out, "one-time password: {}", password.expose())?;
    }
    out.flush()
}

async fn create(
    config: &Config,
    pool: &PgPool,
    admin: &FirstAdmin<'_>,
    backend: &Cell<Option<i32>>,
    announced: &Cell<bool>,
) -> anyhow::Result<()> {
    let settings = config.signin.hash_settings();
    let hasher = tokio::task::spawn_blocking(move || PasswordHasher::new(&settings))
        .await
        .context("cannot set up password hashing")?
        .context("cannot set up password hashing")?;
    let mut connection = pool
        .acquire()
        .await
        .context("cannot get a database connection")?;
    let pid: i32 = sqlx::query_scalar("select pg_backend_pid()")
        .fetch_one(&mut *connection)
        .await
        .context("cannot read the database backend id")?;
    backend.set(Some(pid));
    let (mut tx, scope) = seed::locked(&mut connection, &config.organisation)
        .await
        .map_err(InitError::Seed)?;
    seed::create_first_admin(&mut tx, &scope, &hasher, admin)
        .await
        .map_err(InitError::Seed)?
        .ok_or(InitError::AlreadyInitialised)?;
    announce(
        &mut io::stdout().lock(),
        admin.email,
        admin.password,
        admin.source,
    )
    .context("cannot print the result, so nothing was created")?;
    announced.set(true);
    tx.commit().await.context(
        "cannot commit the first administrator: nothing was created and any password printed above is void",
    )?;
    Ok(())
}

pub async fn init(
    config: &Config,
    email: &str,
    password_file: Option<&Path>,
) -> anyhow::Result<()> {
    let email = admin_email(email)?;
    let (password, source) = first_password(config, &email, password_file)?;
    let mut signals = Signals::install().context("cannot install signal handlers")?;
    serve::migrate_on(config, &mut signals).await?;
    let pool = db::pool(&config.database)?;
    let admin = FirstAdmin {
        email: &email,
        password: &password,
        source,
    };
    let backend = Cell::new(None);
    let announced = Cell::new(false);
    let outcome = tokio::select! {
        created = create(config, &pool, &admin, &backend, &announced) => Ok(created),
        () = signals.recv() => Err(if announced.get() {
            InitError::InterruptedWhileCommitting
        } else {
            InitError::Interrupted
        }),
    };
    match outcome {
        Ok(created) => {
            pool.close().await;
            created
        }
        Err(interrupted) => {
            wind_down(&pool, backend.get(), &mut signals).await;
            Err(interrupted.into())
        }
    }
}

async fn wind_down(pool: &PgPool, backend: Option<i32>, signals: &mut Signals) {
    let cancel_and_close = async {
        if let Some(backend) = backend {
            serve::cancel_backend(pool, backend, "admin init").await;
        }
        pool.close().await;
    };
    tokio::select! {
        () = cancel_and_close => {}
        () = signals.recv() => tracing::warn!("second signal received, exiting immediately"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_time_passwords_are_alphanumeric_with_at_least_128_bits() {
        let bits = ONE_TIME_PASSWORD_CHARS as f64 * (ALPHABET.len() as f64).log2();
        assert!(bits >= 128.0, "{bits}");
        assert_eq!(UNBIASED_BELOW % ALPHABET.len(), 0);
        let first = one_time_password().unwrap();
        let second = one_time_password().unwrap();
        for password in [&first, &second] {
            assert_eq!(password.expose().len(), ONE_TIME_PASSWORD_CHARS);
            assert!(password.expose().bytes().all(|b| ALPHABET.contains(&b)));
        }
        assert_ne!(first.expose(), second.expose());
    }

    #[test]
    fn random_bytes_from_248_up_are_skipped_so_no_symbol_is_favoured() {
        let mut password = String::new();
        let random: Vec<u8> = (248..=255).chain([0, 61, 62, 247]).collect();
        push_unbiased(&mut password, &random);
        assert_eq!(password, "A9A9");
        let mut full = String::new();
        push_unbiased(&mut full, &[0; ONE_TIME_PASSWORD_CHARS + 1]);
        assert_eq!(full.len(), ONE_TIME_PASSWORD_CHARS);
    }

    #[test]
    fn a_password_file_loses_one_line_ending_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let cases: [(&[u8], &str); 4] = [
            (b"  pass word \n", "  pass word "),
            (b"password\r\n", "password"),
            (b"password\n\n", "password\n"),
            (b"password", "password"),
        ];
        for (content, expected) in cases {
            let path = dir.path().join("password");
            std::fs::write(&path, content).unwrap();
            assert_eq!(read_password_file(&path).unwrap().expose(), expected);
        }
        let path = dir.path().join("binary");
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(matches!(
            read_password_file(&path),
            Err(InitError::NotUtf8 { .. })
        ));
        std::fs::write(&path, vec![b'a'; MAX_PASSWORD_FILE_BYTES as usize + 1]).unwrap();
        assert!(matches!(
            read_password_file(&path),
            Err(InitError::PasswordFileTooLarge { .. })
        ));
    }

    #[test]
    fn the_admin_name_must_look_like_an_email_address() {
        assert_eq!(admin_email(" Ada@Example.COM ").unwrap(), "ada@example.com");
        for bad in [
            "admin",
            "@example.com",
            "ada@",
            "ada@example",
            "ada@example.",
            "ada@@example.com",
            "a da@example.com",
            "ada@exa\u{7}mple.com",
        ] {
            assert!(
                matches!(admin_email(bad), Err(InitError::InvalidEmail)),
                "{bad}"
            );
        }
    }
}
