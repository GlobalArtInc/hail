use std::net::UdpSocket;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::peer::{Message, Peer};
use super::{
    Armed, Scratch, Seen, block_on, config, exclusive, next_event, seen, sink, start, stopped,
    udp_account, until,
};
use crate::config::{prepare_digits, prepare_refer_target};
use crate::runtime::Callback;
use crate::*;

const QUIET: Duration = Duration::from_millis(600);
const TARGET: &str = "sip:3003@192.0.2.10:5070";

struct Bench {
    engine: SipEngine,
    events: EventStream,
    account: AccountId,
    _registrar: UdpSocket,
    _scratch: Scratch,
}

fn bench(adjust: impl FnOnce(&mut EngineConfig, &mut AccountConfig)) -> Bench {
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
        _registrar: registrar,
        _scratch: scratch,
    }
}

async fn connect(bench: &mut Bench, peer: &mut Peer, telephone_events: bool) -> (CallId, Message) {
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

async fn barrier(engine: &SipEngine) {
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    engine
        .submit_test(Box::new(move || {
            done_tx.send(()).expect("test is waiting");
        }))
        .expect("barrier queued");
    done_rx.await.expect("the engine ran the barrier");
}

fn refer(peer: &mut Peer, refer_to: &str) {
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

async fn requested(events: &mut EventStream, call: CallId) -> (TransferId, String) {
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

fn progress(events: &[EngineEvent], call: CallId) -> Vec<TransferState> {
    events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::TransferProgress { call: id, state } if *id == call => Some(*state),
            _ => None,
        })
        .collect()
}

fn ended(call: CallId) -> impl Fn(&EngineEvent) -> bool {
    move |event| matches!(event, EngineEvent::CallState { call: id, state: CallState::Terminated { .. } } if *id == call)
}

fn sipfrag(status: &str) -> impl Fn(&Message) -> bool + '_ {
    move |message| message.is("NOTIFY") && message.body().starts_with(&format!("SIP/2.0 {status}"))
}

#[test]
fn dtmf_digits_are_validated_before_the_queue() {
    assert_eq!(
        prepare_digits("0123456789*#ABCD").map(|digits| digits.len()),
        Ok(16)
    );
    let cases = [
        ("", EngineError::InvalidArgument("digits must not be empty")),
        (
            "12a",
            EngineError::InvalidArgument("digits may only contain 0-9, *, # and A-D"),
        ),
        (
            "1 2",
            EngineError::InvalidArgument("digits may only contain 0-9, *, # and A-D"),
        ),
        (
            "1\r\n",
            EngineError::InvalidArgument("digits may only contain 0-9, *, # and A-D"),
        ),
        (
            "E",
            EngineError::InvalidArgument("digits may only contain 0-9, *, # and A-D"),
        ),
    ];
    let long = "1".repeat(MAX_DTMF_DIGITS + 1);
    let _guard = exclusive();
    let scratch = Scratch::new();
    let (engine, _events) = start(config(&scratch));
    block_on(engine.shutdown());
    for (digits, error) in cases {
        assert_eq!(
            engine.send_dtmf(CallId(1), digits, None).err(),
            Some(error),
            "{digits:?}"
        );
    }
    assert_eq!(
        engine.send_dtmf(CallId(1), &long, DtmfMode::SipInfo).err(),
        Some(EngineError::LimitExceeded(Limit::DtmfDigits))
    );
    assert_eq!(
        engine
            .send_dtmf(CallId(1), &"9".repeat(MAX_DTMF_DIGITS), DtmfMode::Rfc4733)
            .err(),
        Some(EngineError::Stopped)
    );
}

