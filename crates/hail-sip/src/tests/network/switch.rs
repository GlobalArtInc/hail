use std::time::Duration;

use super::{
    CheckDelay, SETTLE, binding, registered, registered_line, registration, resume, udp_line,
    unregistered,
};
use crate::tests::peer::Peer;
use crate::tests::{Scratch, block_on, config, exclusive, start, until};
use crate::*;

async fn switch(engine: &SipEngine, account: AccountId, on: bool) {
    engine
        .set_registration(account, on)
        .expect("queued")
        .await
        .expect("switched");
}

async fn pause(engine: &SipEngine) {
    engine
        .pause_registrations()
        .expect("queued")
        .await
        .expect("paused");
}

async fn add(engine: &SipEngine, registrar: &Peer) -> AccountId {
    engine
        .register_account(udp_line(registrar.address()))
        .expect("queued")
        .await
        .expect("created")
}

async fn replace(engine: &SipEngine, account: AccountId, registrar: &Peer) {
    engine
        .update_account(account, udp_line(registrar.address()))
        .expect("queued")
        .await
        .expect("replaced");
}

fn answer_release(registrar: &mut Peer) {
    let release = registrar.next(|message| message.is("REGISTER"));
    assert!(!binding(&release), "the release renewed the binding");
    registrar.reply(&release, 200, "OK", "", None);
}

async fn answer_binding(registrar: &mut Peer, events: &mut EventStream) {
    let register = registrar.next(binding);
    registrar.reply(&register, 200, "OK", "Expires: 60\r\n", None);
    until(events, registration(registered)).await;
}

#[test]
fn a_line_switched_off_stays_released_until_it_is_switched_on() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut registrar = Peer::new("registrar");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let (account, _) = registered_line(&engine, &mut events, &mut registrar).await;
        switch(&engine, account, false).await;
        answer_release(&mut registrar);
        until(&mut events, registration(unregistered)).await;
        registrar.quiet(SETTLE, binding);
        switch(&engine, account, true).await;
        answer_binding(&mut registrar, &mut events).await;
        let unknown = engine
            .set_registration(AccountId(u64::MAX), true)
            .expect("queued")
            .await;
        assert_eq!(unknown, Err(EngineError::UnknownAccount));
        engine.shutdown().await;
    });
}

#[test]
fn a_line_switched_on_during_a_pause_registers_alone_until_the_next_pause() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut woken = Peer::new("woken");
    let mut asleep = Peer::new("asleep");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let (account, _) = registered_line(&engine, &mut events, &mut woken).await;
        registered_line(&engine, &mut events, &mut asleep).await;
        pause(&engine).await;
        answer_release(&mut woken);
        answer_release(&mut asleep);
        switch(&engine, account, true).await;
        answer_binding(&mut woken, &mut events).await;
        asleep.quiet(SETTLE, binding);
        pause(&engine).await;
        answer_release(&mut woken);
        engine.shutdown().await;
    });
}

#[test]
fn a_network_change_registers_only_the_lines_switched_on() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut kept = Peer::new("kept");
    let mut released = Peer::new("released");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        registered_line(&engine, &mut events, &mut kept).await;
        let (account, _) = registered_line(&engine, &mut events, &mut released).await;
        switch(&engine, account, false).await;
        answer_release(&mut released);
        engine
            .network_changed()
            .expect("queued")
            .await
            .expect("applied");
        answer_binding(&mut kept, &mut events).await;
        released.quiet(SETTLE, binding);
        engine.shutdown().await;
    });
}

#[test]
fn a_line_switched_on_drops_the_check_of_an_earlier_network_change() {
    let _guard = exclusive();
    let _delay = CheckDelay::set(Duration::from_secs(2));
    let scratch = Scratch::new();
    let mut registrar = Peer::new("registrar");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let (account, _) = registered_line(&engine, &mut events, &mut registrar).await;
        engine
            .network_changed()
            .expect("queued")
            .await
            .expect("applied");
        answer_binding(&mut registrar, &mut events).await;
        pause(&engine).await;
        answer_release(&mut registrar);
        switch(&engine, account, true).await;
        answer_binding(&mut registrar, &mut events).await;
        registrar.quiet(Duration::from_millis(3_500), binding);
        engine.shutdown().await;
    });
}

#[test]
fn a_replaced_line_keeps_its_switch_and_a_line_added_during_a_pause_starts_released() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut woken = Peer::new("woken");
    let mut asleep = Peer::new("asleep");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        pause(&engine).await;
        let account = add(&engine, &woken).await;
        switch(&engine, account, true).await;
        answer_binding(&mut woken, &mut events).await;
        let released = add(&engine, &asleep).await;
        asleep.quiet(SETTLE, |message| message.is("REGISTER"));
        replace(&engine, account, &woken).await;
        answer_binding(&mut woken, &mut events).await;
        replace(&engine, released, &asleep).await;
        asleep.quiet(SETTLE, |message| message.is("REGISTER"));
        engine.shutdown().await;
    });
}

#[test]
fn a_line_switched_off_alone_stays_off_when_replaced_until_a_resume() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let mut registrar = Peer::new("registrar");
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let (account, _) = registered_line(&engine, &mut events, &mut registrar).await;
        switch(&engine, account, false).await;
        answer_release(&mut registrar);
        until(&mut events, registration(unregistered)).await;
        replace(&engine, account, &registrar).await;
        registrar.quiet(SETTLE, binding);
        resume(&engine, &mut events, &mut registrar).await;
        engine.shutdown().await;
    });
}
