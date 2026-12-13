use std::fs;
use std::future::Future;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use hail_client::{ErrorCode, ExportTarget, Request};
use time::OffsetDateTime;

use crate::core::HailCore;
use crate::error::{CoreError, joined};

const MAX_DIRECTORY_BYTES: usize = 1024;
const MAX_ATTEMPTS: u32 = 16;
const PREFIX: &str = "hail-diagnostics-";
const EXTENSION: &str = "tar";

#[uniffi::export]
impl HailCore {
    pub async fn export_diagnostics(&self, directory: String) -> Result<String, CoreError> {
        let directory = accepted_directory(&directory).map_err(|reason| {
            tracing::warn!(reason, "the diagnostics directory was refused");
            CoreError::from(ErrorCode::InvalidArgument)
        })?;
        let (client, handle) = self.running()?;
        let version = self.app_version.clone();
        let exported = handle
            .spawn(async move {
                export_into(&directory, SystemTime::now(), |path| {
                    let client = Arc::clone(&client);
                    let target = ExportTarget::new(path, version.clone());
                    async move {
                        client
                            .execute(Request::DiagnosticsExportTo(target))
                            .await
                            .map(drop)
                    }
                })
                .await
            })
            .await
            .map_err(|error| joined(&error))?;
        exported.map_err(CoreError::from)
    }
}

pub(crate) fn accepted_directory(text: &str) -> Result<PathBuf, &'static str> {
    if text.is_empty() || text.len() > MAX_DIRECTORY_BYTES || text.chars().any(char::is_control) {
        return Err("the directory is not a usable path");
    }
    let path = Path::new(text);
    if !path.is_absolute() {
        return Err("the directory must be absolute");
    }
    if path
        .components()
        .any(|part| matches!(part, Component::ParentDir))
    {
        return Err("the directory must not contain .. components");
    }
    let directory: PathBuf = path.components().collect();
    let metadata = fs::symlink_metadata(&directory)
        .map_err(|_| "the directory does not exist or cannot be inspected")?;
    if metadata.file_type().is_symlink() {
        return Err("the directory is a symbolic link");
    }
    if !metadata.is_dir() {
        return Err("the path is not a directory");
    }
    Ok(directory)
}

pub(crate) async fn export_into<W, F>(
    directory: &Path,
    now: SystemTime,
    mut write: W,
) -> Result<String, ErrorCode>
where
    W: FnMut(PathBuf) -> F,
    F: Future<Output = Result<(), ErrorCode>>,
{
    let stem = stem(now);
    for attempt in 1..=MAX_ATTEMPTS {
        let name = candidate(&stem, attempt);
        let path = directory.join(&name);
        match fs::symlink_metadata(&path) {
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(kind = ?error.kind(), "a diagnostics file name could not be checked");
                return Err(ErrorCode::Failed);
            }
        }
        match write(path).await {
            Ok(()) => return Ok(name),
            Err(ErrorCode::AlreadyExists) => continue,
            Err(code) => return Err(code),
        }
    }
    tracing::warn!("no free diagnostics file name was found");
    Err(ErrorCode::AlreadyExists)
}

fn stem(now: SystemTime) -> String {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let moment = i64::try_from(seconds)
        .ok()
        .and_then(|seconds| OffsetDateTime::from_unix_timestamp(seconds).ok())
        .unwrap_or(OffsetDateTime::UNIX_EPOCH);
    format!(
        "{PREFIX}{:04}{:02}{:02}-{:02}{:02}{:02}",
        moment.year(),
        u8::from(moment.month()),
        moment.day(),
        moment.hour(),
        moment.minute(),
        moment.second()
    )
}