#[test]
fn refer_targets_are_validated_like_call_targets() {
    assert_eq!(
        prepare_refer_target(" <sip:3003@Lab.Example:5070> ")
            .expect("valid")
            .to_str(),
        Ok("sip:3003@lab.example:5070")
    );
    assert!(prepare_refer_target("sips:3003@192.0.2.1").is_ok());
    let long = format!("<sip:{}@192.0.2.1>", "1".repeat(260));
    for bad in [
        "<sip:alice:secret@192.0.2.1>",
        "<tel:+15551234>",
        "<http://192.0.2.1/>",
        "<sip:3003@192.0.2.1?Replaces=abc%3Bto-tag%3Dx>",
        "<sip:3003@192.0.2.1;transport=tcp>",
        "\"Bob\" <sip:3003@192.0.2.1>",
        "<sip:3003@192.0.2.1",
        "<sip:192.0.2.1>",
        "<sip:30\u{1}03@192.0.2.1>",
        long.as_str(),
    ] {
        assert!(prepare_refer_target(bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        prepare_refer_target(&long).err(),
        Some(EngineError::LimitExceeded(Limit::UriLength))
    );
}

#[test]
fn hold_and_resume_send_reinvites_and_repeating_them_is_harmless() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        bench
            .engine
            .hold(call)
            .expect("queued")
            .await
            .expect("held");
        let reinvite = peer.next(|message| message.is("INVITE"));
        assert!(reinvite.body().contains("a=sendonly"), "{}", reinvite.text);
        assert_eq!(
            bench.engine.resume(call).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        let answer = peer.sdp(&reinvite, "recvonly", true);
        peer.reply(&reinvite, 200, "OK", "", Some(("application/sdp", &answer)));
        peer.next(|message| message.is("ACK"));
        let seen = until(&mut bench.events, |event| {
            matches!(
                event,
                EngineEvent::CallState {
                    state: CallState::Held { .. },
                    ..
                }
            )
        })
        .await;
        assert_eq!(
            seen.last(),
            Some(&EngineEvent::CallState {
                call,
                state: CallState::Held {
                    local: true,
                    remote: false
                }
            })
        );
        bench
            .engine
            .hold(call)
            .expect("queued")
            .await
            .expect("held again");
        peer.quiet(QUIET, |message| message.is("INVITE"));
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert!(snapshot.calls[0].local_hold && !snapshot.calls[0].remote_hold);
        assert_eq!(snapshot.calls[0].phase, CallPhase::Established);

        bench
            .engine
            .resume(call)
            .expect("queued")
            .await
            .expect("resumed");
        let reinvite = peer.next(|message| message.is("INVITE"));
        assert!(reinvite.body().contains("a=sendrecv"), "{}", reinvite.text);
        let answer = peer.sdp(&reinvite, "sendrecv", true);
        peer.reply(&reinvite, 200, "OK", "", Some(("application/sdp", &answer)));
        peer.next(|message| message.is("ACK"));
        let next = next_event(&mut bench.events).await;
        assert_eq!(
            next,
            Some(EngineEvent::CallState {
                call,
                state: CallState::Established
            })
        );
        bench
            .engine
            .resume(call)
            .expect("queued")
            .await
            .expect("resumed again");
        peer.quiet(QUIET, |message| message.is("INVITE"));
        bench.engine.shutdown().await;
    });
}

#[test]
fn hold_dtmf_and_transfers_need_an_established_call() {
    let _guard = exclusive();
    let bench = bench(|_, _| {});
    let peer = Peer::new("2002");
    block_on(async {
        let call = bench
            .engine
            .call(bench.account, &peer.uri())
            .expect("queued")
            .await
            .expect("calling");
        let engine = &bench.engine;
        assert_eq!(
            engine.hold(call).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        assert_eq!(
            engine.resume(call).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        assert_eq!(
            engine.send_dtmf(call, "1", None).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        assert_eq!(
            engine.transfer_blind(call, TARGET).expect("queued").await,
            Err(EngineError::InvalidState)
        );
        let unknown = CallId(424_242);
        assert_eq!(
            engine.hold(unknown).expect("queued").await,
            Err(EngineError::UnknownCall)
        );
        assert_eq!(
            engine
                .transfer_attended(call, unknown)
                .expect("queued")
                .await,
            Err(EngineError::InvalidState)
        );
        assert_eq!(
            engine
                .accept_transfer(TransferId(77))
                .expect("queued")
                .await,
            Err(EngineError::UnknownTransfer)
        );
        assert_eq!(
            engine
                .reject_transfer(TransferId(77), 603)
                .expect("queued")
                .await,
            Err(EngineError::UnknownTransfer)
        );
        assert!(matches!(
            engine.reject_transfer(TransferId(77), 200),
            Err(EngineError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.transfer_attended(call, call),
            Err(EngineError::InvalidArgument(_))
        ));
        assert!(matches!(
            engine.transfer_blind(call, "sip:30;03@192.0.2.10"),
            Err(EngineError::InvalidArgument(_))
        ));
        engine.shutdown().await;
    });
}

#[test]
fn a_remote_hold_is_reported_until_the_peer_resumes() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, invite) = connect(&mut bench, &mut peer, true).await;
        for (direction, answer, state) in [
            (
                "sendonly",
                "a=recvonly",
                CallState::Held {
                    local: false,
                    remote: true,
                },
            ),
            ("sendrecv", "a=sendrecv", CallState::Established),
        ] {
            let offer = peer.sdp(&invite, direction, true);
            let cseq = peer.request("INVITE", None, "", Some(("application/sdp", &offer)));
            let ok =
                peer.next(|message| message.answers("INVITE") && message.status() == Some(200));
            assert!(ok.body().contains(answer), "{}", ok.text);
            peer.request("ACK", Some(cseq), "", None);
            let seen = until(
                &mut bench.events,
                |event| matches!(event, EngineEvent::CallState { call: id, .. } if *id == call),
            )
            .await;
            assert_eq!(seen.last(), Some(&EngineEvent::CallState { call, state }));
            let snapshot = bench
                .engine
                .snapshot()
                .expect("queued")
                .await
                .expect("snapshot");
            assert_eq!(snapshot.calls[0].remote_hold, direction == "sendonly");
            assert!(!snapshot.calls[0].local_hold);
        }
        bench.engine.shutdown().await;
    });
}

