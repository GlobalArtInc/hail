mod common;
mod directory_support;
mod isolation_support;
mod profile_support;
mod tokens_support;

use std::collections::BTreeSet;

use directory_support::{disable, encoded, line, names, page, person, search};
use hail_server::store::admin_roles::{self, AdminRole};
use isolation_support::foreign_organisation;
use profile_support::{account, assign_group, group, server};
use serde_json::json;
use tokens_support::Harness;
use uuid::Uuid;

struct Staff {
    priya: Uuid,
    hana: Uuid,
    pavel: Uuid,
}

async fn staff(h: &Harness) -> Staff {
    let sales = json!({"department": "Sales"});
    let priya = person(h, "priya.nair@own.test", Some("Priya Nair"), sales.clone()).await;
    line(h, priya, "sip:2002@pbx.own.test", 0).await;
    line(h, priya, "SIPS:2010@pbx.own.test", 1).await;
    line(h, priya, "tel:+15550139", 2).await;
    let hana = person(h, "hana@own.test", Some("Hana Kobayashi"), sales).await;
    line(h, hana, "sip:2014@pbx.own.test", 0).await;
    let olga = json!({"department": "Финансы"});
    let olga = person(h, "olga@own.test", Some("Ольга Смирнова"), olga).await;
    line(h, olga, "sip:4410@pbx.own.test", 0).await;
    person(h, "ann@own.test", Some("Ann_Lee"), json!({"department": 7})).await;
    person(h, "zed@own.test", None, json!({})).await;
    let pavel = person(h, "pavel@own.test", Some("Pavel Petrov"), json!({})).await;
    line(h, pavel, "sip:2003@pbx.own.test", 0).await;
    disable(h, pavel).await;
    let pbx = server(h, "pbx.own.test").await;
    let shared = account(h, pbx, "sip:2000@pbx.own.test").await;
    let team = group(h, "Sales", &[priya, hana]).await;
    assign_group(h, shared, team, 0).await;
    Staff { priya, hana, pavel }
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn names_extensions_and_departments_match_by_prefix_in_any_case() {
    let h = Harness::new(4).await;
    let s = staff(&h).await;
    let access = h.sign_in(s.priya, None).await.access;
    assert_eq!(names(&h, &access, "Pr").await, ["Priya Nair"]);
    assert_eq!(names(&h, &access, "nAiR").await, ["Priya Nair"]);
    assert_eq!(names(&h, &access, "PRIYA N").await, ["Priya Nair"]);
    assert_eq!(names(&h, &access, "ha").await, ["Hana Kobayashi"]);
    assert_eq!(
        names(&h, &access, "sales").await,
        ["Hana Kobayashi", "Priya Nair"]
    );
    assert_eq!(
        names(&h, &access, "20").await,
        ["Hana Kobayashi", "Priya Nair"]
    );
    assert_eq!(names(&h, &access, "2010").await, ["Priya Nair"]);
    assert_eq!(names(&h, &access, "ze").await, ["zed@own.test"]);
    for nothing in ["ai", "01", "2000", "+1555", "pbx", "auth"] {
        assert!(names(&h, &access, nothing).await.is_empty(), "{nothing}");
    }
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn three_characters_or_more_also_find_names_with_a_typo() {
    let h = Harness::new(4).await;
    let s = staff(&h).await;
    let access = h.sign_in(s.priya, None).await.access;
    assert_eq!(names(&h, &access, "kobayasi").await, ["Hana Kobayashi"]);
    assert_eq!(names(&h, &access, "Kobayahi").await, ["Hana Kobayashi"]);
    assert_eq!(names(&h, &access, "obayashi").await, ["Hana Kobayashi"]);
    assert_eq!(names(&h, &access, "Смирновва").await, ["Ольга Смирнова"]);
    assert_eq!(names(&h, &access, "ОЛЬ").await, ["Ольга Смирнова"]);
    assert_eq!(names(&h, &access, "финансы").await, ["Ольга Смирнова"]);
    assert_eq!(names(&h, &access, "nair.priya").await, ["Priya Nair"]);
    assert!(names(&h, &access, "xyzzy").await.is_empty());
    person(&h, "ren@own.test", Some("Ren Kobayasi"), json!({})).await;
    assert_eq!(
        names(&h, &access, "kobayasi").await,
        ["Ren Kobayasi", "Hana Kobayashi"]
    );
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn like_and_trigram_metacharacters_are_plain_text() {
    let h = Harness::new(4).await;
    let s = staff(&h).await;
    let access = h.sign_in(s.priya, None).await.access;
    for text in [
        "%",
        "_",
        "\\",
        "%%",
        "__",
        "%%%",
        "a%",
        "%a",
        "a_n",
        ".*",
        "' or ''='",
    ] {
        assert!(names(&h, &access, text).await.is_empty(), "{text}");
    }
    assert_eq!(names(&h, &access, "ann_").await, ["Ann_Lee"]);
    assert_eq!(names(&h, &access, "ann_lee").await, ["Ann_Lee"]);
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_empty_query_lists_everyone_active_by_name() {
    let h = Harness::new(4).await;
    let s = staff(&h).await;
    let access = h.sign_in(s.hana, None).await.access;
    let everyone = vec![
        "Ann_Lee",
        "Hana Kobayashi",
        "Priya Nair",
        "zed@own.test",
        "Ольга Смирнова",
    ];
    for query in ["", "q=", "q=%20%20", "limit=50"] {
        let entries = page(&search(&h, &access, query).await).entries;
        let shown: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(shown, everyone, "{query}");
    }
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn disabled_people_never_appear() {
    let h = Harness::new(4).await;
    let s = staff(&h).await;
    let access = h.sign_in(s.priya, None).await.access;
    for text in ["pavel", "pa", "petrov", "pavl petrov", "2003"] {
        assert!(names(&h, &access, text).await.is_empty(), "{text}");
    }
    for query in ["q=pavel%40own.test&limit=50", "q=200", "limit=50"] {
        let entries = page(&search(&h, &access, query).await).entries;
        assert!(!entries.is_empty(), "{query}");
        assert!(
            entries.iter().all(|e| e.id != s.pavel.to_string()),
            "{query}"
        );
    }
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn entries_carry_only_the_contract_fields() {
    let h = Harness::new(4).await;
    let s = staff(&h).await;
    admin_roles::grant(&h.pool, &h.scope, s.priya, AdminRole::Admin)
        .await
        .unwrap();
    let access = h.sign_in(s.hana, None).await.access;
    let reply = search(&h, &access, "q=priya").await;
    let entries = page(&reply).entries;
    assert_eq!(entries.len(), 1);
    let priya = &entries[0];
    assert_eq!(priya.id, s.priya.to_string());
    assert_eq!(priya.email.as_deref(), Some("priya.nair@own.test"));
    assert_eq!(priya.department.as_deref(), Some("Sales"));
    assert_eq!(priya.extensions, ["2002", "2010"]);
    let object = reply.body["entries"][0].as_object().unwrap();
    let keys: BTreeSet<&str> = object.keys().map(String::as_str).collect();
    let expected = BTreeSet::from(["department", "email", "extensions", "id", "name"]);
    assert_eq!(keys, expected);
    let body = reply.body.as_object().unwrap();
    assert_eq!(body.keys().collect::<Vec<_>>(), ["entries"]);
    for hidden in [
        "auth-",
        "pbx.own.test",
        "admin",
        "active",
        "sip:",
        "attributes",
    ] {
        assert!(!reply.raw().contains(hidden), "{hidden}");
    }
    let ann = page(&search(&h, &access, "q=ann").await).entries;
    assert_eq!(ann[0].department, None);
    assert!(ann[0].extensions.is_empty());
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn an_extension_stops_before_a_password_or_parameters() {
    let h = Harness::new(4).await;
    let ivan = person(&h, "ivan@own.test", Some("Ivan"), json!({})).await;
    line(&h, ivan, "sip:2002;phone-context=x@pbx.own.test", 0).await;
    line(&h, ivan, "sip:user:secret@pbx.own.test", 1).await;
    line(&h, ivan, "sip:3003@pbx.own.test;transport=tls", 2).await;
    line(&h, ivan, "sip:4004@a@pbx.own.test", 3).await;
    let access = h.sign_in(ivan, None).await.access;
    let reply = search(&h, &access, "q=ivan").await;
    assert_eq!(page(&reply).entries[0].extensions, ["2002", "user", "3003"]);
    for hidden in ["secret", "phone-context", "transport", "4004"] {
        assert!(!reply.raw().contains(hidden), "{hidden}");
    }
    assert_eq!(names(&h, &access, "2002").await, ["Ivan"]);
    for nothing in ["2002;", "user:", "4004"] {
        assert!(names(&h, &access, nothing).await.is_empty(), "{nothing}");
    }
    h.finish().await;
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn another_organisation_stays_invisible() {
    let h = Harness::new(4).await;
    let s = staff(&h).await;
    let access = h.sign_in(s.priya, None).await.access;
    let f = foreign_organisation(&h.pool).await;
    let twin = Uuid::now_v7();
    let account = Uuid::now_v7();
    for (sql, ids) in [
        (
            "insert into app_user (id, org_id, email, display_name) \
             values ($2, $1, 'priya@other.test', 'Priya Nair')",
            vec![f.org, twin],
        ),
        (
            "insert into sip_account (id, org_id, sip_server_id, aor) \
             values ($2, $1, $3, 'sip:2002@pbx.other.test')",
            vec![f.org, account, f.server],
        ),
        (
            "insert into assignment (id, org_id, account_id, user_id) values ($2, $1, $3, $4)",
            vec![f.org, Uuid::now_v7(), account, twin],
        ),
    ] {
        let mut query = sqlx::query(sql);
        for id in ids {
            query = query.bind(id);
        }
        query.execute(&h.pool).await.unwrap();
    }
    for text in [
        "bob",
        "9",
        "other",
        "priya",
        "2002",
        "priya nair",
        "prya nair",
    ] {
        let query = format!("q={}&limit=50", encoded(text));
        let entries = page(&search(&h, &access, &query).await).entries;
        for entry in &entries {
            assert!(entry.id != twin.to_string() && entry.id != f.user.to_string());
            assert!(!entry.email.as_deref().unwrap_or("").ends_with("other.test"));
            assert!(entry.extensions.iter().all(|e| e != "9"), "{text}");
        }
    }
    assert_eq!(names(&h, &access, "2002").await, ["Priya Nair"]);
    let everyone = page(&search(&h, &access, "limit=50").await).entries;
    assert_eq!(everyone.len(), 5);
    h.finish().await;
}
