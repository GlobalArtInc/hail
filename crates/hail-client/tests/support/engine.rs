use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use hail_client::engine::{
    CallFuture, CallOp, CallView, EngineAccount, EngineSignal, EngineView, LineRegistration,
    PortFuture, SignalFuture, SipEvents, SipPort, StartEngine, StartedEngine, StopFuture,
    TransferView,
};
use hail_core::call_model::EngineCall;
use hail_sip::{AccountConfig, AudioDevice, AudioRole, EngineError};
use tokio::sync::{mpsc, watch};

pub enum FakeSignal {
    Signal(EngineSignal),
    Panic,
}

pub struct FakePort {
    next: AtomicU64,
    pub registered: Mutex<Vec<(EngineAccount, String)>>,
    pub configs: Mutex<Vec<String>>,
    pub routes: Mutex<Vec<(AudioRole, AudioDevice)>>,
    pub snapshots: AtomicU64,
    pub stopped: AtomicBool,
    pub hold: watch::Sender<bool>,
    pub held_snapshot: watch::Sender<bool>,
    pub held_replies: watch::Sender<bool>,
    pub ops: Mutex<Vec<CallOp>>,
    pub refuse: Mutex<Option<EngineError>>,
    pub calls: Mutex<Vec<CallView>>,
    pub transfers: Mutex<Vec<TransferView>>,
    pub network_changes: AtomicU64,
    pub network_busy: AtomicU64,
    pub audio_sessions: Mutex<Vec<bool>>,
    pub audio_refusals: Mutex<VecDeque<EngineError>>,
    pub held_pause: watch::Sender<bool>,
    pub held_release: watch::Sender<bool>,
    pub lifecycle: Mutex<Vec<&'static str>>,
    pub switches: Mutex<Vec<(EngineAccount, bool)>>,
    pub paused: AtomicBool,
    next_call: AtomicU64,
    signals: mpsc::UnboundedSender<FakeSignal>,
}

impl FakePort {
    pub fn signal(&self, signal: EngineSignal) {
        let _ = self.signals.send(FakeSignal::Signal(signal));
    }

    pub fn panic_events(&self) {
        let _ = self.signals.send(FakeSignal::Panic);
    }

    pub fn ops(&self) -> Vec<CallOp> {
        self.ops.lock().unwrap().clone()
    }

    pub fn refuse_next(&self, error: EngineError) {
        *self.refuse.lock().unwrap() = Some(error);
    }

    fn announcements(&self, states: &[LineRegistration]) -> Vec<EngineSignal> {
        let accounts: Vec<EngineAccount> = self
            .registered
            .lock()
            .unwrap()
            .iter()
            .map(|(account, _)| *account)
            .collect();
        accounts
            .into_iter()
            .flat_map(|account| {
                states.iter().map(move |state| EngineSignal::Registration {
                    account,
                    state: state.clone(),
                })
            })
            .collect()
    }

    pub fn lifecycle(&self) -> Vec<&'static str> {
        self.lifecycle.lock().unwrap().clone()
    }

    pub fn view(&self) -> EngineView {
        EngineView {
            accounts: self
                .registered
                .lock()
                .unwrap()
                .iter()
                .map(|(account, _)| (*account, Some(LineRegistration::Registered)))
                .collect(),
            calls: self.calls.lock().unwrap().clone(),
            transfers: self.transfers.lock().unwrap().clone(),
        }
    }
}