#[test]
fn dtmf_follows_the_chosen_mode_in_order_with_a_pause_between_digits() {
    let _guard = exclusive();
    let mut bench = bench(|_, account| account.dtmf_mode = DtmfMode::SipInfo);
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        bench
            .engine
            .send_dtmf(call, "5*", None)
            .expect("queued")
            .await
            .expect("digits queued");
        let first = peer.next(|message| message.is("INFO"));
        let pressed = Instant::now();
        peer.reply(&first, 200, "OK", "", None);
        let second = peer.next(|message| message.is("INFO"));
        let gap = pressed.elapsed();
        peer.reply(&second, 200, "OK", "", None);
        for (info, digit) in [(&first, '5'), (&second, '*')] {
            assert_eq!(info.header("Content-Type"), Some("application/dtmf-relay"));
            assert!(
                info.body().starts_with(&format!("Signal={digit}\r\n")),
                "{}",
                info.text
            );
        }
        assert!(gap >= Duration::from_millis(200), "{gap:?}");

        bench
            .engine
            .send_dtmf(call, "19#D", DtmfMode::Rfc4733)
            .expect("queued")
            .await
            .expect("digits queued");
        assert_eq!(peer.telephone_events(4), ['1', '9', '#', 'D']);
        bench
            .engine
            .send_dtmf(call, "0", DtmfMode::Auto)
            .expect("queued")
            .await
            .expect("digits queued");
        assert_eq!(peer.telephone_events(1), ['0']);
        peer.quiet(QUIET, |message| message.is("INFO"));
        bench.engine.shutdown().await;
    });
}

#[test]
fn auto_dtmf_uses_sip_info_when_the_peer_has_no_telephone_events() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, false).await;
        bench
            .engine
            .send_dtmf(call, "7", None)
            .expect("queued")
            .await
            .expect("digits queued");
        let info = peer.until_seen(|message| message.is("INFO"));
        assert!(info.body().starts_with("Signal=7\r\n"), "{}", info.text);
        bench.engine.shutdown().await;
    });
}

#[test]
fn the_digit_queue_is_bounded_and_dropped_with_the_call() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        let digits = "1".repeat(MAX_DTMF_DIGITS);
        for _ in 0..2 {
            bench
                .engine
                .send_dtmf(call, &digits, DtmfMode::SipInfo)
                .expect("queued")
                .await
                .expect("digits queued");
        }
        assert_eq!(
            bench
                .engine
                .send_dtmf(call, &digits, None)
                .expect("queued")
                .await,
            Err(EngineError::LimitExceeded(Limit::DtmfQueue))
        );
        peer.until_seen(|message| message.is("INFO"));
        bench
            .engine
            .hangup(call)
            .expect("queued")
            .await
            .expect("hung up");
        peer.until_seen(|message| message.is("BYE"));
        let sent = peer
            .seen
            .iter()
            .filter(|message| message.is("INFO"))
            .count();
        assert!(sent < MAX_DTMF_DIGITS, "{sent}");
        peer.quiet(QUIET, |message| message.is("INFO"));
        bench.engine.shutdown().await;
    });
}

