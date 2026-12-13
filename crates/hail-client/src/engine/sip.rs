use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hail_sip::{
    AccountConfig, AccountId, AudioDevice, AudioRole, EngineConfig, EngineError, EngineEvent,
    EventStream, RegistrationFailure, RegistrationState, SipEngine, StopReason,
};

use super::sip_calls::{self, CallIds};
use super::{
    CallFuture, CallOp, EngineAccount, EngineSignal, EngineView, LineRegistration, PortFuture,
    RegistrationFault, SignalFuture, SipEvents, SipPort, StartedEngine, StopFuture,
};

#[derive(Default)]
struct Ids {
    next: u64,
    by_engine: BTreeMap<AccountId, EngineAccount>,
    by_handle: BTreeMap<EngineAccount, AccountId>,
}

#[derive(Default)]
struct IdMap {
    ids: Mutex<Ids>,
}

impl IdMap {
    fn lock(&self) -> MutexGuard<'_, Ids> {
        self.ids.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn handle(&self, account: AccountId) -> EngineAccount {
        let mut ids = self.lock();
        if let Some(handle) = ids.by_engine.get(&account) {
            return *handle;
        }
        ids.next += 1;
        let handle = EngineAccount(ids.next);
        ids.by_engine.insert(account, handle);
        ids.by_handle.insert(handle, account);
        handle
    }

    fn known(&self, account: AccountId) -> Option<EngineAccount> {
        self.lock().by_engine.get(&account).copied()
    }

    fn engine(&self, handle: EngineAccount) -> Result<AccountId, EngineError> {
        self.lock()
            .by_handle
            .get(&handle)
            .copied()
            .ok_or(EngineError::UnknownAccount)
    }

    fn forget(&self, handle: EngineAccount) {
        let mut ids = self.lock();
        if let Some(account) = ids.by_handle.remove(&handle) {
            ids.by_engine.remove(&account);
        }
    }
}

struct SipEnginePort {
    engine: SipEngine,
    ids: Arc<IdMap>,
    calls: Arc<CallIds>,
}

struct SipEngineEvents {
    events: EventStream,
    ids: Arc<IdMap>,
    calls: Arc<CallIds>,
}

pub fn start_sip_engine(config: EngineConfig) -> Result<StartedEngine, EngineError> {
    let (engine, events) = SipEngine::start(config)?;
    let ids = Arc::new(IdMap::default());
    let calls = Arc::new(CallIds::default());
    Ok(StartedEngine {
        port: Arc::new(SipEnginePort {
            engine,
            ids: Arc::clone(&ids),
            calls: Arc::clone(&calls),
        }),
        events: Box::new(SipEngineEvents { events, ids, calls }),
    })
}

fn registration(state: &RegistrationState) -> LineRegistration {
    match state {
        RegistrationState::Registering => LineRegistration::Registering,
        RegistrationState::Registered => LineRegistration::Registered,
        RegistrationState::Unregistered => LineRegistration::Unregistered,
        RegistrationState::Failed { reason, .. } => LineRegistration::Failed(match reason {
            RegistrationFailure::AuthRejected => RegistrationFault::Rejected,
            RegistrationFailure::TlsVerification => RegistrationFault::Tls,
            RegistrationFailure::Timeout | RegistrationFailure::Network => {
                RegistrationFault::Network
            }
            _ => RegistrationFault::Other,
        }),
        _ => LineRegistration::Failed(RegistrationFault::Other),
    }
}

impl SipPort for SipEnginePort {
    fn register(&self, config: AccountConfig) -> PortFuture<'_, EngineAccount> {
        Box::pin(async move {
            let reply = self.engine.register_account(config)?;
            let account = reply.await?;
            Ok(self.ids.handle(account))
        })
    }

    fn update(&self, account: EngineAccount, config: AccountConfig) -> PortFuture<'_, ()> {
        Box::pin(async move {
            let id = self.ids.engine(account)?;
            self.engine.update_account(id, config)?.await
        })
    }

    fn unregister(&self, account: EngineAccount) -> PortFuture<'_, ()> {
        Box::pin(async move {
            let id = self.ids.engine(account)?;
            let outcome = match self.engine.unregister_account(id) {
                Ok(reply) => reply.await,
                Err(error) => Err(error),
            };
            if matches!(outcome, Ok(()) | Err(EngineError::UnknownAccount)) {
                self.ids.forget(account);
            }
            outcome
        })
    }

    fn route_audio(&self, role: AudioRole, device: &AudioDevice) -> Result<(), EngineError> {
        let reply = self.engine.set_audio_device(role, device)?;
        drop(reply);
        Ok(())
    }

    fn snapshot(&self) -> PortFuture<'_, EngineView> {
        Box::pin(async move {
            let snapshot = self.engine.snapshot()?.await?;
            let (calls, transfers) =
                sip_calls::view(&snapshot, &self.calls, |account| self.ids.handle(account));
            Ok(EngineView {
                calls,
                transfers,
                accounts: snapshot
                    .accounts
                    .iter()
                    .map(|summary| {
                        (
                            self.ids.handle(summary.account),
                            summary.registration.as_ref().map(registration),
                        )
                    })
                    .collect(),
            })
        })
    }

    fn submit(&self, op: CallOp) -> CallFuture {
        let account = match &op {
            CallOp::Dial { account, .. } => self.ids.engine(*account),
            _ => Err(EngineError::UnknownAccount),
        };
        sip_calls::submit(&self.engine, &self.calls, op, account)
    }

    fn network_changed(&self) -> PortFuture<'_, ()> {
        Box::pin(async move { self.engine.network_changed()?.await })
    }

    fn audio_session(&self, active: bool) -> PortFuture<'static, ()> {
        match self.engine.set_audio_session(active) {
            Ok(reply) => Box::pin(reply),
            Err(error) => Box::pin(std::future::ready(Err(error))),
        }
    }

    fn pause_registrations(&self) -> PortFuture<'_, ()> {
        Box::pin(async move { self.engine.pause_registrations()?.await })
    }

    fn resume_registrations(&self) -> PortFuture<'_, ()> {
        Box::pin(async move { self.engine.resume_registrations()?.await })
    }

    fn set_registration(&self, account: EngineAccount, on: bool) -> PortFuture<'_, ()> {
        Box::pin(async move {
            let id = self.ids.engine(account)?;
            self.engine.set_registration(id, on)?.await
        })
    }

    fn shutdown(&self) -> StopFuture {
        Box::pin(self.engine.shutdown())
    }
}

impl SipEvents for SipEngineEvents {
    fn recv(&mut self) -> SignalFuture<'_> {
        Box::pin(async move {
            let event = self.events.recv().await?;
            Some(match event {
                EngineEvent::Registration { account, state } => {
                    let handle = match state {
                        RegistrationState::Unregistered => self.ids.known(account),
                        _ => Some(self.ids.handle(account)),
                    };
                    match handle {
                        Some(account) => EngineSignal::Registration {
                            account,
                            state: registration(&state),
                        },
                        None => EngineSignal::Other,
                    }
                }
                EngineEvent::EventsSkipped { count } => EngineSignal::Skipped { count },
                EngineEvent::EngineStopped { reason } => EngineSignal::Stopped {
                    requested: reason == StopReason::Requested,
                },
                other => sip_calls::signal(other, &self.calls, |account| self.ids.handle(account))
                    .unwrap_or(EngineSignal::Other),
            })
        })
    }
}
