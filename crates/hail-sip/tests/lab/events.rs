use std::time::{Duration, Instant};

use hail_sip::{
    AccountConfig, AccountId, CallId, CallState, EngineError, EngineEvent, EventStream,
    RegistrationFailure, RegistrationState, SipEngine, TerminationReason, TransferId,
    TransferState,
};

use crate::support::{EVENT_WAIT, Lab, OWNER};

pub(crate) async fn next_event(events: &mut EventStream) -> Option<EngineEvent> {
    tokio::time::timeout(EVENT_WAIT, events.recv())
        .await
        .expect("timed out waiting for an engine event")
}

pub(crate) async fn until(
    events: &mut EventStream,
    wanted: impl Fn(&EngineEvent) -> bool,
) -> Vec<EngineEvent> {
    let mut seen = Vec::new();
    loop {
        let event = tokio::time::timeout(EVENT_WAIT, events.recv())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for an engine event; saw {seen:?}"))
            .unwrap_or_else(|| panic!("event stream ended; saw {seen:?}"));
        let done = wanted(&event);
        seen.push(event);
        if done {
            return seen;
        }
    }
}

pub(crate) fn registration(
    account: AccountId,
    wanted: fn(&RegistrationState) -> bool,
) -> impl Fn(&EngineEvent) -> bool {
    move |event| matches!(event, EngineEvent::Registration { account: id, state } if *id == account && wanted(state))
}

pub(crate) fn registered(state: &RegistrationState) -> bool {
    *state == RegistrationState::Registered
}

pub(crate) fn failed(state: &RegistrationState) -> bool {
    matches!(state, RegistrationState::Failed { .. })
}

pub(crate) fn unregistered(state: &RegistrationState) -> bool {
    *state == RegistrationState::Unregistered
}

pub(crate) fn call_state(
    call: CallId,
    wanted: fn(&CallState) -> bool,
) -> impl Fn(&EngineEvent) -> bool {
    move |event| matches!(event, EngineEvent::CallState { call: id, state } if *id == call && wanted(state))
}

pub(crate) fn established(state: &CallState) -> bool {
    *state == CallState::Established
}

pub(crate) fn terminated(state: &CallState) -> bool {
    matches!(state, CallState::Terminated { .. })
}

pub(crate) fn termination(
    events: &[EngineEvent],
    call: CallId,
) -> (TerminationReason, Option<u16>) {
    events
        .iter()
        .find_map(|event| match event {
            EngineEvent::CallState {
                call: id,
                state:
                    CallState::Terminated {
                        reason, sip_status, ..
                    },
            } if *id == call => Some((reason.clone(), *sip_status)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no termination of {call} in {events:?}"))
}

pub(crate) async fn register(
    engine: &SipEngine,
    events: &mut EventStream,
    account: AccountConfig,
) -> AccountId {
    let id = engine
        .register_account(account)
        .expect("queued")
        .await
        .expect("account created");
    let seen = until(
        events,
        registration(id, |state| registered(state) || failed(state)),
    )
    .await;
    assert!(
        matches!(
            seen.last(),
            Some(EngineEvent::Registration {
                state: RegistrationState::Registered,
                ..
            })
        ),
        "{seen:?}"
    );
    id
}

pub(crate) async fn incoming(events: &mut EventStream, account: AccountId) -> (CallId, String) {
    let seen = until(events, |event| {
        matches!(event, EngineEvent::IncomingCall { .. })
    })
    .await;
    match seen.last() {
        Some(EngineEvent::IncomingCall {
            call,
            account: owner,
            peer,
            ..
        }) => {
            assert_eq!(*owner, account);
            (*call, peer.clone())
        }
        other => panic!("{other:?}"),
    }
}

pub(crate) async fn bindings(lab: &Lab, scenario: &str) -> Result<(), String> {
    let mut last = Err(String::new());
    for _ in 0..10 {
        last = lab
            .sipp(&lab.fixture(scenario), "owner.csv", OWNER)
            .finish();
        if last.is_ok() {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    last
}

pub(crate) async fn failure(
    engine: &SipEngine,
    events: &mut EventStream,
    account: AccountConfig,
) -> RegistrationFailure {
    let id = engine
        .register_account(account)
        .expect("queued")
        .await
        .expect("account created");
    let seen = until(
        events,
        registration(id, |state| registered(state) || failed(state)),
    )
    .await;
    engine
        .unregister_account(id)
        .expect("queued")
        .await
        .expect("removed");
    match seen.last() {
        Some(EngineEvent::Registration {
            state: RegistrationState::Failed { reason, detail, .. },
            ..
        }) => {
            assert!(!detail.is_empty());
            reason.clone()
        }
        other => panic!("registration did not fail: {other:?}"),
    }
}

pub(crate) fn held(call: CallId, local: bool, remote: bool) -> impl Fn(&EngineEvent) -> bool {
    move |event| {
        matches!(
            event,
            EngineEvent::CallState {
                call: id,
                state: CallState::Held { local: l, remote: r, .. },
            } if *id == call && *l == local && *r == remote
        )
    }
}

pub(crate) async fn change_hold(engine: &SipEngine, call: CallId, hold: bool) {
    let deadline = Instant::now() + EVENT_WAIT;
    loop {
        let reply = if hold {
            engine.hold(call)
        } else {
            engine.resume(call)
        };
        match reply.expect("queued").await {
            Ok(()) => return,
            Err(EngineError::InvalidState) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(error) => panic!("hold {hold}: {error}"),
        }
    }
}

pub(crate) fn transfer_progress(events: &[EngineEvent], call: CallId) -> Vec<TransferState> {
    events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::TransferProgress {
                call: id, state, ..
            } if *id == call => Some(*state),
            _ => None,
        })
        .collect()
}

pub(crate) fn requests(events: &[EngineEvent]) -> Vec<(CallId, TransferId, String)> {
    events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::TransferRequested {
                call, id, target, ..
            } => Some((*call, *id, target.clone())),
            _ => None,
        })
        .collect()
}

pub(crate) fn declined(state: &TransferState) -> bool {
    matches!(
        state,
        TransferState::Failed {
            status: Some(603),
            ..
        }
    )
}

pub(crate) async fn connect(
    engine: &SipEngine,
    events: &mut EventStream,
    account: AccountId,
    uri: &str,
) -> (CallId, Vec<EngineEvent>) {
    let call = engine
        .call(account, uri)
        .expect("queued")
        .await
        .expect("calling");
    let seen = until(
        events,
        call_state(call, |state| established(state) || terminated(state)),
    )
    .await;
    assert!(
        matches!(
            seen.last(),
            Some(EngineEvent::CallState {
                state: CallState::Established,
                ..
            })
        ),
        "{seen:?}"
    );
    (call, seen)
}
