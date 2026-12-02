mod common;
mod credentials_support;
mod profile_support;
mod tokens_support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use credentials_support::{PASSWORD, api, delivered, fetch, line};
use profile_support::{account, assign_group, assign_user, group, server};
use tokens_support::Harness;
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

async fn statements(api: &Router, access: &str, id: Uuid) -> usize {
    let count = Arc::new(AtomicUsize::new(0));
    let subscriber = tracing_subscriber::registry().with(Statements(count.clone()));
    let _guard = tracing::subscriber::set_default(subscriber);
    delivered(&fetch(api, access, id).await);
    count.load(Ordering::SeqCst)
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn the_number_of_statements_does_not_grow_with_assignments() {
    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let bob = h.user("bob@own.test").await;
    let id = line(&h, "sip:14@pbx.example", Some(PASSWORD)).await;
    assign_user(&h, id, ada, 1).await;
    let pbx = server(&h, "pbx.example").await;
    let mut teams = Vec::new();
    for index in 0..10 {
        teams.push(group(&h, &format!("team-{index}"), &[bob]).await);
    }
    assign_group(&h, id, teams[9], 1).await;
    for index in 0..40 {
        let other = account(&h, pbx, &format!("sip:{index}@pbx.example")).await;
        assign_group(&h, other, teams[index % 10], index as i32).await;
    }
    let ada_access = h.sign_in(ada, None).await.access;
    let bob_access = h.sign_in(bob, None).await.access;
    for access in [&ada_access, &bob_access] {
        delivered(&fetch(&api, access, id).await);
    }
    let small = statements(&api, &ada_access, id).await;
    let large = statements(&api, &bob_access, id).await;
    assert!(small > 0, "no statements were observed");
    assert_eq!(small, large);
    assert!(large <= 6, "{large} statements");
    drop(api);
    h.finish().await;
}
