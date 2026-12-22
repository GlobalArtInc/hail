mod common;
mod profile_support;
mod tokens_support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use hail_server::config::DiscoveryConfig;
use hail_server::profile::{self, ProfileSettings};
use hail_server::store::avatars::Sources;
use hail_server::store::policies::PolicyScope;
use profile_support::*;
use serde_json::json;
use tokens_support::{Harness, ISSUER};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt};
use uuid::Uuid;

struct Statements(Arc<AtomicUsize>);

impl<S: tracing::Subscriber> Layer<S> for Statements {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        if event.metadata().target() == "sqlx::query" {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
}

fn settings() -> ProfileSettings {
    ProfileSettings::from_discovery(&DiscoveryConfig::new(ISSUER.parse().unwrap()))
}

async fn statements_for_profile(h: &Harness, user: Uuid) -> usize {
    let count = Arc::new(AtomicUsize::new(0));
    let subscriber = tracing_subscriber::registry().with(Statements(count.clone()));
    let _guard = tracing::subscriber::set_default(subscriber);
    let inputs = profile::load(&h.pool, &h.scope, user, Sources::Uploads)
        .await
        .unwrap()
        .unwrap();
    profile::assemble(&settings(), &inputs);
    count.load(Ordering::SeqCst)
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_number_of_statements_does_not_grow_with_accounts() {
    let h = Harness::new(4).await;
    let ada = h.user("ada@own.test").await;
    let team = group(&h, "team", &[ada]).await;
    policy(
        &h,
        PolicyScope::Group(team),
        json!({"recording": "off"}),
        &[],
    )
    .await;
    let pbx = server(&h, "pbx.example").await;
    for index in 0..3 {
        let id = account(&h, pbx, &format!("sip:{index}@pbx.example")).await;
        assign_group(&h, id, team, index).await;
    }
    let small = statements_for_profile(&h, ada).await;
    assert!(small > 0, "no statements were observed");
    for index in 3..100 {
        let id = account(&h, pbx, &format!("sip:{index}@pbx.example")).await;
        if index % 2 == 0 {
            assign_user(&h, id, ada, index).await;
        } else {
            assign_group(&h, id, team, index).await;
        }
    }
    let large = statements_for_profile(&h, ada).await;
    assert_eq!(small, large);
    assert!(large <= 8, "{large} statements");
    let access = h.sign_in(ada, None).await.access;
    assert_eq!(parse(&get(&h, &access).await).accounts.len(), 100);
    h.finish().await;
}
