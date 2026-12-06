use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::DiagnosticsError;

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub(super) async fn run_blocking<T, F>(work: F) -> Result<T, DiagnosticsError>
where
    T: Send + 'static,
    F: FnOnce(&AtomicBool) -> Result<T, DiagnosticsError> + Send + 'static,
{
    let cancelled = Arc::new(AtomicBool::new(false));
    let _cancel_on_drop = CancelOnDrop(Arc::clone(&cancelled));
    tokio::task::spawn_blocking(move || work(&cancelled))
        .await
        .map_err(|_| DiagnosticsError::Io {
            action: "build the bundle",
            source: io::Error::other("the export task stopped"),
        })?
}
