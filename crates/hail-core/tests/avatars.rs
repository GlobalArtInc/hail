mod avatar_support;
mod common;

use std::future::Future;
use std::time::Duration;

use avatar_support::{
    ID, IMMUTABLE, Lab, NEXT, Script, TOKEN, avatars, file_name, jpeg, listed, session, user,
};
use common::TempDir;
use hail_core::avatar::{
    AvatarLimits, BLOCK_BYTES, DEFAULT_RETRY_AFTER, DIR_NAME, FAILURE_BACKOFF, MAX_IMAGE_BYTES,
    MAX_RETRY_AFTER,
};

fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

const TICK: Duration = Duration::from_millis(1);

async fn poll_once<F: Future + Unpin>(future: &mut F) -> Option<F::Output> {
    tokio::select! {
        biased;
        output = future => Some(output),
        () = std::future::ready(()) => None,
    }
}

fn image_with(headers: &[(&'static str, &str)], body: Vec<u8>) -> Script {
    let mut headers: Vec<(&'static str, String)> = headers
        .iter()
        .map(|(name, value)| (*name, (*value).to_owned()))
        .collect();
    headers.push(("content-type", "image/jpeg".to_owned()));
    Script::Answer {
        status: 200,
        headers,
        body,
    }
}

#[tokio::test]
async fn a_miss_asks_the_server_once_and_later_reads_come_from_memory_and_disk() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    let requests = lab.server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].path, format!("/api/v1/users/{ID}/avatar"));
    assert_eq!(requests[0].query.as_deref(), Some("v=h0123456789abcdef"));
    assert_eq!(
        requests[0].authorization.as_deref(),
        Some("Bearer access-1")
    );
    assert_eq!(requests[0].if_none_match, None);
    let names = listed(cache.path());
    assert_eq!(names, [file_name(lab.server.origin(), ID)]);
    for server_text in [ID, TOKEN, "access-1", "127.0.0.1"] {
        assert!(!names[0].contains(server_text), "{server_text}");
    }

    let fresh = avatars(&lab.clock, cache.path(), AvatarLimits::default());
    fresh.bind(lab.session.clone());
    assert_eq!(
        fresh.get(ID, TOKEN).await.as_deref(),
        Some(&jpeg(ID, TOKEN)[..])
    );
    assert_eq!(lab.server.count(), 1);

    assert_eq!(lab.get(ID, NEXT).await, Some(jpeg(ID, NEXT)));
    let requests = lab.server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].query.as_deref(), Some("v=h1111111111111111"));
    assert_eq!(requests[1].if_none_match, None);
    assert_eq!(listed(cache.path()).len(), 1);
}

#[tokio::test]
async fn an_expired_picture_is_revalidated_with_its_tag_and_a_304_keeps_the_bytes() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    lab.server.script(Script::Image("private, max-age=60"));
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    lab.clock.advance(seconds(59));
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert_eq!(lab.server.count(), 1);

    lab.clock.advance(seconds(2));
    lab.server.script(Script::status(
        304,
        &[
            ("etag", "\"h0123456789abcdef\""),
            ("cache-control", "private, max-age=60"),
        ],
    ));
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    let requests = lab.server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[1].if_none_match.as_deref(),
        Some("\"h0123456789abcdef\"")
    );
    lab.clock.advance(seconds(59));
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert_eq!(lab.server.count(), 2);

    lab.clock.advance(seconds(2));
    lab.server.script(Script::Image(IMMUTABLE));
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert_eq!(lab.server.count(), 3);
}

