use std::collections::{BTreeMap, BTreeSet};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::cli::{Cli, SOURCE_HZ as HAIL_HZ, TARGET_HZ};
use crate::farend::{FarEnd, SOURCE_HZ as FAR_HZ};
use crate::sip::Message;
use crate::wav::Audio;
use crate::world::World;

const FAR_USER: &str = "1003";
const SECURE_USER: &str = "1004";
const HOLD_USER: &str = "1005";
const SETTLE: Duration = Duration::from_secs(2);
const LOUD_SECONDS: f64 = 0.25;
const QUIET_SECONDS: f64 = 0.1;
const TONE_SHARE: f64 = 0.3;

fn heard(world: &World, what: &str, hz: f64, read: impl Fn() -> Option<Audio>) {
    let deadline = Instant::now() + world.settings.wait;
    let mut last = "no audio file".to_owned();
    loop {
        if let Some(audio) = read() {
            let share = audio.share_of(hz);
            last = format!(
                "{} samples, {:.2} s loud, {:.2} of the energy at {hz} Hz",
                audio.len(),
                audio.loud_seconds(),
                share
            );
            if audio.loud_seconds() >= LOUD_SECONDS && share >= TONE_SHARE {
                return;
            }
        }
        if Instant::now() > deadline {
            panic!("{what} did not carry the {hz} Hz tone: {last}");
        }
        sleep(Duration::from_millis(500));
    }
}

fn media_both_ways(world: &World, hail: &Cli, far: &FarEnd) {
    let sink = hail.sink();
    heard(world, "the audio received by hail-cli", FAR_HZ, || {
        Audio::read(&sink)
    });
    heard(world, "the audio received by the far end", HAIL_HZ, || {
        far.received()
    });
}

fn quiet(what: &str, mark: usize, read: impl Fn() -> Option<Audio>) {
    sleep(SETTLE);
    let heard_since = read()
        .unwrap_or_else(|| panic!("{what}: no audio file"))
        .after(mark)
        .loud_seconds();
    assert!(
        heard_since < QUIET_SECONDS,
        "{what} carried {heard_since:.2} s of sound while the call was held"
    );
}

fn answer_and_check(world: &World, hail: &mut Cli, far: &FarEnd) -> String {
    let id = hail.wait_incoming();
    hail.must("call_answer", json!({ "callId": id }));
    hail.wait_phase(&id, "established");
    world.eventually("the far end to see the answer", || {
        (far.established(0) >= 1).then_some(())
    });
    id
}

fn outbound(
    world: &mut World,
    hail: &mut Cli,
    far: &FarEnd,
    account: &str,
    number: &str,
) -> String {
    let pbx = world.pbx;
    let call = hail.dial(account, &pbx.target(number));
    hail.wait_phase(&call, "established");
    world.eventually("the far end to answer", || {
        (far.established(0) >= 1).then_some(())
    });
    call
}

fn finish(hail: Cli, far: FarEnd) {
    assert_eq!(hail.stop(), Some(0), "hail-cli did not stop cleanly");
    far.stop();
}

fn register_seen(messages: &[Message], number: &str) -> bool {
    let wanted = format!("sip:{number}@");
    messages.iter().any(|message| {
        message.is_request("REGISTER")
            && message.header("To").is_some_and(|to| to.contains(&wanted))
    })
}

pub fn register(world: &mut World) {
    let pbx = world.pbx;
    let mut trusted = Cli::start(world, "trusted", true, HAIL_HZ);
    trusted.register(pbx, "1001", "off");
    world.eventually("the PBX trace to hold the REGISTER of 1001", || {
        register_seen(&world.trace.messages(), "1001").then_some(())
    });
    let mut untrusted = Cli::start(world, "untrusted", false, HAIL_HZ);
    untrusted.create_account(pbx, "1002", "off");
    untrusted.wait_for("the registration without the lab CA to fail", |state| {
        state["accounts"][0]["status"] == "failed"
    });
    sleep(SETTLE);
    assert!(
        !register_seen(&world.trace.messages(), "1002"),
        "the PBX saw a REGISTER for 1002 from the instance that does not trust the lab CA: the TLS handshake did not abort before SIP"
    );
    assert_eq!(untrusted.stop(), Some(0));
    assert_eq!(trusted.stop(), Some(0));
}

pub fn outbound_call(world: &mut World) {
    let pbx = world.pbx;
    let far = FarEnd::start(world, pbx, FAR_USER, None);
    let mut hail = Cli::start(world, "caller", true, HAIL_HZ);
    let account = hail.register(pbx, "1001", "off");
    let call = outbound(world, &mut hail, &far, &account, FAR_USER);
    media_both_ways(world, &hail, &far);
    hail.must("call_hangup", json!({ "callId": call }));
    hail.wait_no_calls();
    world.eventually("the far end to see the hang up", || {
        (far.hangups_seen(0) >= 1).then_some(())
    });
    finish(hail, far);
}

