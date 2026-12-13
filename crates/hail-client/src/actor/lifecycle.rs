use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use hail_sip::EngineError;
use serde_json::Value;
use tokio::sync::{oneshot, watch};

use super::{Actor, NETWORK_ATTEMPTS, NETWORK_RETRY, Reply, Work};
use crate::engine::{EngineAccount, LineRegistration, Lines, PortFuture, SipPort};
use crate::error::ErrorCode;
use crate::request::LifecyclePhase;

const RELEASE_WAIT: Duration = Duration::from_secs(5);
const RELEASE_POLL: Duration = Duration::from_millis(50);

pub(super) struct Lifecycle {
    phase: LifecyclePhase,
    deferred: bool,
    released: bool,
    turns: watch::Sender<u64>,
    tail: Option<oneshot::Receiver<()>>,
}

impl Lifecycle {
    pub(super) fn new(phase: LifecyclePhase) -> Lifecycle {
        Lifecycle {
            phase,
            deferred: false,
            released: phase == LifecyclePhase::Background,
            turns: watch::Sender::new(0),
            tail: None,
        }
    }

    fn next(&mut self) -> (Option<oneshot::Receiver<()>>, oneshot::Sender<()>) {
        let (done, finished) = oneshot::channel();
        (self.tail.replace(finished), done)
    }
}

pub(crate) async fn launch_released(port: &dyn SipPort) {
    match retried(|| port.pause_registrations()).await {
        Ok(()) => {}
        Err(EngineError::Stopped) => {
            tracing::debug!("no SIP engine runs to hold the lines back at a background launch");
        }
        Err(error) => {
            tracing::warn!(%error, "the SIP engine did not hold the lines back at a background launch");
        }
    }
}

impl Actor {
    pub(super) fn app_lifecycle(&mut self, phase: LifecyclePhase, reply: Reply) {
        if self.lifecycle.phase == phase {
            self.answer(reply, Ok(Value::Null));
            return;
        }
        self.lifecycle.phase = phase;
        self.lifecycle
            .turns
            .send_modify(|turn| *turn = turn.wrapping_add(1));
        match phase {
            LifecyclePhase::Background if self.calling() => {
                self.lifecycle.deferred = true;
                self.answer(reply, Ok(Value::Null));
            }
            LifecyclePhase::Background => self.release(Some(reply)),
            LifecyclePhase::Foreground => {
                self.lifecycle.deferred = false;
                self.clear_wakes();
                if std::mem::take(&mut self.lifecycle.released) {
                    self.restore();
                }
                self.answer(reply, Ok(Value::Null));
            }
        }
    }

    pub(super) fn settle_lifecycle(&mut self) {
        self.settle_wakes();
        let calling = self.calling();
        if self.background() && calling {
            self.lifecycle.deferred = true;
        }
        if self.lifecycle.deferred && !calling {
            self.lifecycle.deferred = false;
            self.release(None);
        }
    }

    pub(super) fn background(&self) -> bool {
        self.lifecycle.phase == LifecyclePhase::Background
    }

    pub(super) fn calling(&self) -> bool {
        self.calls.model.calls().next().is_some()
    }

    pub(super) fn switch_line(&mut self, account: EngineAccount, on: bool) {
        let port = Arc::clone(&self.port);
        let (previous, done) = self.lifecycle.next();
        self.work.spawn(async move {
            after(previous).await;
            switched(port.as_ref(), account, on).await;
            let _ = done.send(());
            Work::Ended
        });
    }

    fn release(&mut self, reply: Option<Reply>) {
        self.lifecycle.released = true;
        let kept = self.kept_lines();
        let woken = self.wakes.kept();
        let port = Arc::clone(&self.port);
        let lines = Arc::clone(&self.lines);
        let turns = self.lifecycle.turns.subscribe();
        let (previous, done) = self.lifecycle.next();
        let handle = self.work.spawn(async move {
            after(previous).await;
            let paused = retried(|| port.pause_registrations()).await;
            if paused.is_ok() {
                for account in kept {
                    switched(port.as_ref(), account, true).await;
                }
            }
            let _ = done.send(());
            Work::Answer(match paused {
                Ok(()) => {
                    wait_for_release(&lines, turns, woken).await;
                    Ok(Value::Null)
                }
                Err(EngineError::Stopped) => {
                    tracing::debug!("no SIP engine runs to release the registrations");
                    Ok(Value::Null)
                }
                Err(error) => {
                    tracing::warn!(%error, "the SIP engine did not release the registrations");
                    Err(ErrorCode::Failed)
                }
            })
        });
        if let Some(reply) = reply {
            self.pending.insert(handle.id(), reply);
        }
    }

    fn restore(&mut self) {
        if let Err(error) = self.auth.reset_connections() {
            tracing::warn!(%error, "the HTTP connections could not be reset");
        }
        if let Some(provisioning) = &self.provisioning {
            provisioning.network_changed();
        }
        let port = Arc::clone(&self.port);
        let (previous, done) = self.lifecycle.next();
        self.work.spawn(async move {
            after(previous).await;
            match retried(|| port.resume_registrations()).await {
                Ok(()) => {}
                Err(EngineError::Stopped) => {
                    tracing::debug!("no SIP engine runs to register the lines again");
                }
                Err(error) => {
                    tracing::warn!(%error, "the SIP engine did not register the lines again");
                }
            }
            let _ = done.send(());
            Work::Ended
        });
    }
}

async fn after(previous: Option<oneshot::Receiver<()>>) {
    if let Some(previous) = previous {
        let _ = previous.await;
    }
}

async fn switched(port: &dyn SipPort, account: EngineAccount, on: bool) {
    match retried(|| port.set_registration(account, on)).await {
        Ok(()) => {}
        Err(EngineError::Stopped | EngineError::UnknownAccount) => {
            tracing::debug!(on, "the line to switch is no longer in the SIP engine");
        }
        Err(error) => {
            tracing::warn!(%error, on, "the SIP engine did not switch a line");
        }
    }
}

async fn retried<'a>(mut op: impl FnMut() -> PortFuture<'a, ()>) -> Result<(), EngineError> {
    let mut attempt = 1;
    loop {
        match op().await {
            Err(EngineError::Busy) if attempt < NETWORK_ATTEMPTS => {
                attempt += 1;
                tokio::time::sleep(NETWORK_RETRY).await;
            }
            outcome => return outcome,
        }
    }
}

async fn wait_for_release(
    lines: &Lines,
    mut turns: watch::Receiver<u64>,
    woken: watch::Receiver<BTreeSet<String>>,
) {
    let settled = async {
        loop {
            let kept = woken.borrow().clone();
            let held = lines.view().iter().any(|(key, line)| {
                !kept.contains(key)
                    && matches!(
                        line.registration,
                        Some(LineRegistration::Registered | LineRegistration::Registering)
                    )
            });
            if !held {
                return;
            }
            tokio::time::sleep(RELEASE_POLL).await;
        }
    };
    tokio::select! {
        () = settled => {}
        _ = turns.changed() => {}
        () = tokio::time::sleep(RELEASE_WAIT) => {
            tracing::info!("a line still held its registration when the background request ended");
        }
    }
}
