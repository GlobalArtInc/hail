use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

use crate::tests::peer::{Message, Peer};
use crate::tests::{Scratch, block_on, config, sink, start, udp_account, until};
use crate::*;

pub(crate) const QUIET: Duration = Duration::from_millis(600);
pub(crate) const TARGET: &str = "sip:3003@192.0.2.10:5070";

pub(crate) struct Bench {
    pub(crate) engine: SipEngine,
    pub(crate) events: EventStream,
    pub(crate) account: AccountId,
    pub(crate) registrar: UdpSocket,
    _scratch: Scratch,
}

pub(crate) fn bench(adjust: impl FnOnce(&mut EngineConfig, &mut AccountConfig)) -> Bench {
    let scratch = Scratch::new();
    let registrar = sink();
    let mut engine_config = config(&scratch);
    let mut account = udp_account(&registrar);
    adjust(&mut engine_config, &mut account);
    let (engine, events) = start(engine_config);
    let account = block_on(async {
        engine
            .register_account(account)
            .expect("queued")
            .await
            .expect("registered")
    });
    Bench {
        engine,
        events,
        account,
        registrar,
        _scratch: scratch,
    }
}

pub(crate) async fn connect(
    bench: &mut Bench,
    peer: &mut Peer,
    telephone_events: bool,
) -> (CallId, Message) {
    let call = bench
        .engine
        .call(bench.account, &peer.uri())
        .expect("queued")
        .await
        .expect("calling");
    let invite = peer.next(|message| message.is("INVITE"));
    peer.answer(&invite, "sendrecv", telephone_events);
    peer.next(|message| message.is("ACK"));
    until(&mut bench.events, |event| {
        *event
            == EngineEvent::CallState {
                call,
                state: CallState::Established,
            }
    })
    .await;
    (call, invite)
}

pub(crate) async fn barrier(engine: &SipEngine) {
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    engine
        .submit_test(Box::new(move || {
            done_tx.send(()).expect("test is waiting");
        }))
        .expect("barrier queued");
    done_rx.await.expect("the engine ran the barrier");
}

pub(crate) fn refer(peer: &mut Peer, refer_to: &str) {
    peer.seen.clear();
    peer.request(
        "REFER",
        None,
        &format!("Refer-To: {refer_to}\r\nReferred-By: <{}>\r\n", peer.uri()),
        None,
    );
    let response = peer.next(|message| message.answers("REFER"));
    assert_eq!(response.status(), Some(202), "{}", response.text);
}

pub(crate) async fn requested(events: &mut EventStream, call: CallId) -> (TransferId, String) {
    let seen = until(
        events,
        |event| matches!(event, EngineEvent::TransferRequested { call: id, .. } if *id == call),
    )
    .await;
    match seen.last() {
        Some(EngineEvent::TransferRequested { id, target, .. }) => (*id, target.clone()),
        other => panic!("{other:?}"),
    }
}

pub(crate) fn progress(events: &[EngineEvent], call: CallId) -> Vec<TransferState> {
    events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::TransferProgress { call: id, state } if *id == call => Some(*state),
            _ => None,
        })
        .collect()
}

pub(crate) fn ended(call: CallId) -> impl Fn(&EngineEvent) -> bool {
    move |event| matches!(event, EngineEvent::CallState { call: id, state: CallState::Terminated { .. } } if *id == call)
}

pub(crate) fn sipfrag(status: &str) -> impl Fn(&Message) -> bool + '_ {
    move |message| message.is("NOTIFY") && message.body().starts_with(&format!("SIP/2.0 {status}"))
}

pub(crate) fn engine_contact(registrar: &UdpSocket) -> (SocketAddr, String) {
    registrar
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("registrar timeout");
    let mut buffer = [0u8; 65_535];
    loop {
        let (len, source) = registrar
            .recv_from(&mut buffer)
            .expect("a REGISTER from the engine");
        let register = Message {
            text: String::from_utf8_lossy(&buffer[..len]).into_owned(),
            source,
        };
        if !register.is("REGISTER") {
            continue;
        }
        let contact = register.header("Contact").unwrap_or_default();
        let uri = contact
            .split_once('<')
            .and_then(|(_, rest)| rest.split_once('>'))
            .map_or(contact, |(uri, _)| uri);
        return (source, uri.to_owned());
    }
}
