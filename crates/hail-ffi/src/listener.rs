use std::io;
use std::sync::Arc;
use std::thread;

use hail_client::Subscription;
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use crate::logs::guarded;

#[uniffi::export(with_foreign)]
pub trait StateListener: Send + Sync {
    fn on_message(&self, message: String);
    fn on_closed(&self);
}

fn run(handle: &Handle, mut subscription: Subscription, listener: &dyn StateListener) {
    while let Some(message) = handle.block_on(subscription.recv()) {
        let Ok(text) = serde_json::to_string(&message) else {
            tracing::error!("a state message could not be encoded; the state stream stops");
            return;
        };
        if !guarded(|| listener.on_message(text)) {
            tracing::error!("the state listener failed; the state stream stops");
            return;
        }
    }
    tracing::info!("the state stream ended");
}

fn close(listener: &dyn StateListener) {
    if !guarded(|| listener.on_closed()) {
        tracing::error!("the state listener failed while the state stream closed");
    }
}

pub(crate) fn deliver(
    handle: Handle,
    subscription: Subscription,
    listener: Arc<dyn StateListener>,
    finished: oneshot::Sender<()>,
) -> io::Result<()> {
    thread::Builder::new()
        .name("hail-ffi-state".to_owned())
        .spawn(move || {
            run(&handle, subscription, listener.as_ref());
            close(listener.as_ref());
            drop(finished);
        })?;
    Ok(())
}
