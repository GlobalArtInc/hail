mod support;

use std::sync::Arc;
use std::time::Duration;

use hail_client::engine::{EngineAccount, EngineSignal};
use hail_client::wire::{AccountStatusWire, Applied, Message, Mirror, Notice, WireState};
use hail_client::{Client, ErrorCode, LifecyclePhase, Subscription};
use hail_core::call_model::{AccountRef, EndReason, EngineCall, EngineCallState, EngineInput};
use hail_core::secrets::Backend;
use serde_json::{Value, json};

use support::server::{Discovery, EDGE_ID, LINE_ID, remember_issuer, store_with_token};
use support::timer::ManualTimer;
use support::{QUIET, Rig, TempDir, WAIT, manual_create, request};

const WINDOW: Duration = Duration::from_secs(25);

struct Woken {
    server: Discovery,
    _dir: TempDir,
    rig: Rig,
    timer: ManualTimer,
    client: Client,
    stream: Subscription,
    mirror: Mirror,
    notices: Vec<Notice>,
}

impl Woken {
    async fn launch(phase: LifecyclePhase, down: bool) -> Woken {
        let server = Discovery::start(None).await;
        server.set_edge_line(true);
        server.set_down(down);
        let dir = TempDir::new();
        remember_issuer(dir.path(), &server.issuer).await;
        let mut rig = Rig::new(
            dir.path(),
            store_with_token(&server.issuer),
            Backend::Memory,
        );
        let timer = ManualTimer::new();
        rig.config.provisioning.timer = Arc::new(timer.clone());
        rig.config.initial_phase = phase;
        let client = rig.start().await;
        let stream = client.subscribe().await.unwrap();
        let mut woken = Woken {
            server,
            _dir: dir,
            rig,
            timer,
            client,
            stream,
            mirror: Mirror::new(),
            notices: Vec::new(),
        };
        woken.wait(|state| state.session.reachable == !down).await;
        if !down {
            woken.lines_applied().await;
        }
        woken
    }

