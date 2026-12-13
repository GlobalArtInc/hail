mod switch;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use crate::retry::{CHECK_DELAY, RETRY_CEILING, Retry, check_override, retries, retry_delay};
use crate::tests::peer::{Message, Peer};
use crate::tests::{
    EVENT_WAIT, PASSWORD, Scratch, block_on, closed_tcp_address, config, exclusive, start, until,
};
use crate::*;

const SETTLE: Duration = Duration::from_millis(1_500);

#[test]
fn retry_pauses_double_from_two_seconds_up_to_a_minute() {
    let table = [
        (1, 2),
        (2, 4),
        (3, 8),
        (4, 16),
        (5, 32),
        (6, 60),
        (7, 60),
        (64, 60),
        (u32::MAX, 60),
    ];
    for (failures, secs) in table {
        assert_eq!(
            retry_delay(failures),
            Duration::from_secs(secs),
            "{failures} failures in a row"
        );
    }
    assert_eq!(RETRY_CEILING, Duration::from_secs(60));
}

#[test]
fn only_network_and_timeout_failures_are_retried() {
    assert!(retries(&RegistrationFailure::Network));
    assert!(retries(&RegistrationFailure::Timeout));
    assert!(!retries(&RegistrationFailure::AuthRejected));
    assert!(!retries(&RegistrationFailure::TlsVerification));
    assert!(!retries(&RegistrationFailure::Other("503".to_owned())));
}

#[test]
fn a_line_holds_one_pending_retry_that_fires_once_and_resets() {
    let start = Instant::now();
    let mut retry = Retry::default();
    assert_eq!(retry.failed(start), Duration::from_secs(2));
    assert_eq!(retry.failed(start), Duration::from_secs(4));
    assert_eq!(retry.due(), Some(start + Duration::from_secs(4)));
    assert!(!retry.take_due(start + Duration::from_secs(3)));
    assert!(retry.take_due(start + Duration::from_secs(4)));
    assert!(!retry.take_due(start + Duration::from_secs(400)));
    assert_eq!(retry.failed(start), Duration::from_secs(8));
    retry.cancel();
    assert!(!retry.take_due(start + Duration::from_secs(400)));
    retry.restart();
    assert_eq!(retry.failed(start), Duration::from_secs(2));
}

#[test]
fn a_line_holds_one_check_that_a_later_change_moves() {
    let start = Instant::now();
    let delay = Duration::from_secs(35);
    let mut retry = Retry::default();
    retry.check_after(start, delay);
    retry.check_after(start + Duration::from_secs(10), delay);
    retry.restart();
    assert!(!retry.take_check(start + delay));
    assert!(retry.take_check(start + Duration::from_secs(45)));
    assert!(!retry.take_check(start + Duration::from_secs(400)));
    assert!(CHECK_DELAY > Duration::from_secs(32));
}

struct CheckDelay;

impl CheckDelay {
    fn set(delay: Duration) -> CheckDelay {
        check_override::set(delay);
        CheckDelay
    }
}

impl Drop for CheckDelay {
    fn drop(&mut self) {
        check_override::set(CHECK_DELAY);
    }
}

fn ok_reply(request: &Message) -> String {
    let vias: String = request
        .headers("Via")
        .iter()
        .map(|via| format!("Via: {via}\r\n"))
        .collect();
    format!(
        "SIP/2.0 200 OK\r\n{vias}From: {}\r\nTo: {};tag=registrar\r\nCall-ID: {}\r\nCSeq: {}\r\nExpires: 60\r\nContent-Length: 0\r\n\r\n",
        request.header("From").unwrap_or_default(),
        request.header("To").unwrap_or_default(),
        request.header("Call-ID").unwrap_or_default(),
        request.header("CSeq").unwrap_or_default(),
    )
}

fn serve_register(listener: &TcpListener) -> TcpStream {
    let (mut stream, source) = listener.accept().expect("the engine connects again");
    stream
        .set_read_timeout(Some(EVENT_WAIT))
        .expect("read timeout");
    let mut text = Vec::new();
    let mut chunk = [0u8; 4096];
    while !text.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = stream.read(&mut chunk).expect("a REGISTER arrives");
        assert!(read > 0, "the engine closed the connection");
        text.extend_from_slice(&chunk[..read]);
    }
    let request = Message {
        text: String::from_utf8_lossy(&text).into_owned(),
        source,
    };
    assert!(request.is("REGISTER"), "{}", request.first_line());
    stream
        .write_all(ok_reply(&request).as_bytes())
        .expect("the reply is sent");
    stream
}

fn registration(wanted: fn(&RegistrationState) -> bool) -> impl Fn(&EngineEvent) -> bool {
    move |event| matches!(event, EngineEvent::Registration { state, .. } if wanted(state))
}

fn failed(state: &RegistrationState) -> bool {
    matches!(state, RegistrationState::Failed { .. })
}

fn registering(state: &RegistrationState) -> bool {
    *state == RegistrationState::Registering
}

fn registered(state: &RegistrationState) -> bool {
    *state == RegistrationState::Registered
}