#[tokio::test]
async fn a_missing_picture_is_remembered_for_the_max_age_the_server_gave() {
    for (cache_control, max_age) in [
        ("private, max-age=60", 60),
        ("private, max-age=86400", 86_400),
    ] {
        let cache = TempDir::new();
        let lab = Lab::start(cache.path()).await;
        lab.server
            .script(Script::status(404, &[("cache-control", cache_control)]));
        assert_eq!(lab.get(ID, TOKEN).await, None);
        lab.clock.advance(seconds(max_age - 1));
        assert_eq!(lab.get(ID, TOKEN).await, None, "{cache_control}");
        assert_eq!(lab.server.count(), 1, "{cache_control}");
        lab.clock.advance(seconds(2));
        assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
        assert_eq!(lab.server.count(), 2, "{cache_control}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_callers_for_one_picture_share_one_request() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    lab.server.script(Script::Hold);
    let callers: Vec<_> = (0..8)
        .map(|_| {
            let avatars = lab.avatars.clone();
            tokio::spawn(async move { avatars.get(ID, TOKEN).await.map(|bytes| bytes.to_vec()) })
        })
        .collect();
    let deadline = std::time::Instant::now() + seconds(20);
    while lab.server.count() == 0 {
        assert!(std::time::Instant::now() < deadline, "no request arrived");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    lab.server.fake.release.notify_one();
    for caller in callers {
        let found = tokio::time::timeout(seconds(20), caller).await.unwrap();
        assert_eq!(found.unwrap(), Some(jpeg(ID, TOKEN)));
    }
    assert_eq!(lab.server.count(), 1);
}

#[tokio::test]
async fn nothing_is_asked_or_read_without_a_well_formed_token_and_user_id() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    assert!(lab.get(ID, TOKEN).await.is_some());
    assert_eq!(lab.get(ID, "").await, None);
    let long = "0".repeat(4096);
    for token in [
        "../../../etc/pass",
        "H0123456789ABCDEF",
        "h0123456789abcdé",
        "h0123456789abcde/",
        "h0123456789abcdef0",
        long.as_str(),
    ] {
        assert_eq!(lab.get(ID, token).await, None, "{token}");
    }
    for id in [
        "../../../../../../../../../../../../",
        "0190F3A2-7C4E-7B8A-9D1E-2F3A4B5C6D7E",
        "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6dé",
        "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e/..",
        long.as_str(),
        "",
    ] {
        assert_eq!(lab.get(id, TOKEN).await, None, "{id}");
    }
    assert_eq!(lab.server.count(), 1);
    assert_eq!(listed(cache.path()), [file_name(lab.server.origin(), ID)]);
}

#[tokio::test]
async fn a_redirect_is_not_followed_so_the_bearer_never_reaches_another_origin() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    let elsewhere = avatar_support::FakeServer::elsewhere().await;
    let target = format!("{}/api/v1/users/{ID}/avatar?v={TOKEN}", elsewhere.origin());
    lab.server
        .script(Script::status(302, &[("location", target.as_str())]));
    assert_eq!(lab.get(ID, TOKEN).await, None);
    assert_eq!(lab.get(ID, TOKEN).await, None);
    assert_eq!(lab.server.count(), 1);
    assert!(elsewhere.requests().is_empty());
}

#[tokio::test]
async fn an_answer_that_is_not_a_jpeg_or_is_too_large_is_dropped_for_a_minute() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    let mut oversize = jpeg(ID, TOKEN);
    oversize.resize(MAX_IMAGE_BYTES + 1, 0);
    let answers = [
        ("image/png", jpeg(ID, TOKEN)),
        ("image/jpeg", b"\x89PNG\r\n\x1a\n".to_vec()),
        ("text/html", b"<svg onload=alert(1)>".to_vec()),
        ("image/jpeg", oversize),
    ];
    for (n, (content_type, body)) in answers.into_iter().enumerate() {
        let who = user(u8::try_from(n).unwrap());
        let before = lab.server.count();
        lab.server.script(Script::Answer {
            status: 200,
            headers: vec![("content-type", content_type.to_owned())],
            body,
        });
        assert_eq!(lab.get(&who, TOKEN).await, None, "{n}");
        lab.clock.advance(seconds(59));
        assert_eq!(lab.get(&who, TOKEN).await, None, "{n}");
        assert_eq!(lab.server.count(), before + 1, "{n}");
        lab.clock.advance(seconds(2));
        assert_eq!(lab.get(&who, TOKEN).await, Some(jpeg(&who, TOKEN)), "{n}");
    }
}

#[tokio::test]
async fn a_429_pauses_every_picture_request_for_its_retry_after() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    lab.server
        .script(Script::status(429, &[("retry-after", "30")]));
    let other = user(1);
    assert_eq!(lab.get(ID, TOKEN).await, None);
    assert_eq!(lab.get(&other, TOKEN).await, None);
    lab.clock.advance(seconds(29));
    assert_eq!(lab.get(&other, TOKEN).await, None);
    assert_eq!(lab.server.count(), 1);
    lab.clock.advance(seconds(2));
    assert_eq!(lab.get(&other, TOKEN).await, Some(jpeg(&other, TOKEN)));
    assert_eq!(lab.server.count(), 2);
}

