mod common;

use common::TestDb;
use hail_server::store::directory::{self, Matching, Search};
use hail_server::store::{self, OrgScope};
use serde_json::Value;
use sqlx::{AssertSqlSafe, Execute, PgPool};

const PEOPLE: i64 = 8_000;

fn index_names(plan: &Value, found: &mut Vec<String>) {
    match plan {
        Value::Object(fields) => {
            if let Some(Value::String(name)) = fields.get("Index Name") {
                found.push(name.clone());
            }
            fields.values().for_each(|child| index_names(child, found));
        }
        Value::Array(items) => items.iter().for_each(|child| index_names(child, found)),
        _ => {}
    }
}

async fn indexes_used(pool: &PgPool, scope: &OrgScope, matching: Matching) -> Vec<String> {
    let search = Search {
        matching,
        after: None,
        limit: 20,
    };
    let mut query = directory::search_query(scope, &search);
    let arguments = query.take_arguments().unwrap().unwrap();
    let sql = format!("explain (format json) {}", query.sql().as_str());
    let plan: Value = sqlx::query_scalar_with(AssertSqlSafe(sql), arguments)
        .fetch_one(pool)
        .await
        .unwrap();
    let mut found = Vec::new();
    index_names(&plan, &mut found);
    found
}

async fn crowd(pool: &PgPool, scope: &OrgScope) {
    let statements = [
        "insert into app_user (id, org_id, email, display_name) \
         select gen_random_uuid(), $1, 'person' || g || '@own.test', 'Person ' || md5(g::text) \
         from generate_series(1, $2) g",
        "insert into sip_server (id, org_id, domain) values (gen_random_uuid(), $1, 'pbx.own.test')",
        "insert into sip_account (id, org_id, sip_server_id, aor) \
         select gen_random_uuid(), $1, (select id from sip_server where org_id = $1), \
         'sip:' || (10000 + g) || '@pbx.own.test' from generate_series(1, $2) g",
        "insert into assignment (id, org_id, account_id, user_id) \
         select gen_random_uuid(), $1, a.id, u.id from \
         (select id, row_number() over (order by aor) as n from sip_account where org_id = $1) a \
         join (select id, row_number() over (order by email) as n from app_user where org_id = $1) u \
         on u.n = a.n",
    ];
    for sql in statements {
        sqlx::query(sql)
            .bind(scope.org_id())
            .bind(PEOPLE)
            .execute(pool)
            .await
            .unwrap();
    }
    sqlx::query("vacuum analyze").execute(pool).await.unwrap();
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn searches_use_the_trigram_indexes_on_a_large_directory() {
    let (database, pool) = TestDb::migrated().await;
    let scope = store::ensure_single_organisation(&pool, "Own", "own")
        .await
        .unwrap();
    crowd(&pool, &scope).await;
    let person = sqlx::query_scalar::<_, String>(
        "select display_name from app_user where org_id = $1 order by email limit 1",
    )
    .bind(scope.org_id())
    .fetch_one(&pool)
    .await
    .unwrap();
    let word = person.split(' ').nth(1).unwrap()[..12].to_owned();
    let users = "app_user_directory_idx".to_owned();
    let accounts = "sip_account_directory_idx".to_owned();
    let prefix = indexes_used(&pool, &scope, Matching::Prefix(word[..2].to_owned())).await;
    assert!(prefix.contains(&users), "{prefix:?}");
    let fuzzy = indexes_used(&pool, &scope, Matching::Fuzzy(word.clone())).await;
    assert!(fuzzy.contains(&users), "{fuzzy:?}");
    let number = indexes_used(&pool, &scope, Matching::Fuzzy("12345".to_owned())).await;
    assert!(number.contains(&accounts), "{number:?}");
    let search = Search {
        matching: Matching::Fuzzy(word),
        after: None,
        limit: 5,
    };
    let found = directory::search(&pool, &scope, &search).await.unwrap();
    assert_eq!(found.entries[0].name, person);
    pool.close().await;
    database.drop_database().await;
}
