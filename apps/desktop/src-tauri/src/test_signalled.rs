use std::sync::{Arc, Mutex};

use hail_client::engine::{EngineSignal, SignalFuture, SipEvents, StartedEngine};
use hail_sip::EngineError;
use tokio::sync::mpsc as async_mpsc;

use crate::bridge::Bridge;
use crate::commands::SharedBridge;
use crate::launch::Launcher;
use crate::test_client::{RecordingPanel, deps, fake_port, memory};
use crate::test_support::ScratchDir;

struct SignalledEngine(async_mpsc::UnboundedReceiver<EngineSignal>);

impl SipEvents for SignalledEngine {
    fn recv(&mut self) -> SignalFuture<'_> {
        Box::pin(async move {
            match self.0.recv().await {
                Some(signal) => Some(signal),
                None => std::future::pending().await,
            }
        })
    }
}

pub fn signalled_bridge(
    dir: &ScratchDir,
) -> (SharedBridge, async_mpsc::UnboundedSender<EngineSignal>) {
    let (signals, receiver) = async_mpsc::unbounded_channel();
    let receiver = Mutex::new(Some(receiver));
    let mut deps = deps(Arc::default());
    deps.engine = Arc::new(move |_| {
        let events = receiver
            .lock()
            .unwrap()
            .take()
            .ok_or(EngineError::AlreadyRunning)?;
        Ok(StartedEngine {
            port: fake_port(),
            events: Box::new(SignalledEngine(events)),
        })
    });
    let bridge = Arc::new(Bridge::new(
        Some(dir.path().to_path_buf()),
        Launcher::new(deps, memory),
        Arc::new(RecordingPanel::default()),
    ));
    (bridge, signals)
}
