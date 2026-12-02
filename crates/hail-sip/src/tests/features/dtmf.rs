use std::time::{Duration, Instant};

use super::support::{QUIET, bench, connect, ended};
use crate::config::prepare_digits;
use crate::tests::peer::Peer;
use crate::tests::{Scratch, block_on, config, exclusive, start, until};
use crate::*;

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

#[test]
fn digits_wait_while_a_reinvite_is_in_flight_or_the_call_is_held() {
    let _guard = exclusive();
    let mut bench = bench(|_, account| account.dtmf_mode = DtmfMode::SipInfo);
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, _) = connect(&mut bench, &mut peer, true).await;
        bench
            .engine
            .hold(call)
            .expect("queued")
            .await
            .expect("held");
        let hold = peer.next(|message| message.is("INVITE"));
        bench
            .engine
            .send_dtmf(call, "12", None)
            .expect("queued")
            .await
            .expect("digits queued");
        peer.quiet(QUIET, |message| message.is("INFO"));
        let answer = peer.sdp(&hold, "recvonly", true);
        peer.reply(&hold, 200, "OK", "", Some(("application/sdp", &answer)));
        peer.next(|message| message.is("ACK"));
        peer.quiet(QUIET, |message| message.is("INFO"));

        bench
            .engine
            .resume(call)
            .expect("queued")
            .await
            .expect("resumed");
        let resume = peer.next(|message| message.is("INVITE"));
        peer.quiet(QUIET, |message| message.is("INFO"));
        let answer = peer.sdp(&resume, "sendrecv", true);
        peer.reply(&resume, 200, "OK", "", Some(("application/sdp", &answer)));
        let first = peer.next(|message| message.is("ACK") || message.is("INFO"));
        assert!(first.is("ACK"), "{}", first.text);
        let mut digits = Vec::new();
        while digits.len() < 2 {
            let info = peer.next(|message| message.is("INFO"));
            peer.reply(&info, 200, "OK", "", None);
            digits.push(info.body().lines().next().unwrap_or_default().to_owned());
        }
        assert_eq!(digits, ["Signal=1", "Signal=2"]);
        peer.quiet(QUIET, |message| message.is("INFO"));
        bench.engine.shutdown().await;
    });
}