#[tokio::test]
async fn a_wipe_forgets_every_picture_and_another_server_never_reads_the_old_files() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    assert!(lab.get(ID, TOKEN).await.is_some());
    assert!(lab.avatars.wipe().await);
    assert!(listed(cache.path()).is_empty());
    assert_eq!(lab.get(ID, TOKEN).await, None);
    assert_eq!(lab.server.count(), 1);

    lab.avatars.bind(lab.session.clone());
    assert!(lab.get(ID, TOKEN).await.is_some());
    assert_eq!(lab.server.count(), 2);

    let other = avatar_support::FakeServer::start().await;
    let moved = session(&other, lab.clock.clone()).await;
    let next = avatars(&lab.clock, cache.path(), AvatarLimits::default());
    next.bind(moved);
    assert_eq!(
        next.get(ID, TOKEN).await.as_deref(),
        Some(&jpeg(ID, TOKEN)[..])
    );
    assert_eq!(other.count(), 1);
    assert_eq!(listed(cache.path()), [file_name(other.origin(), ID)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_still_on_its_way_at_a_wipe_is_neither_given_nor_kept() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    lab.server.script(Script::Hold);
    let avatars = lab.avatars.clone();
    let caller = tokio::spawn(async move { avatars.get(ID, TOKEN).await });
    let deadline = std::time::Instant::now() + seconds(20);
    while lab.server.count() == 0 {
        assert!(std::time::Instant::now() < deadline, "no request arrived");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(lab.avatars.wipe().await);
    lab.server.fake.release.notify_one();
    let found = tokio::time::timeout(seconds(20), caller).await.unwrap();
    assert_eq!(found.unwrap(), None);
    assert!(listed(cache.path()).is_empty());
}

#[tokio::test]
async fn the_disk_keeps_the_most_recently_used_pictures_within_its_budget() {
    let cache = TempDir::new();
    let limits = AvatarLimits {
        memory_entries: 1,
        disk_bytes: 3 * BLOCK_BYTES,
    };
    let lab = Lab::with_limits(cache.path(), limits).await;
    let people: Vec<String> = (1..=4).map(user).collect();
    for who in &people[..3] {
        assert!(lab.get(who, TOKEN).await.is_some());
    }
    assert!(lab.get(&people[0], TOKEN).await.is_some());
    assert_eq!(lab.server.count(), 3);
    assert!(lab.get(&people[3], TOKEN).await.is_some());
    let origin = lab.server.origin();
    let mut kept: Vec<String> = [&people[0], &people[2], &people[3]]
        .into_iter()
        .map(|who| file_name(origin, who))
        .collect();
    kept.sort();
    assert_eq!(listed(cache.path()), kept);
}

#[tokio::test]
async fn a_corrupt_or_foreign_file_is_removed_and_the_picture_fetched_again() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    assert!(lab.get(ID, TOKEN).await.is_some());
    let dir = cache.path().join(DIR_NAME);
    let path = dir.join(file_name(lab.server.origin(), ID));
    let whole = std::fs::read(&path).unwrap();
    std::fs::write(&path, &whole[..whole.len() / 2]).unwrap();
    std::fs::write(dir.join("notes.txt"), b"left by someone").unwrap();
    std::fs::write(
        dir.join(format!("{}.0011.tmp", file_name("x", ID))),
        b"half",
    )
    .unwrap();

    let fresh = avatars(&lab.clock, cache.path(), AvatarLimits::default());
    fresh.bind(lab.session.clone());
    assert_eq!(
        fresh.get(ID, TOKEN).await.as_deref(),
        Some(&jpeg(ID, TOKEN)[..])
    );
    assert_eq!(lab.server.count(), 2);
    assert_eq!(listed(cache.path()), [file_name(lab.server.origin(), ID)]);
    assert_eq!(std::fs::read(&path).unwrap().len(), whole.len());
}

#[tokio::test]
async fn a_429_pause_is_capped_at_five_minutes_and_is_ten_seconds_without_a_number_of_seconds() {
    for (retry_after, pause) in [
        (Some("99999999"), MAX_RETRY_AFTER),
        (None, DEFAULT_RETRY_AFTER),
        (Some("Wed, 21 Oct 2026 07:28:00 GMT"), DEFAULT_RETRY_AFTER),
    ] {
        let cache = TempDir::new();
        let lab = Lab::start(cache.path()).await;
        let headers: Vec<(&'static str, &str)> = retry_after
            .map(|value| ("retry-after", value))
            .into_iter()
            .collect();
        lab.server.script(Script::status(429, &headers));
        assert_eq!(lab.get(ID, TOKEN).await, None);
        lab.clock.advance(pause - TICK);
        assert_eq!(lab.get(ID, TOKEN).await, None, "{retry_after:?}");
        assert_eq!(lab.server.count(), 1, "{retry_after:?}");
        lab.clock.advance(TICK);
        assert_eq!(
            lab.get(ID, TOKEN).await,
            Some(jpeg(ID, TOKEN)),
            "{retry_after:?}"
        );
        assert_eq!(lab.server.count(), 2, "{retry_after:?}");
    }
}

#[tokio::test]
async fn a_server_error_after_expiry_keeps_the_picture_of_the_same_token_for_the_backoff() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    lab.server.script(Script::Image("private, max-age=60"));
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    lab.clock.advance(seconds(61));
    lab.server.script(Script::status(503, &[]));
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert_eq!(lab.server.count(), 2);
    lab.clock.advance(FAILURE_BACKOFF - TICK);
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert_eq!(lab.server.count(), 2);
    lab.clock.advance(TICK);
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert_eq!(lab.server.count(), 3);

    lab.server.script(Script::status(503, &[]));
    assert_eq!(lab.get(ID, NEXT).await, None);
    assert_eq!(lab.server.count(), 4);
}

#[tokio::test]
async fn a_401_refreshes_the_bearer_and_asks_once_more_with_the_new_one() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    lab.server.script(Script::status(401, &[]));
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    let bearers: Vec<Option<String>> = lab
        .server
        .requests()
        .into_iter()
        .map(|seen| seen.authorization)
        .collect();
    assert_eq!(
        bearers,
        [
            Some("Bearer access-1".to_owned()),
            Some("Bearer access-2".to_owned())
        ]
    );
}

