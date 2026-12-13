use super::*;

fn rdata(priority: u16, weight: u16, port: u16, labels: &[&str]) -> Vec<u8> {
    let mut data = Vec::new();
    for field in [priority, weight, port] {
        data.extend_from_slice(&field.to_be_bytes());
    }
    for label in labels {
        data.push(u8::try_from(label.len()).unwrap());
        data.extend_from_slice(label.as_bytes());
    }
    data.push(0);
    data
}

fn target(priority: u16, weight: u16, port: u16, name: &str) -> SrvTarget {
    SrvTarget {
        priority,
        weight,
        port,
        target: name.to_owned(),
    }
}

fn answer(collector: &mut Collector, records: &[Vec<u8>]) {
    for (index, record) in records.iter().enumerate() {
        assert_eq!(collector.finish(), None);
        let more = if index + 1 < records.len() {
            FLAG_MORE_COMING
        } else {
            0
        };
        collector.reply(FLAG_ADD | more, NO_ERROR, TYPE_SRV, record);
    }
}

#[test]
fn srv_rdata_becomes_a_fully_qualified_target() {
    assert_eq!(
        parse_srv(&rdata(10, 5, 5061, &["sip", "example", "com"])),
        Some(target(10, 5, 5061, "sip.example.com."))
    );
}

#[test]
fn truncated_srv_rdata_is_refused() {
    let whole = rdata(10, 5, 5061, &["sip", "example", "com"]);
    for cut in 0..whole.len() {
        assert_eq!(parse_srv(&whole[..cut]), None, "{cut} bytes");
    }
}

#[test]
fn a_target_longer_than_a_dns_name_is_refused() {
    let label = "a".repeat(usize::from(MAX_LABEL));
    let longest = rdata(
        0,
        0,
        443,
        &[&label, &label, &label, &"a".repeat(61)].map(String::as_str),
    );
    assert_eq!(longest.len() - FIXED_FIELDS, MAX_WIRE_NAME);
    assert!(parse_srv(&longest).is_some());
    let oversize = rdata(
        0,
        0,
        443,
        &[&label, &label, &label, &"a".repeat(62)].map(String::as_str),
    );
    assert_eq!(parse_srv(&oversize), None);
}

#[test]
fn labels_that_are_not_plain_host_labels_are_refused() {
    let fixed = [0, 10, 0, 5, 1, 187];
    for name in [
        &[0xc0, 0x0c][..],
        &[3, b's', b'i', b'p', 0, 0][..],
        &[3, b's', b'.', b'p', 0][..],
        &[3, b's', 0xff, b'p', 0][..],
    ] {
        assert_eq!(parse_srv(&[&fixed[..], name].concat()), None, "{name:?}");
    }
}

#[test]
fn a_negative_answer_ends_the_lookup_with_no_records() {
    let mut collector = Collector::default();
    collector.reply(FLAG_ADD, NO_SUCH_RECORD, 0, &[]);
    assert_eq!(collector.finish(), Some(Ok(Vec::new())));
}

#[test]
fn records_are_ordered_by_priority_then_weight() {
    let mut collector = Collector::default();
    answer(
        &mut collector,
        &[
            rdata(20, 100, 443, &["c", "example"]),
            rdata(10, 1, 443, &["b", "example"]),
            rdata(10, 5, 443, &["a", "example"]),
        ],
    );
    assert_eq!(
        collector.finish(),
        Some(Ok(vec![
            target(10, 5, 443, "a.example."),
            target(10, 1, 443, "b.example."),
            target(20, 100, 443, "c.example."),
        ]))
    );
}

#[test]
fn only_the_most_preferred_records_are_kept() {
    let mut collector = Collector::default();
    let last = u16::try_from(MAX_RECORDS).unwrap();
    let records: Vec<Vec<u8>> = (0..=last)
        .rev()
        .map(|priority| rdata(priority, 0, 443, &["sip", "example"]))
        .collect();
    answer(&mut collector, &records);
    let kept = collector.finish().unwrap().unwrap();
    assert_eq!(kept.len(), MAX_RECORDS);
    assert_eq!(kept.first().map(|kept| kept.priority), Some(0));
    assert_eq!(kept.last().map(|kept| kept.priority), Some(last - 1));
}

#[test]
fn a_silent_daemon_times_out_at_the_deadline() {
    let (socket, _daemon) = UnixStream::pair().unwrap();
    let (_cancel, cancelled) = UnixStream::pair().unwrap();
    let started = Instant::now();
    let deadline = started + Duration::from_millis(150);
    assert_eq!(
        wait(socket.as_raw_fd(), cancelled.as_raw_fd(), deadline),
        Ok(Wake::TimedOut)
    );
    assert!(Instant::now() >= deadline);
}

#[test]
fn dropping_the_lookup_wakes_the_blocked_wait() {
    let (socket, _daemon) = UnixStream::pair().unwrap();
    let (cancel, cancelled) = UnixStream::pair().unwrap();
    let started = Instant::now();
    drop(cancel);
    assert_eq!(
        wait(
            socket.as_raw_fd(),
            cancelled.as_raw_fd(),
            started + Duration::from_secs(30)
        ),
        Ok(Wake::Cancelled)
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
#[ignore = "needs internet access: cargo test -p hail-core --lib -- --ignored a_public_srv_record_resolves_through_dnssd"]
async fn a_public_srv_record_resolves_through_dnssd() {
    let found = lookup_srv("_imaps._tcp.gmail.com.", Duration::from_secs(10))
        .await
        .unwrap();
    assert!(
        found
            .iter()
            .any(|record| record.port == 993 && record.target == "imap.gmail.com."),
        "{found:?}"
    );
    let started = Instant::now();
    let none = lookup_srv("_hail._tcp.example.com.", Duration::from_secs(10)).await;
    assert_eq!(none, Ok(Vec::new()));
    assert!(started.elapsed() < Duration::from_secs(5));
}
