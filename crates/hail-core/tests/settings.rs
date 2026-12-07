mod common;

use common::{TempDir, next};
use hail_core::{Core, CoreConfig, CoreError, CoreEvent, SettingValue};

#[tokio::test]
async fn write_emits_an_event_and_value_survives_a_restart() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let mut events = core.subscribe().unwrap();
    assert_eq!(next(&mut events).await, Some(CoreEvent::Started));
    let settings = core.settings();

    settings.set("ui.theme", "dark").await.unwrap();
    assert_eq!(
        next(&mut events).await,
        Some(CoreEvent::SettingsChanged {
            key: "ui.theme".to_owned()
        })
    );
    settings.set("audio.volume", 0.75).await.unwrap();
    settings.set("sip.port", 5061i64).await.unwrap();
    settings.set("ui.autostart", true).await.unwrap();
    core.shutdown().await.unwrap();

    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let settings = core.settings();
    assert_eq!(
        settings.get_text("ui.theme").await.unwrap().as_deref(),
        Some("dark")
    );
    assert_eq!(
        settings.get_float("audio.volume").await.unwrap(),
        Some(0.75)
    );
    assert_eq!(settings.get_int("sip.port").await.unwrap(), Some(5061));
    assert_eq!(settings.get_bool("ui.autostart").await.unwrap(), Some(true));
    assert_eq!(settings.get("missing").await.unwrap(), None);
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn overwrite_may_change_the_type_and_typed_getter_reports_a_mismatch() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let settings = core.settings();

    settings.set("limit", "ten").await.unwrap();
    settings.set("limit", 10i64).await.unwrap();
    assert_eq!(
        settings.get("limit").await.unwrap(),
        Some(SettingValue::Int(10))
    );
    assert!(matches!(
        settings.get_text("limit").await,
        Err(CoreError::SettingTypeMismatch { .. })
    ));
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn remove_deletes_a_key_and_announces_only_a_real_removal() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let mut events = core.subscribe().unwrap();
    assert_eq!(next(&mut events).await, Some(CoreEvent::Started));
    let settings = core.settings();

    settings
        .set("session.issuer", "https://hail.example")
        .await
        .unwrap();
    settings.remove("absent.key").await.unwrap();
    settings.remove("session.issuer").await.unwrap();
    let changed = |key: &str| CoreEvent::SettingsChanged {
        key: key.to_owned(),
    };
    assert_eq!(next(&mut events).await, Some(changed("session.issuer")));
    assert_eq!(next(&mut events).await, Some(changed("session.issuer")));
    assert_eq!(settings.get("session.issuer").await.unwrap(), None);
    assert!(matches!(
        settings.remove("has space").await,
        Err(CoreError::InvalidSettingKey)
    ));
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn invalid_keys_and_non_finite_numbers_are_rejected() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let settings = core.settings();

    for key in ["", "has space", "semi;colon", &"k".repeat(129)] {
        assert!(matches!(
            settings.set(key, 1i64).await,
            Err(CoreError::InvalidSettingKey)
        ));
        assert!(matches!(
            settings.get(key).await,
            Err(CoreError::InvalidSettingKey)
        ));
    }
    assert!(matches!(
        settings.set("ratio", f64::NAN).await,
        Err(CoreError::NonFiniteSetting)
    ));
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn settings_handle_fails_cleanly_after_shutdown() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let settings = core.settings();
    core.shutdown().await.unwrap();
    assert!(settings.set("late", 1i64).await.is_err());
}

#[tokio::test]
async fn write_and_event_survive_a_cancelled_set_future() {
    let dir = TempDir::new();
    let core = Core::start(CoreConfig::new(dir.path())).unwrap();
    let mut events = core.subscribe().unwrap();
    assert_eq!(next(&mut events).await, Some(CoreEvent::Started));
    let settings = core.settings();

    let mut write = Box::pin(settings.set("cancelled.write", true));
    std::future::poll_fn(|cx| {
        let _ = write.as_mut().poll(cx);
        std::task::Poll::Ready(())
    })
    .await;
    drop(write);

    assert_eq!(
        next(&mut events).await,
        Some(CoreEvent::SettingsChanged {
            key: "cancelled.write".to_owned()
        })
    );
    assert_eq!(
        settings.get_bool("cancelled.write").await.unwrap(),
        Some(true)
    );
    core.shutdown().await.unwrap();
}
