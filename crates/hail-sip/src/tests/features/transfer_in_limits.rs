use super::support::{QUIET, TARGET, bench, connect, refer, requested, sipfrag};
use crate::config::prepare_refer_target;
use crate::tests::peer::Peer;
use crate::tests::{block_on, exclusive, stopped, until};
use crate::*;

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