#[tokio::test]
async fn a_second_401_gives_nothing_and_does_not_ask_again_within_the_backoff() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    lab.server.script(Script::status(401, &[]));
    lab.server.script(Script::status(401, &[]));
    assert_eq!(lab.get(ID, TOKEN).await, None);
    assert_eq!(lab.server.count(), 2);
    lab.clock.advance(FAILURE_BACKOFF - TICK);
    assert_eq!(lab.get(ID, TOKEN).await, None);
    assert_eq!(lab.server.count(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_that_gives_up_mid_flight_neither_stops_the_request_nor_leaves_it_behind() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    lab.server.script(Script::HoldImage("no-store"));
    let mut gone = Box::pin(lab.avatars.get(ID, TOKEN));
    assert!(poll_once(&mut gone).await.is_none());
    lab.server.arrived(1).await;
    drop(gone);

    let mut later = Box::pin(lab.avatars.get(ID, TOKEN));
    assert!(poll_once(&mut later).await.is_none());
    lab.server.fake.release.notify_one();
    let found = tokio::time::timeout(seconds(20), later).await.unwrap();
    assert_eq!(found.as_deref(), Some(&jpeg(ID, TOKEN)[..]));
    assert_eq!(lab.server.count(), 1);

    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert_eq!(lab.server.count(), 2);
}

#[tokio::test]
async fn rewriting_a_picture_within_a_tight_budget_evicts_no_other() {
    let cache = TempDir::new();
    let limits = AvatarLimits {
        memory_entries: 1,
        disk_bytes: 2 * BLOCK_BYTES,
    };
    let lab = Lab::with_limits(cache.path(), limits).await;
    let other = user(1);
    assert!(lab.get(ID, TOKEN).await.is_some());
    assert!(lab.get(&other, TOKEN).await.is_some());
    assert!(lab.get(ID, NEXT).await.is_some());
    let origin = lab.server.origin();
    let mut both = vec![file_name(origin, ID), file_name(origin, &other)];
    both.sort();
    assert_eq!(listed(cache.path()), both);
}

#[tokio::test]
async fn an_unusable_etag_is_neither_stored_in_the_file_nor_sent_back() {
    let long = format!("\"{}\"", "a".repeat(298));
    for tag in [long.as_str(), "\"a b\""] {
        let cache = TempDir::new();
        let lab = Lab::start(cache.path()).await;
        lab.server.script(image_with(
            &[("etag", tag), ("cache-control", "private, max-age=60")],
            jpeg(ID, TOKEN),
        ));
        assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)), "{tag}");
        let fresh = avatars(&lab.clock, cache.path(), AvatarLimits::default());
        fresh.bind(lab.session.clone());
        assert_eq!(
            fresh.get(ID, TOKEN).await.as_deref(),
            Some(&jpeg(ID, TOKEN)[..]),
            "{tag}"
        );
        assert_eq!(lab.server.count(), 1, "{tag}");
        lab.clock.advance(seconds(61));
        assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)), "{tag}");
        let requests = lab.server.requests();
        assert_eq!(requests.len(), 2, "{tag}");
        assert_eq!(requests[1].if_none_match, None, "{tag}");
    }
}

#[tokio::test]
async fn a_no_store_picture_is_given_but_kept_neither_in_memory_nor_on_disk() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    lab.server.script(Script::Image("private, no-store"));
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert!(listed(cache.path()).is_empty());
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert_eq!(lab.server.count(), 2);
}