pub fn inbound_call(world: &mut World) {
    let pbx = world.pbx;
    let mut far = FarEnd::start(world, pbx, FAR_USER, None);
    let mut hail = Cli::start(world, "callee", true, HAIL_HZ);
    hail.register(pbx, "1001", "off");
    far.dial(&format!("sip:1001@{}", pbx.host()));
    answer_and_check(world, &mut hail, &far);
    media_both_ways(world, &hail, &far);
    far.hangup();
    hail.wait_no_calls();
    finish(hail, far);
}

fn sdp_direction_seen(messages: &[Message], wanted: &[&str]) -> bool {
    messages.iter().any(|message| {
        message.is_request("INVITE")
            && message.offers_audio()
            && wanted.contains(&message.direction())
    })
}

pub fn hold_resume(world: &mut World) {
    let pbx = world.pbx;
    let far = FarEnd::start(world, pbx, HOLD_USER, None);
    let mut hail = Cli::start(world, "holder", true, HAIL_HZ);
    let account = hail.register(pbx, "1001", "off");
    let call = outbound(world, &mut hail, &far, &account, HOLD_USER);
    media_both_ways(world, &hail, &far);

    let before_hold = far.mark();
    hail.must("call_hold", json!({ "callId": call }));
    hail.wait_media(&call, "held");
    world.eventually("the far end to see a re-INVITE that holds the call", || {
        sdp_direction_seen(&far.messages_since(before_hold), &["sendonly", "inactive"])
            .then_some(())
    });

    let sink = hail.sink();
    sleep(SETTLE);
    let held_mark = sink_len(&hail);
    quiet("the audio received by hail-cli", held_mark, || {
        Audio::read(&sink)
    });
    let hail_mark = sink_len(&hail);
    let far_mark = far.received().map_or(0, |audio| audio.len());
    let before_resume = far.mark();
    hail.must("call_resume", json!({ "callId": call }));
    hail.wait_media(&call, "live");
    world.eventually(
        "the far end to see a re-INVITE that resumes the call",
        || sdp_direction_seen(&far.messages_since(before_resume), &["sendrecv"]).then_some(()),
    );
    heard(
        world,
        "the audio received by hail-cli after the resume",
        FAR_HZ,
        || Audio::read(&sink).map(|audio| audio.after(hail_mark)),
    );
    heard(
        world,
        "the audio received by the far end after the resume",
        HAIL_HZ,
        || far.received().map(|audio| audio.after(far_mark)),
    );

    hail.must("call_hangup", json!({ "callId": call }));
    hail.wait_no_calls();
    finish(hail, far);
}

pub fn dtmf_rfc4733(world: &mut World) {
    const DIGITS: &str = "1*5#D";
    let pbx = world.pbx;
    let far = FarEnd::start(world, pbx, FAR_USER, None);
    let mut hail = Cli::start(world, "sender", true, HAIL_HZ);
    let account = hail.register(pbx, "1001", "off");
    let call = outbound(world, &mut hail, &far, &account, FAR_USER);
    sleep(SETTLE);
    let before = far.mark();
    hail.must("call_dtmf", json!({ "callId": call, "digits": DIGITS }));
    world.eventually("the far end to receive every digit", || {
        (far.digits(before) == DIGITS).then_some(())
    });
    let carrier = far.dtmf_carrier(before);
    world.notes.push(format!(
        "hail-cli sent RFC 4733 events; the far end received them as {carrier}"
    ));
    hail.must("call_hangup", json!({ "callId": call }));
    hail.wait_no_calls();
    finish(hail, far);
}

pub fn dtmf_sip_info(_world: &mut World) {
    unreachable!("skipped before it runs");
}

pub fn dtmf_inband(_world: &mut World) {
    unreachable!("skipped before it runs");
}

fn refer_seen(world: &World) -> Message {
    world.eventually("the PBX to see a REFER", || {
        world
            .trace
            .messages()
            .into_iter()
            .find(|message| message.is_request("REFER"))
    })
}

fn sink_len(cli: &Cli) -> usize {
    Audio::read(&cli.sink()).map_or(0, |audio| audio.len())
}

fn hear_the_transfer(
    world: &World,
    far: &FarEnd,
    target: &Cli,
    far_before: usize,
    target_before: usize,
) {
    let sink = target.sink();
    heard(
        world,
        "the audio received by the transfer target",
        FAR_HZ,
        || Audio::read(&sink).map(|audio| audio.after(target_before)),
    );
    heard(
        world,
        "the audio received by the far end after the transfer",
        TARGET_HZ,
        || far.received().map(|audio| audio.after(far_before)),
    );
}

