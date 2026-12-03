use std::net::SocketAddr;

use hail_server::passwords::{self, PasswordError, PasswordReset, Reset};
use hail_server::signin::NetworkGroup;
use hail_server::store::refresh_families::TokenHash;
use hail_server::store::signin_failures::{self, FailureState};
use time::OffsetDateTime;

use super::SigninHarness;

impl SigninHarness {
    pub async fn name_key(&self, username: &str) -> TokenHash {
        let key = self.signin.failure_key(&self.scope).await.unwrap();
        key.name(&self.scope, username)
    }

    pub async fn network_key(&self, username: &str, peer: Option<&str>) -> TokenHash {
        let key = self.signin.failure_key(&self.scope).await.unwrap();
        let address = peer.map(|peer| peer.parse::<SocketAddr>().unwrap().ip());
        key.network(&self.scope, username, &NetworkGroup::of(address))
    }

    pub async fn reset(&self, reset: Reset<'_>) -> Result<PasswordReset, PasswordError> {
        let key = self.signin.failure_key(&self.scope).await.unwrap();
        passwords::reset_password(&self.pool, &self.scope, self.signin.hasher(), &key, reset).await
    }

    pub async fn known_key(&self, username: &str, peer: &str) -> TokenHash {
        let key = self.signin.failure_key(&self.scope).await.unwrap();
        let address = peer.parse::<SocketAddr>().unwrap().ip();
        key.known_network(&self.scope, username, &NetworkGroup::of(Some(address)))
            .unwrap()
    }

    pub async fn known_since(&self, username: &str, peer: &str) -> Option<OffsetDateTime> {
        let known = self.known_key(username, peer).await;
        sqlx::query_scalar(
            "select last_success_at from known_network where org_id = $1 and network_key = $2",
        )
        .bind(self.scope.org_id())
        .bind(known.as_slice())
        .fetch_optional(&self.pool)
        .await
        .unwrap()
    }

    pub async fn failures(&self, key: &TokenHash) -> Option<FailureState> {
        signin_failures::state(&self.pool, &self.scope, key)
            .await
            .unwrap()
    }
}