#[test]
fn cancelled_hold_dtmf_and_transfer_are_skipped_but_executed_ones_are_kept() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        let (release_tx, release_rx) = mpsc::channel::<()>();
        bench
            .engine
            .submit_test(Box::new(move || {
                release_rx
                    .recv_timeout(Duration::from_secs(20))
                    .expect("test releases the engine");
            }))
            .expect("stall queued");
        drop(bench.engine.hold(call).expect("queued"));
        drop(
            bench
                .engine
                .send_dtmf(call, "123", DtmfMode::SipInfo)
                .expect("queued"),
        );
        drop(bench.engine.transfer_blind(call, TARGET).expect("queued"));
        release_tx.send(()).expect("engine is stalled");
        barrier(&bench.engine).await;
        peer.quiet(QUIET, |message| {
            message.is("INVITE") || message.is("INFO") || message.is("REFER")
        });
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert!(!snapshot.calls[0].local_hold);

        let digits = bench
            .engine
            .send_dtmf(call, "4", DtmfMode::SipInfo)
            .expect("queued");
        barrier(&bench.engine).await;
        drop(digits);
        let info = peer.next(|message| message.is("INFO"));
        assert!(info.body().starts_with("Signal=4\r\n"), "{}", info.text);
        peer.reply(&info, 200, "OK", "", None);
        let hold = bench.engine.hold(call).expect("queued");
        barrier(&bench.engine).await;
        drop(hold);
        let reinvite = peer.next(|message| message.is("INVITE"));
        assert!(reinvite.body().contains("a=sendonly"));
        let answer = peer.sdp(&reinvite, "recvonly", true);
        peer.reply(&reinvite, 200, "OK", "", Some(("application/sdp", &answer)));
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert!(snapshot.calls[0].local_hold);
        bench.engine.shutdown().await;
    });
}

#[test]
fn a_blind_transfer_reports_progress_and_ends_the_call_as_transferred() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        bench
            .engine
            .transfer_blind(call, TARGET)
            .expect("queued")
            .await
            .expect("referred");
        let refer = peer.next(|message| message.is("REFER"));
        assert!(
            refer
                .header("Refer-To")
                .is_some_and(|to| to.contains(TARGET)),
            "{}",
            refer.text
        );
        peer.reply(&refer, 202, "Accepted", "", None);
        peer.notify("100 Trying", false);
        peer.notify("200 OK", true);
        peer.until_seen(|message| message.is("BYE"));
        let events = until(&mut bench.events, ended(call)).await;
        assert_eq!(
            progress(&events, call),
            [TransferState::Trying, TransferState::Succeeded]
        );
        assert_eq!(
            events.last().map(seen),
            Some(Seen::Ended(call, TerminationReason::Transferred, None))
        );
        bench.engine.shutdown().await;
    });
}

#[test]
fn a_failed_or_refused_transfer_keeps_the_call() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        for refused in [false, true] {
            bench
                .engine
                .transfer_blind(call, TARGET)
                .expect("queued")
                .await
                .expect("referred");
            let refer = peer.next(|message| message.is("REFER"));
            let expected = if refused {
                peer.reply(&refer, 403, "Forbidden", "", None);
                403
            } else {
                peer.reply(&refer, 202, "Accepted", "", None);
                peer.notify("486 Busy Here", true);
                486
            };
            let events = until(&mut bench.events, |event| {
                matches!(
                    event,
                    EngineEvent::TransferProgress {
                        state: TransferState::Failed { .. },
                        ..
                    }
                )
            })
            .await;
            assert_eq!(
                progress(&events, call),
                [
                    TransferState::Trying,
                    TransferState::Failed {
                        status: Some(expected)
                    }
                ]
            );
        }
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert_eq!(snapshot.calls.len(), 1);
        bench
            .engine
            .hangup(call)
            .expect("queued")
            .await
            .expect("hung up");
        bench.engine.shutdown().await;
    });
}