    async fn lines_applied(&self) {
        tokio::time::timeout(WAIT, async {
            while self.rig.port.registered.lock().unwrap().len() < 2 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the provisioned lines were not applied");
    }

    fn edge(&self) -> EngineAccount {
        self.rig
            .port
            .registered
            .lock()
            .unwrap()
            .iter()
            .find(|(_, aor)| aor.ends_with("@edge.example"))
            .map(|(account, _)| *account)
            .expect("the edge line is not in the engine")
    }

    async fn run(&self, cmd: &str, args: Value) -> Result<Value, ErrorCode> {
        self.client
            .execute(request(json!({ "cmd": cmd, "args": args })))
            .await
    }

    async fn wake(&self, wake_id: &str) -> Result<Value, ErrorCode> {
        self.run(
            "push_wake",
            json!({ "accountId": EDGE_ID, "wakeId": wake_id }),
        )
        .await
    }

    fn take(&mut self, message: Message) {
        if let Message::Notice { notice, .. } = &message {
            self.notices.push(notice.clone());
        }
        assert_eq!(self.mirror.apply(message), Applied::Updated);
    }

    async fn wait(&mut self, done: impl Fn(&WireState) -> bool) -> WireState {
        tokio::time::timeout(WAIT, async {
            loop {
                if let Some(state) = self.mirror.state()
                    && done(state)
                {
                    return state.clone();
                }
                let message = self.stream.recv().await.expect("the stream ended");
                self.take(message);
            }
        })
        .await
        .expect("the state did not reach the expected shape")
    }

    async fn settle(&mut self) {
        while let Ok(Some(message)) = tokio::time::timeout(QUIET, self.stream.recv()).await {
            self.take(message);
        }
    }

    async fn expired(&mut self) -> Notice {
        tokio::time::timeout(WAIT, async {
            while self.notices.is_empty() {
                let message = self.stream.recv().await.expect("the stream ended");
                self.take(message);
            }
            self.notices.remove(0)
        })
        .await
        .expect("no notice arrived")
    }

    fn switches(&self) -> Vec<(EngineAccount, bool)> {
        self.rig.port.switches.lock().unwrap().clone()
    }

    fn signal(&self, input: EngineInput) {
        self.rig.port.signal(EngineSignal::Call(input));
    }

    fn ring(&self, engine: u64) {
        self.signal(EngineInput::IncomingCall {
            call: EngineCall::new(engine),
            account: AccountRef::new(self.edge().0),
            peer: "sip:201@pbx.example".to_owned(),
            display_name: None,
        });
    }

    fn hang_up(&self, engine: u64) {
        self.signal(EngineInput::CallState {
            call: EngineCall::new(engine),
            state: EngineCallState::Terminated {
                reason: EndReason::RemoteHangup,
                sip_status: None,
            },
        });
    }

    async fn switched(&self, count: usize) {
        tokio::time::timeout(WAIT, async {
            while self.switches().len() < count {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the line was not switched");
    }
}

fn status(state: &WireState, id: &str) -> Option<AccountStatusWire> {
    state
        .accounts
        .iter()
        .find(|account| account.id == id)
        .map(|account| account.status)
}

fn only_edge_registered(state: &WireState) -> bool {
    status(state, EDGE_ID) == Some(AccountStatusWire::Registered)
        && status(state, LINE_ID) == Some(AccountStatusWire::Registering)
}

fn none_registered(state: &WireState) -> bool {
    state.accounts.len() == 2
        && state
            .accounts
            .iter()
            .all(|account| account.status != AccountStatusWire::Registered)
}

fn expired(wake_id: &str) -> Notice {
    Notice::WakeExpired {
        account_id: EDGE_ID.to_owned(),
        wake_id: wake_id.to_owned(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_background_launch_registers_only_the_woken_edge_line_until_its_window_ends() {
    let mut woken = Woken::launch(LifecyclePhase::Background, false).await;
    woken.settle().await;
    assert!(none_registered(woken.mirror.state().unwrap()));
    assert_eq!(woken.rig.port.lifecycle(), ["pause"]);
    assert!(woken.switches().is_empty());
    assert_eq!(woken.wake("w-1").await, Ok(json!(null)));
    woken.wait(only_edge_registered).await;
    let edge = woken.edge();
    assert_eq!(woken.switches(), [(edge, true)]);
    woken.timer.advance(WINDOW);
    assert_eq!(woken.expired().await, expired("w-1"));
    woken.wait(none_registered).await;
    assert_eq!(woken.switches(), [(edge, true), (edge, false)]);
    woken.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wake_that_names_no_edge_line_or_carries_a_malformed_id_is_refused() {
    let mut woken = Woken::launch(LifecyclePhase::Background, false).await;
    for (account, wake, refused) in [
        (LINE_ID, "w-1", ErrorCode::InvalidArgument),
        ("no-such-line", "w-2", ErrorCode::NotFound),
        (EDGE_ID, "", ErrorCode::InvalidArgument),
        (EDGE_ID, "w\u{7}3", ErrorCode::InvalidArgument),
    ] {
        let outcome = woken
            .run("push_wake", json!({ "accountId": account, "wakeId": wake }))
            .await;
        assert_eq!(outcome, Err(refused), "{account} {wake:?}");
    }
    woken.timer.advance(WINDOW);
    woken.settle().await;
    assert!(woken.switches().is_empty());
    assert!(woken.notices.is_empty());
    assert!(none_registered(woken.mirror.state().unwrap()));
    let created = woken.client.execute(manual_create("manual-pass-31")).await;
    let manual = created.unwrap()["id"].as_str().unwrap().to_owned();
    assert_eq!(
        woken
            .run("push_wake", json!({ "accountId": manual, "wakeId": "w-5" }))
            .await,
        Err(ErrorCode::InvalidArgument)
    );
    woken.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_end_of_a_woken_call_in_the_background_releases_the_line_without_an_expiry() {
    let mut woken = Woken::launch(LifecyclePhase::Background, false).await;
    woken.wake("w-1").await.unwrap();
    woken.wait(only_edge_registered).await;
    let edge = woken.edge();
    woken.ring(500);
    woken.wait(|state| state.calls.len() == 1).await;
    woken.timer.advance(WINDOW);
    woken.settle().await;
    assert_eq!(woken.switches(), [(edge, true)]);
    assert!(only_edge_registered(woken.mirror.state().unwrap()));
    woken.hang_up(500);
    woken
        .wait(|state| state.calls.is_empty() && none_registered(state))
        .await;
    assert_eq!(woken.rig.port.lifecycle(), ["pause", "pause"]);
    woken.settle().await;
    assert!(woken.notices.is_empty(), "{:?}", woken.notices);
    woken.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_foreground_during_a_wake_registers_every_line_and_closes_the_window() {
    let mut woken = Woken::launch(LifecyclePhase::Background, false).await;
    woken.wake("w-1").await.unwrap();
    woken.wait(only_edge_registered).await;
    assert_eq!(
        woken
            .run("app_lifecycle", json!({ "phase": "foreground" }))
            .await,
        Ok(json!(null))
    );
    woken
        .wait(|state| {
            state.accounts.len() == 2
                && state
                    .accounts
                    .iter()
                    .all(|account| account.status == AccountStatusWire::Registered)
        })
        .await;
    woken.timer.advance(WINDOW);
    woken.settle().await;
    assert!(woken.notices.is_empty(), "{:?}", woken.notices);
    assert_eq!(woken.switches(), [(woken.edge(), true)]);
    assert_eq!(woken.rig.port.lifecycle(), ["pause", "resume"]);
    woken.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repeated_wake_is_ignored_and_a_new_one_extends_the_window_once_a_second() {
    let mut woken = Woken::launch(LifecyclePhase::Background, false).await;
    woken.wake("w-1").await.unwrap();
    woken.wait(only_edge_registered).await;
    woken.timer.advance(Duration::from_secs(20));
    assert_eq!(woken.wake("w-1").await, Ok(json!(null)));
    assert_eq!(woken.wake("w-2").await, Ok(json!(null)));
    assert_eq!(woken.wake("w-3").await, Err(ErrorCode::Busy));
    woken.timer.advance(Duration::from_secs(5));
    woken.settle().await;
    assert!(woken.notices.is_empty(), "{:?}", woken.notices);
    assert!(only_edge_registered(woken.mirror.state().unwrap()));
    woken.timer.advance(Duration::from_secs(20));
    assert_eq!(woken.expired().await, expired("w-2"));
    woken.wait(none_registered).await;
    let edge = woken.edge();
    assert_eq!(woken.switches(), [(edge, true), (edge, false)]);
    woken.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wake_before_the_session_is_restored_registers_its_line_after_the_restore() {
    let mut woken = Woken::launch(LifecyclePhase::Background, true).await;
    assert_eq!(woken.wake("w-1").await, Ok(json!(null)));
    woken.server.set_down(false);
    assert_eq!(
        woken.run("accounts_retry", json!(null)).await,
        Ok(json!(null))
    );
    woken.lines_applied().await;
    woken.wait(only_edge_registered).await;
    assert_eq!(woken.switches(), [(woken.edge(), true)]);
    assert_eq!(woken.rig.port.lifecycle(), ["pause"]);
    woken.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_wake_during_an_earlier_woken_call_outlives_that_call() {
    let mut woken = Woken::launch(LifecyclePhase::Background, false).await;
    woken.wake("w-1").await.unwrap();
    woken.wait(only_edge_registered).await;
    let edge = woken.edge();
    woken.ring(500);
    woken.wait(|state| state.calls.len() == 1).await;
    woken.timer.advance(Duration::from_secs(2));
    assert_eq!(woken.wake("w-2").await, Ok(json!(null)));
    woken.hang_up(500);
    woken.switched(2).await;
    woken.settle().await;
    let state = woken.mirror.state().unwrap();
    assert!(state.calls.is_empty() && only_edge_registered(state));
    assert_eq!(woken.rig.port.lifecycle(), ["pause", "pause"]);
    assert!(woken.notices.is_empty(), "{:?}", woken.notices);
    woken.timer.advance(WINDOW);
    assert_eq!(woken.expired().await, expired("w-2"));
    woken.wait(none_registered).await;
    assert_eq!(
        woken.switches(),
        [(edge, true), (edge, true), (edge, false)]
    );
    woken.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_woken_line_that_leaves_the_profile_closes_its_window_without_a_notice() {
    let mut woken = Woken::launch(LifecyclePhase::Background, false).await;
    woken.wake("w-1").await.unwrap();
    woken.wait(only_edge_registered).await;
    woken.server.set_edge_line(false);
    assert_eq!(
        woken.run("accounts_retry", json!(null)).await,
        Ok(json!(null))
    );
    woken.wait(|state| status(state, EDGE_ID).is_none()).await;
    woken.timer.advance(WINDOW);
    woken.settle().await;
    assert!(woken.notices.is_empty(), "{:?}", woken.notices);
    woken.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn at_most_four_wakes_wait_for_a_session_that_is_not_restored() {
    let woken = Woken::launch(LifecyclePhase::Background, true).await;
    let wake = |index: usize| {
        woken.run(
            "push_wake",
            json!({ "accountId": format!("edge-{index}"), "wakeId": format!("w-{index}") }),
        )
    };
    for index in 0..4 {
        assert_eq!(wake(index).await, Ok(json!(null)), "{index}");
    }
    assert_eq!(wake(4).await, Err(ErrorCode::Busy));
    woken.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_sixteen_wake_ids_are_remembered_and_a_foreground_window_ends_at_25_seconds() {
    let mut woken = Woken::launch(LifecyclePhase::Foreground, false).await;
    for index in 0..=16 {
        if index > 0 {
            woken.timer.advance(Duration::from_secs(1));
        }
        assert_eq!(woken.wake(&format!("w-{index}")).await, Ok(json!(null)));
    }
    assert_eq!(woken.wake("w-1").await, Ok(json!(null)));
    assert_eq!(woken.wake("w-0").await, Err(ErrorCode::Busy));
    woken.timer.advance(Duration::from_secs(1));
    assert_eq!(woken.wake("w-0").await, Ok(json!(null)));
    woken.timer.advance(WINDOW - Duration::from_secs(1));
    woken.settle().await;
    assert!(woken.notices.is_empty(), "{:?}", woken.notices);
    woken.timer.advance(Duration::from_secs(1));
    assert_eq!(woken.expired().await, expired("w-0"));
    assert!(woken.switches().is_empty());
    woken.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_woken_line_that_stops_being_an_edge_line_is_released_at_once() {
    let mut woken = Woken::launch(LifecyclePhase::Background, false).await;
    woken.wake("w-1").await.unwrap();
    woken.wait(only_edge_registered).await;
    let edge = woken.edge();
    woken.server.set_edge_line_static(true);
    assert_eq!(
        woken.run("accounts_retry", json!(null)).await,
        Ok(json!(null))
    );
    woken.switched(2).await;
    assert_eq!(woken.switches(), [(edge, true), (edge, false)]);
    woken.timer.advance(WINDOW);
    woken.settle().await;
    assert!(woken.notices.is_empty(), "{:?}", woken.notices);
    woken.client.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_woken_line_that_stops_being_an_edge_line_during_a_call_is_released_when_the_call_ends() {
    let mut woken = Woken::launch(LifecyclePhase::Background, false).await;
    woken.wake("w-1").await.unwrap();
    woken.wait(only_edge_registered).await;
    let edge = woken.edge();
    woken.ring(500);
    woken.wait(|state| state.calls.len() == 1).await;
    woken.server.set_edge_line_static(true);
    assert_eq!(
        woken.run("accounts_retry", json!(null)).await,
        Ok(json!(null))
    );
    woken.settle().await;
    assert_eq!(woken.switches(), [(edge, true)]);
    woken.hang_up(500);
    woken
        .wait(|state| state.calls.is_empty() && none_registered(state))
        .await;
    assert_eq!(woken.switches(), [(edge, true)]);
    assert_eq!(woken.rig.port.lifecycle(), ["pause", "pause"]);
    woken.timer.advance(WINDOW);
    woken.settle().await;
    assert!(woken.notices.is_empty(), "{:?}", woken.notices);
    woken.client.shutdown().await;
}