#[tokio::test]
async fn a_cache_directory_removed_while_running_is_made_again_by_the_next_write() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    lab.server.script(Script::Image("private, max-age=60"));
    assert!(lab.get(ID, TOKEN).await.is_some());
    std::fs::remove_dir_all(cache.path().join(DIR_NAME)).unwrap();
    lab.clock.advance(seconds(61));
    assert!(lab.get(ID, TOKEN).await.is_some());
    assert_eq!(lab.server.count(), 2);
    assert_eq!(listed(cache.path()), [file_name(lab.server.origin(), ID)]);
}

#[cfg(unix)]
fn mode(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::symlink_metadata(path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777
}

#[cfg(unix)]
fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn after_a_wipe_that_could_not_finish_the_disk_is_not_read_until_a_wipe_completes() {
    let cache = TempDir::new();
    let lab = Lab::start(cache.path()).await;
    assert!(lab.get(ID, TOKEN).await.is_some());
    let dir = cache.path().join(DIR_NAME);
    set_mode(&dir, 0o500);
    if std::fs::write(dir.join("probe"), b"").is_ok() {
        set_mode(&dir, 0o700);
        eprintln!("skipped: a read-only directory does not stop this user");
        return;
    }
    assert!(!lab.avatars.wipe().await);
    lab.avatars.bind(lab.session.clone());
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert_eq!(lab.server.count(), 2);
    assert_eq!(mode(&dir), 0o500);
    assert_eq!(listed(cache.path()), [file_name(lab.server.origin(), ID)]);

    set_mode(&dir, 0o700);
    assert!(lab.avatars.wipe().await);
    assert!(listed(cache.path()).is_empty());
    lab.avatars.bind(lab.session.clone());
    assert!(lab.get(ID, TOKEN).await.is_some());
    assert_eq!(lab.server.count(), 3);
    assert_eq!(listed(cache.path()), [file_name(lab.server.origin(), ID)]);
}

#[cfg(unix)]
#[tokio::test]
async fn a_symlinked_cache_directory_is_neither_read_nor_changed_nor_emptied() {
    let first = TempDir::new();
    let lab = Lab::start(first.path()).await;
    assert!(lab.get(ID, TOKEN).await.is_some());
    let name = file_name(lab.server.origin(), ID);
    let outside = TempDir::new();
    std::fs::copy(
        first.path().join(DIR_NAME).join(&name),
        outside.path().join(&name),
    )
    .unwrap();
    std::fs::write(outside.path().join("keep"), b"mine").unwrap();
    set_mode(outside.path(), 0o750);
    let cache = TempDir::new();
    let link = cache.path().join(DIR_NAME);
    std::os::unix::fs::symlink(outside.path(), &link).unwrap();

    let linked = avatars(&lab.clock, cache.path(), AvatarLimits::default());
    linked.bind(lab.session.clone());
    assert_eq!(
        linked.get(ID, TOKEN).await.as_deref(),
        Some(&jpeg(ID, TOKEN)[..])
    );
    assert_eq!(lab.server.count(), 2);
    assert!(!linked.wipe().await);
    let mut kept = vec!["keep".to_owned(), name];
    kept.sort();
    assert_eq!(avatar_support::entries(outside.path()), kept);
    assert_eq!(mode(outside.path()), 0o750);
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_cache_file_swapped_for_a_symlink_is_dropped_and_its_target_left_alone() {
    let cache = TempDir::new();
    let limits = AvatarLimits {
        memory_entries: 1,
        ..AvatarLimits::default()
    };
    let lab = Lab::with_limits(cache.path(), limits).await;
    assert!(lab.get(ID, TOKEN).await.is_some());
    let path = cache
        .path()
        .join(DIR_NAME)
        .join(file_name(lab.server.origin(), ID));
    let outside = TempDir::new();
    let target = outside.path().join("target");
    std::fs::rename(&path, &target).unwrap();
    let before = std::fs::read(&target).unwrap();
    let touched = std::fs::metadata(&target).unwrap().modified().unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();

    assert!(lab.get(&user(1), TOKEN).await.is_some());
    assert_eq!(lab.get(ID, TOKEN).await, Some(jpeg(ID, TOKEN)));
    assert_eq!(lab.server.count(), 3);
    assert!(std::fs::symlink_metadata(&path).unwrap().is_file());
    assert_eq!(std::fs::read(&target).unwrap(), before);
    assert_eq!(
        std::fs::metadata(&target).unwrap().modified().unwrap(),
        touched
    );
}
