mod common;
mod signin_support;
mod tokens_support;

use std::sync::atomic::Ordering;

use hail_proto::Secret;
use hail_server::passwords::{PolicyCheck, Reset};
use hail_server::store::audit::AuditActor;
use hail_server::store::{StoreError, user_passwords, users};
use serde_json::json;
use signin_support::gate::{gate, wait};
use signin_support::{
    Options, PASSWORD, SigninHarness, assert_oauth_error, assert_step, code_of, first_form,
    next_form,
};
use tokens_support::{DESKTOP_CLIENT, assert_invalid_grant, verifier};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_password_reset_during_the_hash_check_issues_no_code_and_keeps_the_lock_it_set() {
    let (gate, hook) = gate();
    let harness = SigninHarness::with(Options {
        hook: Some(hook),
        ..Options::default()
    })
    .await;
    let ada = harness.user("ada@example.com", Some(PASSWORD), false).await;
    for _ in 0..9 {
        let reply = harness.attempt("ada@example.com", "wrong guess").await;
        assert_step(&reply, "credentials", Some("invalid_credentials"));
    }
    let started = harness.start().await;
    let form = next_form(
        "hail-desktop",
        &started.session,
        &[("username", "ada@example.com"), ("password", PASSWORD)],
    );
    gate.armed.store(true, Ordering::SeqCst);
    let router = harness.router.clone();
    let pending = tokio::spawn(async move {
        tokens_support::send(
            &router,
            tokens_support::form_request("/oauth/challenge", &form, Some(DESKTOP_CLIENT)),
        )
        .await
    });
    wait(&gate, |gate| &gate.entered).await;
    harness
        .reset(Reset {
            user_id: ada,
            password: &Secret::new("a brand new secret"),
            must_change: false,
            policy: PolicyCheck::Skip,
            actor: AuditActor::System,
            end_sessions: true,
            context: None,
        })
        .await
        .unwrap();
    wait(&gate, |gate| &gate.release).await;
    let reply = pending.await.unwrap();
    assert_step(&reply, "credentials", Some("invalid_credentials"));
    assert_eq!(
        harness
            .count("select count(*) from authorization_code")
            .await,
        0
    );
    let reasons: Vec<String> = harness
        .audit("sign_in_failed")
        .await
        .iter()
        .map(|details| details["reason"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(reasons.last().unwrap(), "changed_during_check");
    let locks = harness.audit("sign_in_locked").await;
    assert_eq!(locks.len(), 1);
    assert_eq!(locks[0]["failures"], 10);
    let refused = harness
        .attempt("ada@example.com", "a brand new secret")
        .await;
    assert_step(&refused, "credentials", Some("invalid_credentials"));
    harness.clock.advance(time::Duration::seconds(61));
    harness
        .sign_in("ada@example.com", "a brand new secret")
        .await;
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn control_characters_and_oversized_fields_never_reach_the_database() {
    let harness = SigninHarness::new().await;
    harness.user("ada@example.com", Some(PASSWORD), false).await;
    let long_name = "a".repeat(10_000);
    let garbage = "\u{202e}\u{fffd}\u{feff}\u{1f600}\u{10ffff}@example.com";
    for username in [
        "ada%00@example.com",
        "ada%0D%0A@example.com",
        "%07",
        long_name.as_str(),
        garbage,
    ] {
        let started = harness.start().await;
        let form = format!(
            "{}&username={username}&password=wrong",
            next_form("hail-desktop", &started.session, &[])
        );
        let reply = harness.post(&form, Some(DESKTOP_CLIENT)).await;
        assert_step(&reply, "credentials", Some("invalid_credentials"));
    }
    let nul_key = harness.network_key("ada\0@example.com", None).await;
    assert_eq!(harness.failures(&nul_key).await.unwrap().count, 1);

    let pkce = first_form("hail-desktop", &verifier(), None);
    let refused = [
        pkce.replace("method=local", "method=lo%00cal"),
        pkce.replace("method=local", &format!("method={}", "l".repeat(1000))),
        format!("{pkce}&device_id=01%00"),
        pkce.replace("code_challenge=", "code_challenge=%00"),
    ];
    for form in refused {
        let reply = harness.post(&form, Some(DESKTOP_CLIENT)).await;
        assert_oauth_error(&reply, 400, "invalid_request");
    }
    let started = harness.start().await;
    let nul_password = format!(
        "{}&username=ada%40example.com&password=pass%00word",
        next_form("hail-desktop", &started.session, &[])
    );
    let reply = harness.post(&nul_password, Some(DESKTOP_CLIENT)).await;
    assert_oauth_error(&reply, 400, "invalid_request");
    let forged_session = format!(
        "client_id=hail-desktop&response_type=code&method=local&auth_session={}%00&username=x",
        "A".repeat(42)
    );
    let reply = harness.post(&forged_session, Some(DESKTOP_CLIENT)).await;
    assert_oauth_error(&reply, 400, "invalid_session");
    harness.sign_in("ada@example.com", PASSWORD).await;
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn emails_are_stored_normalised_and_still_sign_in() {
    let harness = SigninHarness::new().await;
    let full = harness
        .user(
            "\u{ff26}\u{ff35}\u{ff2c}\u{ff2c}@example.com",
            Some(PASSWORD),
            false,
        )
        .await;
    let trail = harness
        .user("trail@example.com ", Some(PASSWORD), false)
        .await;
    for (id, stored) in [(full, "full@example.com"), (trail, "trail@example.com")] {
        let user = users::find_by_id(&harness.pool, &harness.scope, id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(user.email, stored);
    }
    harness.sign_in("full@example.com", PASSWORD).await;
    harness.sign_in(" TRAIL@Example.com", PASSWORD).await;
    let duplicate = users::create(
        &harness.pool,
        &harness.scope,
        &users::NewUser {
            email: "Full@Example.COM".to_owned(),
            display_name: None,
            attributes: json!({}),
            must_change_password: false,
            dev_seeded: false,
        },
    )
    .await;
    assert!(matches!(duplicate, Err(StoreError::Conflict { .. })));
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn passwords_match_in_nfkc_form() {
    let harness = SigninHarness::new().await;
    harness
        .user(
            "ada@example.com",
            Some("caf\u{e9} cr\u{e8}me br\u{fb}l\u{e9}e"),
            true,
        )
        .await;
    let started = harness.start().await;
    let reply = harness
        .credentials(
            &started.session,
            "ada@example.com",
            "cafe\u{301} cre\u{300}me bru\u{302}le\u{301}e",
        )
        .await;
    assert_step(&reply, "change_password", None);
    let changed = harness
        .submit(
            &started.session,
            &[
                (
                    "new_password",
                    "\u{ff50}\u{ff41}\u{ff53}\u{ff53}\u{ff57}\u{ff4f}\u{ff52}\u{ff44}\u{3000}\u{ff4c}\u{ff4f}\u{ff4e}\u{ff47}\u{ff45}\u{ff52}",
                ),
                ("confirm_password", "password longer"),
            ],
        )
        .await;
    code_of(&changed);
    harness.sign_in("ada@example.com", "password longer").await;
    harness.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn set_and_reset_store_passwords_in_nfkc_form() {
    let harness = SigninHarness::new().await;
    let ada = harness
        .user(
            "ada@example.com",
            Some("\u{ff50}\u{ff41}\u{ff53}\u{ff53}\u{ff57}\u{ff4f}\u{ff52}\u{ff44}\u{3000}\u{ff4c}\u{ff4f}\u{ff4e}\u{ff47}\u{ff45}\u{ff52}"),
            false,
        )
        .await;
    harness.sign_in("ada@example.com", "password longer").await;
    harness
        .reset(Reset {
            user_id: ada,
            password: &Secret::new("cafe\u{301} cre\u{300}me bru\u{302}le\u{301}e"),
            must_change: false,
            policy: PolicyCheck::Skip,
            actor: AuditActor::System,
            end_sessions: true,
            context: None,
        })
        .await
        .unwrap();
    harness
        .sign_in("ada@example.com", "caf\u{e9} cr\u{e8}me br\u{fb}l\u{e9}e")
        .await;
    harness.finish().await;
}

async fn at_change_step(harness: &SigninHarness) -> signin_support::Started {
    let started = harness.start().await;
    let reply = harness
        .credentials(&started.session, "bob@example.com", PASSWORD)
        .await;
    assert_step(&reply, "change_password", None);
    started
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_forced_change_kills_unexchanged_codes_and_wins_only_once() {
    let harness = SigninHarness::new().await;
    let bob = harness.user("bob@example.com", Some(PASSWORD), true).await;
    let (old_code, old_verifier) = {
        let verifier = verifier();
        let code = harness
            .tokens
            .issue_code(&hail_server::tokens::CodeParams {
                client_id: hail_proto::auth::ClientId::Desktop,
                user_id: bob,
                code_challenge: hail_server::tokens::codes::s256_challenge(&verifier),
                device_id: None,
                redirect_uri: None,
            })
            .await
            .unwrap();
        (code, verifier)
    };
    let first = at_change_step(&harness).await;
    let second = at_change_step(&harness).await;
    let submit = |session: String, password: &'static str| {
        let router = harness.router.clone();
        let form = next_form(
            "hail-desktop",
            &session,
            &[("new_password", password), ("confirm_password", password)],
        );
        tokio::spawn(async move {
            tokens_support::send(
                &router,
                tokens_support::form_request("/oauth/challenge", &form, Some(DESKTOP_CLIENT)),
            )
            .await
        })
    };
    let one = submit(first.session.clone(), "first new secret");
    let two = submit(second.session.clone(), "second new secret");
    let replies = [(one.await.unwrap(), &first), (two.await.unwrap(), &second)];
    let codes = replies
        .iter()
        .filter(|(reply, _)| reply.body["status"] == "code")
        .count();
    assert_eq!(codes, 1);
    for (reply, started) in &replies {
        if reply.body["status"] == "code" {
            let exchanged = harness.exchange(&code_of(reply), &started.verifier).await;
            assert_eq!(
                exchanged.status,
                axum::http::StatusCode::OK,
                "{}",
                exchanged.summary()
            );
        } else {
            assert_oauth_error(reply, 400, "invalid_session");
        }
    }
    assert_eq!(harness.audit("password_changed").await.len(), 1);
    assert_invalid_grant(&harness.exchange(&old_code, &old_verifier).await);

    let record = user_passwords::find(&harness.pool, &harness.scope, bob)
        .await
        .unwrap()
        .unwrap();
    let won = user_passwords::change(
        &harness.pool,
        &harness.scope,
        bob,
        record.changed_at,
        "$argon2id$x",
    )
    .await
    .unwrap();
    assert!(won.is_some());
    let lost = user_passwords::change(
        &harness.pool,
        &harness.scope,
        bob,
        record.changed_at,
        "$argon2id$y",
    )
    .await
    .unwrap();
    assert!(lost.is_none());
    harness.finish().await;
}
