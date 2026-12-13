use std::sync::Arc;
use std::time::Duration;

use hail_sip::EngineError;
use serde_json::Value;
use tokio::sync::{oneshot, watch};

use super::{Actor, NETWORK_ATTEMPTS, NETWORK_RETRY, Reply, Work};
use crate::engine::{LineRegistration, Lines, PortFuture, SipPort};
use crate::error::ErrorCode;
use crate::request::LifecyclePhase;

const RELEASE_WAIT: Duration = Duration::from_secs(5);
const RELEASE_POLL: Duration = Duration::from_millis(50);

type PortOp = for<'a> fn(&'a (dyn SipPort + 'static)) -> PortFuture<'a, ()>;

pub(super) struct Lifecycle {
    phase: LifecyclePhase,
    deferred: bool,
    released: bool,
    turns: watch::Sender<u64>,
    tail: Option<oneshot::Receiver<()>>,
}

impl Lifecycle {
    pub(super) fn new() -> Lifecycle {
        Lifecycle {
            phase: LifecyclePhase::Foreground,
            deferred: false,
            released: false,
            turns: watch::Sender::new(0),
            tail: None,
        }
    }

    fn next(&mut self) -> (Option<oneshot::Receiver<()>>, oneshot::Sender<()>) {
        let (done, finished) = oneshot::channel();
        (self.tail.replace(finished), done)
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
                if std::mem::take(&mut self.lifecycle.released) {
                    self.restore();
                }
                self.answer(reply, Ok(Value::Null));
            }
        }
    }

    pub(super) fn settle_lifecycle(&mut self) {
        if self.lifecycle.deferred && !self.calling() {
            self.lifecycle.deferred = false;
            self.release(None);
        }
    }

    fn calling(&self) -> bool {
        self.calls.model.calls().next().is_some()
    }

    fn release(&mut self, reply: Option<Reply>) {
        self.lifecycle.released = true;
        let port = Arc::clone(&self.port);
        let lines = Arc::clone(&self.lines);
        let turns = self.lifecycle.turns.subscribe();
        let (previous, done) = self.lifecycle.next();
        let handle = self.work.spawn(async move {
            after(previous).await;
            let paused = retried(port.as_ref(), <dyn SipPort>::pause_registrations).await;
            let _ = done.send(());
            Work::Answer(match paused {
                Ok(()) => {
                    wait_for_release(&lines, turns).await;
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
            match retried(port.as_ref(), <dyn SipPort>::resume_registrations).await {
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

async fn retried(port: &(dyn SipPort + 'static), op: PortOp) -> Result<(), EngineError> {
    let mut attempt = 1;
    loop {
        match op(port).await {
            Err(EngineError::Busy) if attempt < NETWORK_ATTEMPTS => {
                attempt += 1;
                tokio::time::sleep(NETWORK_RETRY).await;
            }
            outcome => return outcome,
        }
    }
}

async fn wait_for_release(lines: &Lines, mut turns: watch::Receiver<u64>) {
    let settled = async {
        while lines.view().values().any(|line| {
            matches!(
                line.registration,
                Some(LineRegistration::Registered | LineRegistration::Registering)
            )
        }) {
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