pub fn blind_transfer(world: &mut World) {
    let pbx = world.pbx;
    let far = FarEnd::start(world, pbx, FAR_USER, None);
    let mut transferor = Cli::start(world, "transferor", true, HAIL_HZ);
    let account = transferor.register(pbx, "1001", "off");
    let mut target = Cli::start(world, "target", true, TARGET_HZ);
    target.register(pbx, "1002", "off");
    let call = outbound(world, &mut transferor, &far, &account, FAR_USER);
    media_both_ways(world, &transferor, &far);

    let far_before = far.received().map_or(0, |audio| audio.len());
    transferor.must(
        "call_transfer_blind",
        json!({ "callId": call, "target": pbx.target("1002") }),
    );
    refer_seen(world);
    let received = target.wait_incoming();
    target.must("call_answer", json!({ "callId": received }));
    target.wait_phase(&received, "established");
    transferor.wait_no_calls();
    hear_the_transfer(world, &far, &target, far_before, 0);

    target.must("call_hangup", json!({ "callId": received }));
    target.wait_no_calls();
    assert_eq!(transferor.stop(), Some(0));
    assert_eq!(target.stop(), Some(0));
    far.stop();
}

pub fn attended_transfer(world: &mut World) {
    let pbx = world.pbx;
    let far = FarEnd::start(world, pbx, FAR_USER, None);
    let mut transferor = Cli::start(world, "transferor", true, HAIL_HZ);
    let account = transferor.register(pbx, "1001", "off");
    let mut target = Cli::start(world, "target", true, TARGET_HZ);
    target.register(pbx, "1002", "off");
    let call = outbound(world, &mut transferor, &far, &account, FAR_USER);
    media_both_ways(world, &transferor, &far);

    let consult = transferor.must(
        "call_consult_start",
        json!({ "callId": call, "accountId": account, "target": pbx.target("1002") }),
    );
    let consult = consult["callId"]
        .as_str()
        .expect("consultation call id")
        .to_owned();
    let first = target.wait_incoming();
    target.must("call_answer", json!({ "callId": first }));
    target.wait_phase(&first, "established");
    transferor.wait_phase(&consult, "established");
    sleep(SETTLE);

    let far_before = far.received().map_or(0, |audio| audio.len());
    let target_before = sink_len(&target);
    transferor.must("call_transfer_complete", json!({ "callId": call }));
    let refer = refer_seen(world);
    let refer_to = refer.header("Refer-To").unwrap_or("");
    assert!(
        refer_to.contains("Replaces="),
        "the REFER of an attended transfer carries no Replaces: {refer_to}"
    );
    transferor.wait_no_calls();
    hear_the_transfer(world, &far, &target, far_before, target_before);

    let talking = target.calls()[0]["id"]
        .as_str()
        .expect("call id")
        .to_owned();
    target.must("call_hangup", json!({ "callId": talking }));
    target.wait_no_calls();
    assert_eq!(transferor.stop(), Some(0));
    assert_eq!(target.stop(), Some(0));
    far.stop();
}

fn assert_all_audio_sdp_encrypted(who: &str, messages: &[Message], legs: usize) {
    let audio: Vec<&Message> = messages.iter().filter(|m| m.offers_audio()).collect();
    let plain: Vec<String> = audio
        .iter()
        .filter(|m| m.crypto_lines() == 0)
        .map(|m| format!("{} ({})", m.start, m.profile()))
        .collect();
    assert!(
        plain.is_empty(),
        "{who} saw audio SDP without a=crypto: {plain:?}"
    );
    let mut per_leg: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for message in &audio {
        let id = message
            .header("Call-ID")
            .unwrap_or_else(|| panic!("{who} saw audio SDP without a Call-ID: {}", message.start));
        let (offers, answers) = per_leg.entry(id).or_default();
        if message.method().is_some() {
            *offers += 1;
        } else if message.status().is_some_and(|code| code / 100 == 2) {
            *answers += 1;
        }
    }
    let encrypted_legs = per_leg
        .values()
        .filter(|(offers, answers)| *offers >= 1 && *answers >= 1)
        .count();
    assert!(
        encrypted_legs >= legs,
        "{who} saw {encrypted_legs} legs with an offer and an answer carrying a=crypto, expected {legs}: {per_leg:?}"
    );
}

pub fn srtp_sdes(world: &mut World) {
    let pbx = world.pbx;
    let far = FarEnd::start(world, pbx, SECURE_USER, Some("srtp-mand"));
    let mut hail = Cli::start(world, "secure", true, HAIL_HZ);
    let account = hail.register(pbx, "1001", "required");
    let call = outbound(world, &mut hail, &far, &account, SECURE_USER);
    media_both_ways(world, &hail, &far);
    hail.must("call_hangup", json!({ "callId": call }));
    hail.wait_no_calls();

    let legs = if pbx.proxy_only() { 1 } else { 2 };
    world.eventually("the PBX trace to hold the answers", || {
        let answers = world
            .trace
            .messages()
            .iter()
            .filter(|m| m.offers_audio() && m.status().is_some_and(|code| code / 100 == 2))
            .filter_map(|m| m.header("Call-ID").map(str::to_owned))
            .collect::<BTreeSet<String>>();
        (answers.len() >= legs).then_some(())
    });
    assert_all_audio_sdp_encrypted("the PBX", &world.trace.messages(), legs);
    assert_all_audio_sdp_encrypted("the far end", &far.messages_since(0), 1);
    world.notes.push(
        "the SDP of the call carries a=crypto in every offer and answer; the call state of hail-cli has no encryption field yet, so it is not asserted".to_owned(),
    );
    finish(hail, far);
}