fn unregistered(state: &RegistrationState) -> bool {
    *state == RegistrationState::Unregistered
}

fn rejected(state: &RegistrationState) -> bool {
    matches!(
        state,
        RegistrationState::Failed {
            reason: RegistrationFailure::AuthRejected,
            ..
        }
    )
}

fn udp_line(registrar: SocketAddr) -> AccountConfig {
    let mut account = AccountConfig::new(format!("sip:1001@{registrar}"), Secret::new(PASSWORD));
    account.transport = Transport::Udp;
    account.srtp = SrtpMode::Off;
    account.register_expires = 60;
    account
}

fn assert_pause(pause: Duration, expected: Duration) {
    assert!(
        pause >= expected - Duration::from_millis(100) && pause < expected + SETTLE,
        "a retry came after {pause:?}, expected {expected:?}"
    );
}

#[test]
fn a_network_failure_is_retried_with_a_growing_pause_until_the_registrar_returns() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let address = closed_tcp_address();
    let (engine, mut events) = start(config(&scratch));
    let mut account = AccountConfig::new(format!("sip:1001@{address}"), Secret::new(PASSWORD));
    account.transport = Transport::Tcp;
    account.srtp = SrtpMode::Off;
    account.register_expires = 60;
    block_on(async {
        engine
            .register_account(account)
            .expect("queued")
            .await
            .expect("created");
        until(&mut events, registration(failed)).await;
        let first = Instant::now();
        until(&mut events, registration(registering)).await;
        assert_pause(first.elapsed(), Duration::from_secs(2));
        until(&mut events, registration(failed)).await;
        let second = Instant::now();
        let listener = TcpListener::bind(address).expect("the registrar comes back");
        let server = thread::spawn(move || serve_register(&listener));
        until(&mut events, registration(registering)).await;
        assert_pause(second.elapsed(), Duration::from_secs(4));
        until(&mut events, registration(registered)).await;
        let _connection = server.join().expect("the registrar answered");
        engine.shutdown().await;
    });
}

#[test]
fn a_rejected_registration_is_not_retried() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut registrar = Peer::new("registrar");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        engine
            .register_account(udp_line(registrar.address()))
            .expect("queued")
            .await
            .expect("created");
        let register = registrar.next(|message| message.is("REGISTER"));
        registrar.reply(&register, 403, "Forbidden", "", None);
        until(&mut events, registration(rejected)).await;
        registrar.quiet(Duration::from_secs(4), |message| message.is("REGISTER"));
        engine.shutdown().await;
    });
}

fn binding(message: &Message) -> bool {
    message.is("REGISTER")
        && message
            .header("Contact")
            .is_some_and(|contact| !contact.contains("expires=0"))
}

async fn registered_line(
    engine: &SipEngine,
    events: &mut EventStream,
    registrar: &mut Peer,
) -> (AccountId, Message) {
    let account = engine
        .register_account(udp_line(registrar.address()))
        .expect("queued")
        .await
        .expect("created");
    let register = registrar.next(|message| message.is("REGISTER"));
    registrar.reply(&register, 200, "OK", "Expires: 60\r\n", None);
    until(events, registration(registered)).await;
    (account, register)
}

#[test]
fn a_network_change_rebuilds_the_transport_and_registers_at_once() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut registrar = Peer::new("registrar");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let (_, before) = registered_line(&engine, &mut events, &mut registrar).await;
        let asked = Instant::now();
        engine
            .network_changed()
            .expect("queued")
            .await
            .expect("applied");
        let after = registrar.next(binding);
        assert!(
            asked.elapsed() < Duration::from_millis(900),
            "the line waited {:?} for its REGISTER",
            asked.elapsed()
        );
        assert_ne!(
            after.source.port(),
            before.source.port(),
            "the REGISTER left from the old socket"
        );
        registrar.reply(&after, 200, "OK", "Expires: 60\r\n", None);
        until(&mut events, registration(registered)).await;
        registrar.quiet(SETTLE, binding);
        engine.shutdown().await;
    });
}

async fn release(engine: &SipEngine, events: &mut EventStream, registrar: &mut Peer) {
    engine
        .pause_registrations()
        .expect("queued")
        .await
        .expect("paused");
    let release = registrar.next(|message| message.is("REGISTER"));
    assert!(!binding(&release), "the pause renewed the binding");
    registrar.reply(&release, 200, "OK", "", None);
    until(events, registration(unregistered)).await;
}

async fn resume(engine: &SipEngine, events: &mut EventStream, registrar: &mut Peer) -> Message {
    engine
        .resume_registrations()
        .expect("queued")
        .await
        .expect("resumed");
    let after = registrar.next(binding);
    registrar.reply(&after, 200, "OK", "Expires: 60\r\n", None);
    until(events, registration(registered)).await;
    after
}

#[test]
fn a_pause_releases_the_binding_until_the_resume_registers_anew() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut registrar = Peer::new("registrar");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let (_, before) = registered_line(&engine, &mut events, &mut registrar).await;
        release(&engine, &mut events, &mut registrar).await;
        let after = resume(&engine, &mut events, &mut registrar).await;
        assert_ne!(after.source.port(), before.source.port());
        engine.shutdown().await;
    });
}

