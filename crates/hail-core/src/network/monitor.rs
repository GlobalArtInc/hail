use std::sync::Arc;

use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::detector::{Detector, Step};
use super::{InvalidWatchSettings, NetworkWatch, WatchSettings};
use crate::provisioning::Timer;

pub struct NetworkChanges {
    receiver: watch::Receiver<u64>,
    task: JoinHandle<()>,
}

impl NetworkChanges {
    pub fn start(
        watch: Arc<dyn NetworkWatch>,
        timer: Arc<dyn Timer>,
        settings: WatchSettings,
        runtime: &Handle,
    ) -> Result<NetworkChanges, InvalidWatchSettings> {
        settings.validate()?;
        let (sender, receiver) = watch::channel(0);
        let task = runtime.spawn(run(watch, timer, settings, sender));
        Ok(NetworkChanges { receiver, task })
    }

    pub async fn changed(&mut self) -> bool {
        self.receiver.changed().await.is_ok()
    }
}

impl Drop for NetworkChanges {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn run(
    watch: Arc<dyn NetworkWatch>,
    timer: Arc<dyn Timer>,
    settings: WatchSettings,
    sender: watch::Sender<u64>,
) {
    let mut detector = Detector::new(settings.debounce);
    let mut failing = false;
    loop {
        let now = timer.now();
        let next = match watch.current() {
            Ok(state) => {
                failing = false;
                match detector.observe(state, now) {
                    Step::Quiet => now + settings.poll,
                    Step::Settle(at) => at,
                    Step::Changed => {
                        tracing::info!("the network changed");
                        sender.send_modify(|generation| *generation = generation.wrapping_add(1));
                        now + settings.poll
                    }
                }
            }
            Err(error) => {
                if !failing {
                    tracing::warn!(%error, "the network addresses cannot be read");
                }
                failing = true;
                now + settings.poll
            }
        };
        if sender.is_closed() {
            return;
        }
        timer.sleep_until(next).await;
    }
}
