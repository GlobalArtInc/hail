mod support;

use std::sync::Arc;
use std::time::Duration;

use hail_client::wire::Mirror;
use hail_client::{Client, ErrorCode};
use hail_core::secrets::Backend;
use serde_json::{Value, json};

use support::server::{Discovery, LINE_ID, remember_issuer, store_with_token};
use support::timer::ManualTimer;
use support::{QUIET, Rig, TempDir, WAIT, request, until};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const OTHER_TOKEN: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
const KEY: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";

struct Device {
    server: Discovery,
    _dir: TempDir,
    _rig: Rig,
    timer: ManualTimer,
    client: Client,
}

impl Device {
    async fn start(listed: bool, push: bool) -> Device {
        let server = Discovery::start(None).await;
        server.set_push(push);
        let dir = TempDir::new();
        remember_issuer(dir.path(), &server.issuer).await;
        let mut rig = Rig::new(
            dir.path(),
            store_with_token(&server.issuer),
            Backend::Memory,
        );
        let timer = ManualTimer::new();
        rig.config.provisioning.timer = Arc::new(timer.clone());
        if listed {
            rig.config.direct_push_issuers = vec![server.issuer.clone()];
        }
        let client = rig.start().await;
        let mut stream = client.subscribe().await.unwrap();
        let mut mirror = Mirror::new();
        until(&mut stream, &mut mirror, |state| {
            state.accounts.iter().any(|account| account.id == LINE_ID)
        })
        .await;
        Device {
            server,
            _dir: dir,
            _rig: rig,
            timer,
            client,
        }
    }

    async fn register(&self, token: &str) -> Result<Value, ErrorCode> {
        let args = json!({
            "token": token, "environment": "sandbox", "hpkePublicKey": KEY,
            "model": "iPhone16,2", "osVersion": "18.2"
        });
        self.client
            .execute(request(json!({ "cmd": "push_register", "args": args })))
            .await
    }

    async fn refresh(&self) {
        let retry = request(json!({ "cmd": "accounts_retry" }));
        assert_eq!(self.client.execute(retry).await, Ok(json!(null)));
    }

    async fn puts(&self, count: usize) -> Vec<Value> {
        tokio::time::timeout(WAIT, async {
            while self.server.device_puts().len() < count {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the device update did not arrive");
        tokio::time::sleep(QUIET).await;
        let puts = self.server.device_puts();
        assert_eq!(puts.len(), count, "{puts:#?}");
        puts
    }

    async fn armed(&self, after: Duration) {
        tokio::time::timeout(WAIT, async {
            while !self.timer.armed(after) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("no retry was scheduled");
    }
}

fn update(token: &str) -> Value {
    json!({
        "model": "iPhone16,2",
        "os_version": "18.2",
        "push": {
            "handle": format!("apns:sandbox:{token}"),
            "hpke_public_key": KEY,
            "hpke_suite": "x25519-sha256-chacha20poly1305"
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn one_update_goes_out_per_distinct_value_with_the_device_fields_and_the_push_handle() {
    let device = Device::start(true, true).await;
    assert_eq!(device.register(TOKEN).await, Ok(json!(null)));
    assert_eq!(device.puts(1).await, [update(TOKEN)]);
    assert_eq!(device.register(TOKEN).await, Ok(json!(null)));
    device.puts(1).await;
    assert_eq!(device.register(OTHER_TOKEN).await, Ok(json!(null)));
    assert_eq!(device.puts(2).await[1], update(OTHER_TOKEN));
    device.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_update_goes_to_an_issuer_off_the_list() {
    let device = Device::start(false, true).await;
    assert_eq!(device.register(TOKEN).await, Ok(json!(null)));
    device.puts(0).await;
    device.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_update_waits_for_push_to_be_enabled_in_the_profile() {
    let device = Device::start(true, false).await;
    assert_eq!(device.register(OTHER_TOKEN).await, Ok(json!(null)));
    device.puts(0).await;
    device.server.set_push(true);
    device.refresh().await;
    assert_eq!(device.puts(1).await, [update(OTHER_TOKEN)]);
    device.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_malformed_token_is_never_kept_and_never_sent() {
    let device = Device::start(true, true).await;
    assert_eq!(
        device.register(&TOKEN.to_uppercase()).await,
        Err(ErrorCode::InvalidArgument)
    );
    device.puts(0).await;
    device.server.set_push(false);
    device.refresh().await;
    device.server.set_push(true);
    device.refresh().await;
    device.timer.advance(Duration::from_secs(1200));
    device.puts(0).await;
    device.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_update_is_not_tried_again_until_the_value_changes() {
    let device = Device::start(true, true).await;
    device.server.answer_device_puts(&[400]);
    device.register(TOKEN).await.unwrap();
    device.puts(1).await;
    device.timer.advance(Duration::from_secs(1200));
    device.register(TOKEN).await.unwrap();
    device.puts(1).await;
    device.register(OTHER_TOKEN).await.unwrap();
    assert_eq!(device.puts(2).await[1], update(OTHER_TOKEN));
    device.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_the_server_cannot_take_now_is_retried_on_the_schedule_until_it_lands() {
    let device = Device::start(true, true).await;
    device.server.answer_device_puts(&[503, 503, 503, 503]);
    device.register(TOKEN).await.unwrap();
    device.puts(1).await;
    device.armed(Duration::from_secs(5)).await;
    device.timer.advance(Duration::from_secs(4));
    device.puts(1).await;
    device.timer.advance(Duration::from_secs(1));
    device.puts(2).await;
    for (delay, count) in [(30, 3), (120, 4), (600, 5)] {
        device.armed(Duration::from_secs(delay)).await;
        device.timer.advance(Duration::from_secs(delay));
        device.puts(count).await;
    }
    device.timer.advance(Duration::from_secs(1200));
    let puts = device.puts(5).await;
    assert!(puts.iter().all(|put| *put == update(TOKEN)));
    device.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_refused_with_401_goes_out_again_once_after_one_token_refresh() {
    let device = Device::start(true, true).await;
    device.server.answer_device_puts(&[401]);
    let before = device.server.tokens();
    device.register(TOKEN).await.unwrap();
    assert_eq!(device.puts(2).await, [update(TOKEN), update(TOKEN)]);
    assert_eq!(device.server.tokens(), before + 1);
    device.timer.advance(Duration::from_secs(1200));
    device.puts(2).await;
    device.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retry_after_longer_than_the_next_step_holds_the_next_update_back() {
    let device = Device::start(true, true).await;
    device.server.answer_device_puts(&[503]);
    device.server.answer_device_put_later(503, 90);
    device.register(TOKEN).await.unwrap();
    device.puts(1).await;
    device.armed(Duration::from_secs(5)).await;
    device.timer.advance(Duration::from_secs(5));
    device.puts(2).await;
    device.armed(Duration::from_secs(90)).await;
    device.timer.advance(Duration::from_secs(89));
    device.puts(2).await;
    device.timer.advance(Duration::from_secs(1));
    device.puts(3).await;
    device.client.shutdown().await;
}
