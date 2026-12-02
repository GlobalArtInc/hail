mod common;

use common::TempDir;
use hail_core::{Core, CoreConfig, CoreEvent};

fn changed(key: &str) -> CoreEvent {
    CoreEvent::SettingsChanged {
        key: key.to_owned(),
    }
}

#[tokio::test]
async fn subscribers_receive_events_in_send_order() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let settings = core.settings();
    let mut first = core.subscribe().unwrap();
    let mut second = core.subscribe().unwrap();

    for index in 0..5 {
        settings
            .set(&format!("key.{index}"), index as i64)
            .await
            .unwrap();
    }

    for subscription in [&mut first, &mut second] {
        assert_eq!(subscription.recv().await, Some(CoreEvent::Started));
        for index in 0..5 {
            assert_eq!(
                subscription.recv().await,
                Some(changed(&format!("key.{index}")))
            );
        }
    }
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn slow_subscriber_is_told_about_skipped_events_and_does_not_block_others() {
    let dir = TempDir::new();
    let mut config = CoreConfig::new(dir.path());
    config.event_buffer = 4;
    let core = Core::start(config).unwrap();
    let settings = core.settings();
    let mut fast = core.subscribe().unwrap();
    let mut slow = core.subscribe().unwrap();
    assert_eq!(fast.recv().await, Some(CoreEvent::Started));

    for index in 0..10 {
        let key = format!("key.{index}");
        settings.set(&key, true).await.unwrap();
        assert_eq!(fast.recv().await, Some(changed(&key)));
    }

    assert_eq!(slow.recv().await, Some(CoreEvent::Started));
    assert_eq!(
        slow.recv().await,
        Some(CoreEvent::EventsSkipped { count: 6 })
    );
    for index in 6..10 {
        assert_eq!(slow.recv().await, Some(changed(&format!("key.{index}"))));
    }
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn subscription_ends_after_shutdown() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let mut subscription = core.subscribe().unwrap();
    assert_eq!(subscription.recv().await, Some(CoreEvent::Started));
    core.shutdown().await.unwrap();
    assert_eq!(subscription.recv().await, None);
}