fn candidate(stem: &str, attempt: u32) -> String {
    if attempt == 1 {
        format!("{stem}.{EXTENSION}")
    } else {
        format!("{stem}-{attempt}.{EXTENSION}")
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use hail_core::diagnostics::{BundleInfo, DiagnosticsError};
    use hail_core::{Core, CoreConfig};

    use super::*;

    const NOW: Duration = Duration::from_secs(1_796_811_300);
    const FIRST: &str = "hail-diagnostics-20261209-101500.tar";

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Scratch {
            let path = std::env::temp_dir().join(format!(
                "hail-ffi-diagnostics-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Scratch(path)
        }

        fn text(&self, tail: &str) -> String {
            format!("{}{tail}", self.0.display())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn now() -> SystemTime {
        UNIX_EPOCH + NOW
    }

    fn code(error: DiagnosticsError) -> ErrorCode {
        match error {
            DiagnosticsError::Io { source, .. }
                if source.kind() == io::ErrorKind::AlreadyExists =>
            {
                ErrorCode::AlreadyExists
            }
            _ => ErrorCode::Failed,
        }
    }

    #[test]
    fn only_an_existing_directory_that_is_not_a_link_is_accepted() {
        let scratch = Scratch::new();
        fs::create_dir(scratch.0.join("real")).unwrap();
        fs::write(scratch.0.join("file"), b"x").unwrap();
        std::os::unix::fs::symlink(scratch.0.join("real"), scratch.0.join("link")).unwrap();

        assert_eq!(
            accepted_directory(&scratch.text("/real/")),
            Ok(scratch.0.join("real"))
        );
        for refused in [
            String::new(),
            "relative/dir".to_owned(),
            scratch.text("/real/../real"),
            scratch.text("/missing"),
            scratch.text("/file"),
            scratch.text("/link"),
            scratch.text("/link/"),
            scratch.text("/real\n"),
        ] {
            assert!(accepted_directory(&refused).is_err(), "{refused:?}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rust_names_each_bundle_and_never_reuses_or_follows_an_existing_name() {
        let data = Scratch::new();
        let out = Scratch::new();
        let core = Core::start(CoreConfig::new(&data.0)).unwrap();
        let diagnostics = core.diagnostics();
        let info = BundleInfo::new("1.2.3");
        let outside = data.0.join("outside.tar");
        std::os::unix::fs::symlink(
            &outside,
            out.0.join("hail-diagnostics-20261209-101500-3.tar"),
        )
        .unwrap();
        let export = || {
            export_into(&out.0, now(), |path| {
                let diagnostics = diagnostics.clone();
                let info = info.clone();
                async move {
                    diagnostics
                        .export_bundle(&info, &path)
                        .await
                        .map(drop)
                        .map_err(code)
                }
            })
        };

        assert_eq!(export().await.as_deref(), Ok(FIRST));
        let first = fs::read(out.0.join(FIRST)).unwrap();
        assert_eq!(
            export().await.as_deref(),
            Ok("hail-diagnostics-20261209-101500-2.tar")
        );
        assert_eq!(
            export().await.as_deref(),
            Ok("hail-diagnostics-20261209-101500-4.tar")
        );

        assert_eq!(fs::read(out.0.join(FIRST)).unwrap(), first);
        assert!(!outside.exists());
    }

    #[tokio::test]
    async fn a_name_taken_during_the_write_moves_on_and_other_failures_stop() {
        let out = Scratch::new();
        let calls = Cell::new(0);
        let raced = export_into(&out.0, now(), |_| {
            calls.set(calls.get() + 1);
            let answer = if calls.get() == 1 {
                Err(ErrorCode::AlreadyExists)
            } else {
                Ok(())
            };
            async move { answer }
        })
        .await;
        assert_eq!(
            raced.as_deref(),
            Ok("hail-diagnostics-20261209-101500-2.tar")
        );

        calls.set(0);
        let failed = export_into(&out.0, now(), |_| {
            calls.set(calls.get() + 1);
            async { Err(ErrorCode::Failed) }
        })
        .await;
        assert_eq!(failed, Err(ErrorCode::Failed));
        assert_eq!(calls.get(), 1);
    }
}
