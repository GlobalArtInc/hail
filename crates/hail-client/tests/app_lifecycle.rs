mod support;

use hail_client::wire::{AccountStatusWire, WireState};
use hail_core::call_model::EndReason;
use serde_json::json;

use support::QUIET;
use support::calls::Phone;

async fn phase(phone: &Phone, phase: &str) {
    assert_eq!(
        phone.run("app_lifecycle", json!({ "phase": phase })).await,
        Ok(json!(null))
    );
}

fn line_is(status: AccountStatusWire) -> impl Fn(&WireState) -> bool {
    move |state| {
        !state.accounts.is_empty() && state.accounts.iter().all(|line| line.status == status)
    }
}

fn counts(phone: &Phone) -> (usize, usize) {
    let lifecycle = phone.rig.port.lifecycle();
    let count = |op: &str| lifecycle.iter().filter(|done| **done == op).count();
    (count("pause"), count("resume"))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_background_without_a_call_releases_the_lines() {
    let mut phone = Phone::start().await;
    phase(&phone, "background").await;
    assert_eq!(counts(&phone), (1, 0));
    phone.wait(line_is(AccountStatusWire::Registering)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_background_answers_only_after_the_lines_are_released() {
    let phone = Phone::start().await;
    phone.rig.port.held_release.send_replace(true);
    let background = phase(&phone, "background");
    tokio::pin!(background);
    assert!(
        tokio::time::timeout(QUIET, &mut background).await.is_err(),
        "the background answered while a line was still registered"
    );
    phone.rig.port.held_release.send_replace(false);
    background.await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_foreground_right_after_the_background_resumes_only_after_the_pause() {
    let mut phone = Phone::start().await;
    phone.rig.port.held_pause.send_replace(true);
    {
        let background = phase(&phone, "background");
        tokio::pin!(background);
        assert!(
            tokio::time::timeout(QUIET, &mut background).await.is_err(),
            "the background answered before the pause ran"
        );
        phase(&phone, "foreground").await;
        tokio::time::sleep(QUIET).await;
        phone.rig.port.held_pause.send_replace(false);
        background.await;
    }
    phone.wait(line_is(AccountStatusWire::Registered)).await;
    assert_eq!(phone.rig.port.lifecycle(), ["pause", "resume"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_background_during_a_call_releases_the_lines_when_the_last_call_ends() {
    let mut phone = Phone::start().await;
    phone.dial("201").await;
    phase(&phone, "background").await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(counts(&phone), (0, 0));
    phone.end(101, EndReason::RemoteHangup);
    phone.wait(|state| state.calls.is_empty()).await;
    phone.wait(line_is(AccountStatusWire::Registering)).await;
    assert_eq!(counts(&phone), (1, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_foreground_cancels_a_release_that_waits_for_a_call() {
    let mut phone = Phone::start().await;
    phone.dial("201").await;
    phase(&phone, "background").await;
    phase(&phone, "foreground").await;
    phone.end(101, EndReason::RemoteHangup);
    phone.wait(|state| state.calls.is_empty()).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(counts(&phone), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repeated_phase_does_nothing() {
    let phone = Phone::start().await;
    phase(&phone, "foreground").await;
    phase(&phone, "background").await;
    phase(&phone, "background").await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(counts(&phone), (1, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_foreground_registers_the_released_lines_again() {
    let mut phone = Phone::start().await;
    phase(&phone, "background").await;
    phone.wait(line_is(AccountStatusWire::Registering)).await;
    phase(&phone, "foreground").await;
    phone.wait(line_is(AccountStatusWire::Registered)).await;
    assert_eq!(counts(&phone), (1, 1));
}