#[test]
fn an_attended_transfer_refers_with_replaces_for_the_consultation_call() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut transferee = Peer::new("2002");
    let mut target = Peer::new("3003");
    block_on(async {
        let (held, _) = connect(&mut bench, &mut transferee, true).await;
        let (consultation, invite) = connect(&mut bench, &mut target, true).await;
        bench
            .engine
            .transfer_attended(held, consultation)
            .expect("queued")
            .await
            .expect("referred");
        let refer = transferee.next(|message| message.is("REFER"));
        let refer_to = refer.header("Refer-To").unwrap_or_default();
        let call_id = invite.header("Call-ID").unwrap_or_default();
        let from = invite.header("From").unwrap_or_default();
        let engine_tag = from.split(";tag=").nth(1).unwrap_or_default();
        assert!(refer_to.contains(&target.uri()), "{refer_to}");
        assert!(
            refer_to.contains(&format!(
                "?Replaces={call_id}%3Bto-tag%3Dpeer3003%3Bfrom-tag%3D{engine_tag}>"
            )),
            "{refer_to}"
        );
        transferee.reply(&refer, 202, "Accepted", "", None);
        transferee.notify("200 OK", true);
        let events = until(&mut bench.events, ended(held)).await;
        assert_eq!(
            events.last().map(seen),
            Some(Seen::Ended(held, TerminationReason::Transferred, None))
        );
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        let calls: Vec<CallId> = snapshot.calls.iter().map(|call| call.call).collect();
        assert_eq!(calls, [consultation]);
        bench.engine.shutdown().await;
    });
}

#[test]
fn an_accepted_incoming_transfer_calls_the_target_and_ends_the_original() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut transferor = Peer::new("2002");
    let mut target = Peer::new("3003");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut transferor, true).await;
        refer(&mut transferor, &format!("<{}>", target.uri()));
        let (id, requested_target) = requested(&mut bench.events, call).await;
        assert_eq!(requested_target, target.uri());
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert_eq!(snapshot.transfer_requests.len(), 1);
        assert_eq!(snapshot.transfer_requests[0].id, id);
        assert_eq!(snapshot.transfer_requests[0].call, call);

        let replacement = bench
            .engine
            .accept_transfer(id)
            .expect("queued")
            .await
            .expect("calling the target");
        assert_eq!(
            bench.engine.accept_transfer(id).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        let invite = target.next(|message| message.is("INVITE"));
        target.reply(&invite, 180, "Ringing", "", None);
        transferor.until_seen(sipfrag("180"));
        target.answer(&invite, "sendrecv", true);
        target.next(|message| message.is("ACK"));
        let done = transferor.until_seen(sipfrag("200"));
        assert!(
            done.header("Subscription-State")
                .is_some_and(|state| state.starts_with("terminated")),
            "{}",
            done.text
        );
        transferor.until_seen(|message| message.is("BYE"));
        let events = until(&mut bench.events, ended(call)).await;
        assert_eq!(
            progress(&events, call),
            [TransferState::Ringing, TransferState::Succeeded]
        );
        assert_eq!(
            events.last().map(seen),
            Some(Seen::Ended(call, TerminationReason::Transferred, None))
        );
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        let calls: Vec<CallId> = snapshot.calls.iter().map(|call| call.call).collect();
        assert_eq!(calls, [replacement]);
        assert!(snapshot.transfer_requests.is_empty());
        bench.engine.shutdown().await;
    });
}

#[test]
fn an_incoming_transfer_is_declined_on_request_or_after_the_timeout() {
    let _guard = exclusive();
    let mut bench = bench(|engine, _| engine.transfer_request_timeout = Duration::from_secs(1));
    let mut transferor = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut transferor, true).await;
        refer(&mut transferor, &format!("<{TARGET}>"));
        let (id, _) = requested(&mut bench.events, call).await;
        bench
            .engine
            .reject_transfer(id, 603)
            .expect("queued")
            .await
            .expect("declined");
        let declined = transferor.until_seen(sipfrag("603"));
        assert!(
            declined
                .header("Subscription-State")
                .is_some_and(|state| state.starts_with("terminated"))
        );
        assert_eq!(
            bench.engine.reject_transfer(id, 603).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );

        refer(&mut transferor, &format!("<{TARGET}>"));
        let (id, _) = requested(&mut bench.events, call).await;
        let asked = Instant::now();
        let events = until(&mut bench.events, |event| {
            matches!(event, EngineEvent::TransferProgress { .. })
        })
        .await;
        let waited = asked.elapsed();
        assert_eq!(
            progress(&events, call),
            [TransferState::Failed { status: Some(603) }]
        );
        assert!(
            (Duration::from_millis(900)..Duration::from_millis(2_600)).contains(&waited),
            "{waited:?}"
        );
        transferor.until_seen(sipfrag("603"));
        assert_eq!(
            bench.engine.accept_transfer(id).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert_eq!(snapshot.calls.len(), 1);
        assert!(snapshot.transfer_requests.is_empty());
        bench.engine.shutdown().await;
    });
}