#[test]
fn a_network_change_registers_nothing_while_released() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut registrar = Peer::new("registrar");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        registered_line(&engine, &mut events, &mut registrar).await;
        release(&engine, &mut events, &mut registrar).await;
        engine
            .network_changed()
            .expect("queued")
            .await
            .expect("applied");
        registrar.quiet(SETTLE, |message| message.is("REGISTER"));
        engine.shutdown().await;
    });
}

#[test]
fn an_account_added_or_updated_while_released_registers_only_on_the_resume() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut registrar = Peer::new("registrar");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        engine
            .pause_registrations()
            .expect("queued")
            .await
            .expect("paused");
        let account = engine
            .register_account(udp_line(registrar.address()))
            .expect("queued")
            .await
            .expect("created");
        engine
            .update_account(account, udp_line(registrar.address()))
            .expect("queued")
            .await
            .expect("updated");
        registrar.quiet(SETTLE, |message| message.is("REGISTER"));
        resume(&engine, &mut events, &mut registrar).await;
        engine.shutdown().await;
    });
}

#[test]
fn a_network_change_waits_until_the_calls_end() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut registrar = Peer::new("registrar");
    let mut callee = Peer::new("2002");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let (account, before) = registered_line(&engine, &mut events, &mut registrar).await;
        let call = engine
            .call(account, &callee.uri())
            .expect("queued")
            .await
            .expect("calling");
        callee.next(|message| message.is("INVITE"));
        engine
            .network_changed()
            .expect("queued")
            .await
            .expect("accepted");
        registrar.quiet(SETTLE, |message| message.is("REGISTER"));
        engine.hangup(call).expect("queued").await.expect("hung up");
        let after = registrar.next(binding);
        assert_ne!(after.source.port(), before.source.port());
        engine.shutdown().await;
    });
}

#[test]
fn a_network_change_registers_at_once_and_checks_once_later() {
    let _guard = exclusive();
    let _delay = CheckDelay::set(Duration::from_millis(1_500));
    let scratch = Scratch::new();
    let mut registrar = Peer::new("registrar");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        registered_line(&engine, &mut events, &mut registrar).await;
        let mut changed = None;
        for _ in 0..2 {
            changed = Some(Instant::now());
            engine
                .network_changed()
                .expect("queued")
                .await
                .expect("applied");
            let at_once = registrar.next(binding);
            registrar.reply(&at_once, 200, "OK", "Expires: 60\r\n", None);
            until(&mut events, registration(registered)).await;
        }
        let check = registrar.next(binding);
        let changed = changed.expect("the network changed");
        assert_pause(changed.elapsed(), Duration::from_millis(1_500));
        registrar.reply(&check, 200, "OK", "Expires: 60\r\n", None);
        registrar.quiet(Duration::from_secs(3), binding);
        engine.shutdown().await;
    });
}

fn contact(register: &Message) -> String {
    let contact = register.header("Contact").unwrap_or_default();
    let uri = contact
        .split_once('<')
        .and_then(|(_, rest)| rest.split_once('>'))
        .map_or(contact, |(uri, _)| uri);
    uri.to_owned()
}

#[test]
fn a_registration_that_succeeds_starts_the_pauses_again() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut registrar = Peer::new("registrar");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        engine
            .register_account(udp_line(registrar.address()))
            .expect("queued")
            .await
            .expect("created");
        let first = registrar.next(binding);
        registrar.reply(&first, 408, "Request Timeout", "", None);
        let second = registrar.next(binding);
        registrar.reply(&second, 408, "Request Timeout", "", None);
        let third = registrar.next(binding);
        let short = format!("Contact: <{}>;expires=2\r\n", contact(&third));
        registrar.reply(&third, 200, "OK", &short, None);
        until(&mut events, registration(registered)).await;
        let refresh = registrar.next(binding);
        registrar.reply(&refresh, 408, "Request Timeout", "", None);
        let failed_at = Instant::now();
        registrar.next(binding);
        assert_pause(failed_at.elapsed(), Duration::from_secs(2));
        engine.shutdown().await;
    });
}

#[test]
fn a_removed_line_is_not_retried() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let address = closed_tcp_address();
    let (engine, mut events) = start(config(&scratch));
    let mut account = AccountConfig::new(format!("sip:1001@{address}"), Secret::new(PASSWORD));
    account.transport = Transport::Tcp;
    account.srtp = SrtpMode::Off;
    block_on(async {
        let id = engine
            .register_account(account)
            .expect("queued")
            .await
            .expect("created");
        until(&mut events, registration(failed)).await;
        engine
            .unregister_account(id)
            .expect("queued")
            .await
            .expect("removed");
        let listener = TcpListener::bind(address).expect("the registrar comes back");
        listener.set_nonblocking(true).expect("non-blocking");
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            assert!(
                listener.accept().is_err(),
                "a removed line registered again"
            );
            thread::sleep(Duration::from_millis(50));
        }
        engine.shutdown().await;
    });
}
