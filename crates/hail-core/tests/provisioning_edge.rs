mod common;
mod provisioning_support;

use hail_core::provisioning::LineState;
use provisioning_support::{Lab, account, lock, profile};
use serde_json::{Value, json};

const EDGE: &str = "edge-line-5b02e7";
const FIXED: &str = "pbx-fixed-90c4d1";

fn edge_account(id: &str) -> Value {
    let mut edge = account(id, "pbx.example");
    edge["credential_mode"] = json!("edge");
    edge["edge"] = json!({ "uri": "sips:edge.example" });
    edge["requires"] = json!(["edge"]);
    edge
}

fn answer_in(lab: &Lab, edge: &'static str, fixed: &'static str) {
    let mut modes = lock(&lab.server.fake.modes);
    modes.insert("edge".to_owned(), edge);
    modes.insert("fixed".to_owned(), fixed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn credentials_count_only_in_the_credential_mode_of_their_account() {
    let lab = Lab::start_with(
        profile(vec![edge_account("edge"), account("fixed", "pbx.example")]),
        &[("edge", EDGE), ("fixed", FIXED)],
        |server| {
            let mut modes = lock(&server.fake.modes);
            modes.insert("edge".to_owned(), "static");
            modes.insert("fixed".to_owned(), "edge");
        },
    )
    .await;
    lab.settled("both lines without credentials", |snapshot| {
        snapshot
            .accounts
            .iter()
            .filter(|account| account.state == LineState::NoCredentials)
            .count()
            == 2
    })
    .await;
    assert!(lab.engine.keys().is_empty());
    assert_eq!(lab.password("edge"), None);
    assert_eq!(lab.password("fixed"), None);

    answer_in(&lab, "edge", "static");
    lab.provisioning().sync_now().await.unwrap();
    lab.active(&["edge", "fixed"]).await;
    assert_eq!(lab.engine.password("edge").as_deref(), Some(EDGE));
    assert_eq!(lab.password("edge").as_deref(), Some(EDGE));
    assert_eq!(lab.password("fixed").as_deref(), Some(FIXED));
    assert!(!format!("{:?}", lab.snapshot()).contains(EDGE));
}