impl SipPort for FakePort {
    fn register(&self, config: AccountConfig) -> PortFuture<'_, EngineAccount> {
        Box::pin(async move {
            let mut open = self.hold.subscribe();
            let _ = open.wait_for(|held| !held).await;
            let account = EngineAccount(self.next.fetch_add(1, Ordering::SeqCst) + 1);
            self.configs.lock().unwrap().push(format!("{config:?}"));
            self.registered
                .lock()
                .unwrap()
                .push((account, config.aor.clone()));
            if !self.paused.load(Ordering::SeqCst) {
                self.signal(EngineSignal::Registration {
                    account,
                    state: LineRegistration::Registered,
                });
            }
            Ok(account)
        })
    }

    fn update(&self, _: EngineAccount, config: AccountConfig) -> PortFuture<'_, ()> {
        Box::pin(async move {
            self.configs.lock().unwrap().push(format!("{config:?}"));
            Ok(())
        })
    }

    fn unregister(&self, account: EngineAccount) -> PortFuture<'_, ()> {
        Box::pin(async move {
            self.registered
                .lock()
                .unwrap()
                .retain(|(registered, _)| *registered != account);
            Ok(())
        })
    }

    fn route_audio(&self, role: AudioRole, device: &AudioDevice) -> Result<(), EngineError> {
        self.routes.lock().unwrap().push((role, device.clone()));
        Ok(())
    }

    fn snapshot(&self) -> PortFuture<'_, EngineView> {
        let view = self.view();
        let mut held = self.held_snapshot.subscribe();
        self.snapshots.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let _ = held.wait_for(|held| !held).await;
            Ok(view)
        })
    }

    fn submit(&self, op: CallOp) -> CallFuture {
        let creates = matches!(op, CallOp::Dial { .. } | CallOp::AcceptTransfer(_));
        self.ops.lock().unwrap().push(op);
        let outcome = match self.refuse.lock().unwrap().take() {
            Some(error) => Err(error),
            None if creates => Ok(Some(EngineCall::new(
                self.next_call.fetch_add(1, Ordering::SeqCst) + 1,
            ))),
            None => Ok(None),
        };
        let mut held = self.held_replies.subscribe();
        Box::pin(async move {
            let _ = held.wait_for(|held| !held).await;
            outcome
        })
    }

    fn network_changed(&self) -> PortFuture<'_, ()> {
        self.network_changes.fetch_add(1, Ordering::SeqCst);
        let busy = self
            .network_busy
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok();
        Box::pin(async move { if busy { Err(EngineError::Busy) } else { Ok(()) } })
    }

    fn audio_session(&self, active: bool) -> PortFuture<'static, ()> {
        self.audio_sessions.lock().unwrap().push(active);
        let outcome = self.audio_refusals.lock().unwrap().pop_front();
        Box::pin(std::future::ready(outcome.map_or(Ok(()), Err)))
    }

    fn pause_registrations(&self) -> PortFuture<'_, ()> {
        let mut paused = self.held_pause.subscribe();
        Box::pin(async move {
            let _ = paused.wait_for(|held| !held).await;
            self.paused.store(true, Ordering::SeqCst);
            self.lifecycle.lock().unwrap().push("pause");
            let signals = self.announcements(&[LineRegistration::Unregistered]);
            let mut released = self.held_release.subscribe();
            let held = *released.borrow();
            if held {
                let sender = self.signals.clone();
                tokio::spawn(async move {
                    let _ = released.wait_for(|held| !held).await;
                    for signal in signals {
                        let _ = sender.send(FakeSignal::Signal(signal));
                    }
                });
            } else {
                for signal in signals {
                    self.signal(signal);
                }
            }
            Ok(())
        })
    }

    fn resume_registrations(&self) -> PortFuture<'_, ()> {
        self.paused.store(false, Ordering::SeqCst);
        self.lifecycle.lock().unwrap().push("resume");
        for signal in
            self.announcements(&[LineRegistration::Registering, LineRegistration::Registered])
        {
            self.signal(signal);
        }
        Box::pin(async { Ok(()) })
    }

    fn set_registration(&self, account: EngineAccount, on: bool) -> PortFuture<'_, ()> {
        self.switches.lock().unwrap().push((account, on));
        let states: &[LineRegistration] = if on {
            &[LineRegistration::Registering, LineRegistration::Registered]
        } else {
            &[LineRegistration::Unregistered]
        };
        for state in states {
            self.signal(EngineSignal::Registration {
                account,
                state: state.clone(),
            });
        }
        Box::pin(async { Ok(()) })
    }

    fn shutdown(&self) -> StopFuture {
        self.stopped.store(true, Ordering::SeqCst);
        self.hold.send_replace(false);
        Box::pin(async {})
    }
}

struct FakeEvents {
    receiver: mpsc::UnboundedReceiver<FakeSignal>,
}

impl SipEvents for FakeEvents {
    fn recv(&mut self) -> SignalFuture<'_> {
        Box::pin(async move {
            match self.receiver.recv().await? {
                FakeSignal::Signal(signal) => Some(signal),
                FakeSignal::Panic => panic!("the fake engine event stream failed"),
            }
        })
    }
}

pub fn fake_engine() -> (Arc<FakePort>, StartEngine) {
    let (signals, receiver) = mpsc::unbounded_channel();
    let port = Arc::new(FakePort {
        next: AtomicU64::new(0),
        registered: Mutex::new(Vec::new()),
        configs: Mutex::new(Vec::new()),
        routes: Mutex::new(Vec::new()),
        snapshots: AtomicU64::new(0),
        stopped: AtomicBool::new(false),
        hold: watch::Sender::new(false),
        held_snapshot: watch::Sender::new(false),
        held_replies: watch::Sender::new(false),
        ops: Mutex::new(Vec::new()),
        refuse: Mutex::new(None),
        calls: Mutex::new(Vec::new()),
        transfers: Mutex::new(Vec::new()),
        network_changes: AtomicU64::new(0),
        network_busy: AtomicU64::new(0),
        audio_sessions: Mutex::new(Vec::new()),
        audio_refusals: Mutex::new(VecDeque::new()),
        held_pause: watch::Sender::new(false),
        held_release: watch::Sender::new(false),
        lifecycle: Mutex::new(Vec::new()),
        switches: Mutex::new(Vec::new()),
        paused: AtomicBool::new(false),
        next_call: AtomicU64::new(100),
        signals,
    });
    let events = Mutex::new(Some(FakeEvents { receiver }));
    let started = Arc::clone(&port);
    let start: StartEngine = Arc::new(move |_| {
        let events = events
            .lock()
            .unwrap()
            .take()
            .ok_or(EngineError::AlreadyRunning)?;
        Ok(StartedEngine {
            port: started.clone(),
            events: Box::new(events),
        })
    });
    (port, start)
}