#[test]
fn a_refer_flood_is_capped_and_a_newer_refer_replaces_the_pending_one() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peers: Vec<Peer> = (0..=MAX_PENDING_TRANSFERS)
        .map(|n| Peer::new(&format!("20{n:02}")))
        .collect();
    block_on(async {
        let mut calls = Vec::new();
        for peer in &mut peers {
            calls.push(connect(&mut bench, peer, true).await.0);
        }
        let mut ids = Vec::new();
        for (peer, call) in peers.iter_mut().zip(&calls).take(MAX_PENDING_TRANSFERS) {
            refer(peer, &format!("<{TARGET}>"));
            ids.push(requested(&mut bench.events, *call).await.0);
        }
        let last = peers.last_mut().expect("one more peer");
        refer(last, &format!("<{TARGET}>"));
        last.until_seen(sipfrag("503"));

        refer(&mut peers[0], &format!("<{TARGET}>"));
        let (newer, _) = requested(&mut bench.events, calls[0]).await;
        assert_ne!(newer, ids[0]);
        assert_eq!(
            bench.engine.accept_transfer(ids[0]).expect("queued").await,
            Err(EngineError::UnknownTransfer)
        );
        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        let mut pending: Vec<CallId> = snapshot
            .transfer_requests
            .iter()
            .map(|request| request.call)
            .collect();
        pending.sort_unstable();
        assert_eq!(pending, calls[..MAX_PENDING_TRANSFERS]);
        assert!(
            snapshot
                .transfer_requests
                .iter()
                .any(|request| request.id == newer)
        );
        bench.engine.shutdown().await;
        let rest = until(&mut bench.events, stopped).await;
        let requests = rest
            .iter()
            .filter(|event| matches!(event, EngineEvent::TransferRequested { .. }))
            .count();
        assert_eq!(requests, 0, "{rest:?}");
    });
}

#[test]
fn bad_targets_and_foreign_refers_are_refused_without_leaking_them() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut transferor = Peer::new("2002");
    let mut stranger = Peer::new("4004");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut transferor, true).await;
        let long = format!("<sip:{}@192.0.2.1>", "1".repeat(300));
        for refer_to in [
            "<sip:alice:secret-pw-1@192.0.2.1>",
            "<tel:+15551234>",
            "<sip:3003@192.0.2.1?Replaces=abc%3Bto-tag%3Dx>",
            "<sip:3003@192.0.2.1;transport=tcp>",
            "\"Bob\" <sip:3003@192.0.2.1>",
            long.as_str(),
        ] {
            refer(&mut transferor, refer_to);
            transferor.until_seen(sipfrag("400"));
        }
        let engine = transferor.engine();
        for (extra, to_tag) in [("Refer-Sub: false\r\n", false), ("", true)] {
            stranger.send_outside_dialog(
                "REFER",
                engine,
                &format!("Refer-To: <sip:3003@192.0.2.1>\r\n{extra}"),
                to_tag,
            );
            let response = stranger.next(|message| message.answers("REFER"));
            assert!(
                response.status().is_some_and(|status| status >= 400),
                "{}",
                response.text
            );
        }
        stranger.send_outside_dialog("REFER", engine, "Refer-To: <sip:3003@192.0.2.1>\r\n", false);
        stranger.quiet(QUIET, |message| {
            message.answers("REFER") && message.status().is_some_and(|status| status < 300)
        });

        let snapshot = bench
            .engine
            .snapshot()
            .expect("queued")
            .await
            .expect("snapshot");
        assert!(snapshot.transfer_requests.is_empty());
        bench
            .engine
            .hangup(call)
            .expect("queued")
            .await
            .expect("hung up");
        bench.engine.shutdown().await;
        let rest = until(&mut bench.events, stopped).await;
        for event in &rest {
            assert!(
                !matches!(event, EngineEvent::TransferRequested { .. }),
                "{event:?}"
            );
            assert!(!format!("{event:?}").contains("secret-pw-1"), "{event:?}");
        }
    });
}

