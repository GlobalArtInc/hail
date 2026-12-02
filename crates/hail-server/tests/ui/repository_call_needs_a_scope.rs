use hail_server::store::users;

async fn lookup(pool: sqlx::PgPool) {
    let _ = users::find_by_id(&pool, uuid::Uuid::nil()).await;
}

fn main() {
    drop(lookup);
}
