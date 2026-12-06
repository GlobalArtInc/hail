use super::audio_support::{
    answered, audio_bench, device_failures, established, failed, failures, files, named, reoffer,
    switch,
};
use super::support::connect;
use crate::tests::peer::Peer;
use crate::tests::{block_on, exclusive};
use crate::*;

fn only_the_used_role_is_opened(peer_direction: &str, used: AudioRole) {
    let _guard = exclusive();
    let files = files();
    let mut bench = audio_bench(&files);
    let mut peer = Peer::new("2002");
    let missing = files.scratch.0.join("unplugged.wav");
    let unwritable = files.scratch.0.join("absent").join("sink.wav");
    block_on(async {
        switch(&bench.engine, AudioRole::Capture, named(&missing)).await;
        switch(&bench.engine, AudioRole::Playback, named(&unwritable)).await;
        let (call, _, seen) = answered(&mut bench, &mut peer, peer_direction).await;
        assert_eq!(device_failures(&seen), vec![failed(call, used)], "{seen:?}");
        assert!(failures(&mut bench).await.is_empty());
        assert!(established(&bench, call).await, "{seen:?}");
        bench.engine.shutdown().await;
    });
}

#[test]
fn a_call_we_only_hear_never_opens_the_chosen_source() {
    only_the_used_role_is_opened("sendonly", AudioRole::Playback);
}

#[test]
fn a_call_we_only_speak_on_never_opens_the_chosen_player() {
    only_the_used_role_is_opened("recvonly", AudioRole::Capture);
}

#[test]
fn a_reinvite_on_a_live_call_does_not_open_its_devices_again() {
    let _guard = exclusive();
    let files = files();
    let mut bench = audio_bench(&files);
    let mut peer = Peer::new("2002");
    block_on(async {
        let (call, invite) = connect(&mut bench, &mut peer, false).await;
        switch(&bench.engine, AudioRole::Playback, named(&files.other_sink)).await;
        assert!(files.other_sink.is_file(), "the chosen sink is open");
        std::fs::remove_file(&files.other_sink).expect("remove the open sink");

        reoffer(&mut peer, &invite, "sendrecv");
        assert!(failures(&mut bench).await.is_empty());
        assert!(
            !files.other_sink.exists(),
            "the playing sink was opened a second time"
        );
        assert!(established(&bench, call).await);
        bench.engine.shutdown().await;
    });
}