#[test]
fn dtmf_from_the_peer_is_reported() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        for (signal, status) in [("7", 200), ("b", 200), ("x", 400)] {
            peer.request(
                "INFO",
                None,
                "",
                Some((
                    "application/dtmf-relay",
                    &format!("Signal={signal}\r\nDuration=100\r\n"),
                )),
            );
            let response = peer.next(|message| message.answers("INFO"));
            assert_eq!(response.status(), Some(status), "{signal}");
        }
        bench
            .engine
            .hangup(call)
            .expect("queued")
            .await
            .expect("hung up");
        let events = until(&mut bench.events, ended(call)).await;
        let digits: Vec<char> = events
            .iter()
            .filter_map(|event| match event {
                EngineEvent::DtmfReceived { call: id, digit } if *id == call => Some(*digit),
                _ => None,
            })
            .collect();
        assert_eq!(digits, ['7', 'B']);
        bench.engine.shutdown().await;
    });
}

#[cfg(debug_assertions)]
#[test]
fn shutdown_or_drop_with_holds_transfers_and_queued_digits_releases_everything() {
    let _guard = exclusive();
    let blocks = || {
        let lease = hail_sip_sys::EngineLease::try_acquire().expect("no engine is running");
        hail_sip_sys::allocated_blocks(&lease).expect("libre statistics")
    };
    let baseline = blocks();
    for dropped in [false, true] {
        let mut bench = bench(|_, _| {});
        let mut held = Peer::new("2002");
        let mut transferor = Peer::new("3003");
        let (call, other) = block_on(async {
            let (call, _) = connect(&mut bench, &mut held, true).await;
            let (other, _) = connect(&mut bench, &mut transferor, true).await;
            bench
                .engine
                .hold(call)
                .expect("queued")
                .await
                .expect("held");
            let reinvite = held.next(|message| message.is("INVITE"));
            let answer = held.sdp(&reinvite, "recvonly", true);
            held.reply(&reinvite, 200, "OK", "", Some(("application/sdp", &answer)));
            bench
                .engine
                .send_dtmf(call, &"1".repeat(MAX_DTMF_DIGITS), DtmfMode::SipInfo)
                .expect("queued")
                .await
                .expect("digits queued");
            bench
                .engine
                .transfer_blind(call, TARGET)
                .expect("queued")
                .await
                .expect("referred");
            refer(&mut transferor, &format!("<{TARGET}>"));
            requested(&mut bench.events, other).await;
            (call, other)
        });
        let Bench {
            engine, mut events, ..
        } = bench;
        let reason = if dropped {
            drop(engine);
            StopReason::Dropped
        } else {
            block_on(engine.shutdown());
            StopReason::Requested
        };
        let ends: Vec<Seen> = block_on(until(&mut events, stopped))
            .iter()
            .map(seen)
            .filter(|event| matches!(event, Seen::Ended(..) | Seen::Stopped(_)))
            .collect();
        assert_eq!(
            ends,
            [
                Seen::Ended(call, TerminationReason::EngineShutdown, None),
                Seen::Ended(other, TerminationReason::EngineShutdown, None),
                Seen::Stopped(reason),
            ]
        );
    }
    assert_eq!(blocks(), baseline);
}

#[test]
fn a_panic_in_the_dtmf_timer_stops_the_engine() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        let armed = Armed::new(Callback::Dtmf);
        bench
            .engine
            .send_dtmf(call, "1", DtmfMode::SipInfo)
            .expect("queued")
            .await
            .expect("digits queued");
        let events = until(&mut bench.events, stopped).await;
        drop(armed);
        assert_eq!(
            events.last(),
            Some(&EngineEvent::EngineStopped {
                reason: StopReason::Fault
            })
        );
        bench.engine.shutdown().await;
    });
    assert!(bench.engine.thread_finished());
}
