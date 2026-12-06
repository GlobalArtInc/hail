use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{OptionalExtension, params};

use crate::error::StoreError;
use crate::store::Store;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CachedProfile {
    pub(crate) body: String,
    pub(crate) etag: Option<String>,
    pub(crate) last_contact: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredCredential {
    pub(crate) auth_user: String,
    pub(crate) realm: Option<String>,
    pub(crate) account_digest: String,
    pub(crate) registrar_digest: String,
}

#[derive(Clone)]
pub(crate) struct Cache {
    store: Store,
    issuer: String,
}

fn millis(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

fn time_of(millis: i64) -> SystemTime {
    let elapsed = Duration::from_millis(u64::try_from(millis).unwrap_or(0));
    UNIX_EPOCH.checked_add(elapsed).unwrap_or(UNIX_EPOCH)
}

impl Cache {
    pub(crate) fn new(store: Store, issuer: &str) -> Cache {
        Cache {
            store,
            issuer: issuer.to_owned(),
        }
    }

    pub(crate) async fn profile(&self) -> Result<Option<CachedProfile>, StoreError> {
        let issuer = self.issuer.clone();
        self.store
            .call(move |conn| {
                Ok(conn
                    .query_row(
                        "SELECT body, etag, last_contact_ms FROM provisioning_profile \
                         WHERE issuer = ?1",
                        [&issuer],
                        |row| {
                            Ok(CachedProfile {
                                body: row.get(0)?,
                                etag: row.get(1)?,
                                last_contact: time_of(row.get(2)?),
                            })
                        },
                    )
                    .optional()?)
            })
            .await
    }

    pub(crate) async fn save_profile(
        &self,
        body: &str,
        etag: Option<&str>,
        contact: SystemTime,
    ) -> Result<(), StoreError> {
        let (issuer, body, etag) = (
            self.issuer.clone(),
            body.to_owned(),
            etag.map(str::to_owned),
        );
        self.store
            .call(move |conn| {
                conn.execute(
                    "INSERT INTO provisioning_profile (issuer, body, etag, last_contact_ms) \
                     VALUES (?1, ?2, ?3, ?4) \
                     ON CONFLICT (issuer) DO UPDATE SET body = excluded.body, \
                     etag = excluded.etag, last_contact_ms = excluded.last_contact_ms",
                    params![issuer, body, etag, millis(contact)],
                )?;
                Ok(())
            })
            .await
    }

    pub(crate) async fn touch(&self, contact: SystemTime) -> Result<(), StoreError> {
        let issuer = self.issuer.clone();
        self.store
            .call(move |conn| {
                conn.execute(
                    "UPDATE provisioning_profile SET last_contact_ms = ?2 WHERE issuer = ?1",
                    params![issuer, millis(contact)],
                )?;
                Ok(())
            })
            .await
    }

    pub(crate) async fn credential(
        &self,
        account_id: &str,
    ) -> Result<Option<StoredCredential>, StoreError> {
        let (issuer, account_id) = (self.issuer.clone(), account_id.to_owned());
        self.store
            .call(move |conn| {
                Ok(conn
                    .query_row(
                        "SELECT auth_user, realm, account_digest, registrar_digest \
                         FROM provisioning_credential WHERE issuer = ?1 AND account_id = ?2",
                        [&issuer, &account_id],
                        |row| {
                            Ok(StoredCredential {
                                auth_user: row.get(0)?,
                                realm: row.get(1)?,
                                account_digest: row.get(2)?,
                                registrar_digest: row.get(3)?,
                            })
                        },
                    )
                    .optional()?)
            })
            .await
    }

    pub(crate) async fn remember(
        &self,
        account_id: &str,
        credential: StoredCredential,
    ) -> Result<(), StoreError> {
        let (issuer, account_id) = (self.issuer.clone(), account_id.to_owned());
        self.store
            .call(move |conn| {
                conn.execute(
                    "INSERT INTO provisioning_credential \
                     (issuer, account_id, auth_user, realm, account_digest, registrar_digest) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                     ON CONFLICT (issuer, account_id) DO UPDATE SET \
                     auth_user = excluded.auth_user, realm = excluded.realm, \
                     account_digest = excluded.account_digest, \
                     registrar_digest = excluded.registrar_digest",
                    params![
                        issuer,
                        account_id,
                        credential.auth_user,
                        credential.realm,
                        credential.account_digest,
                        credential.registrar_digest
                    ],
                )?;
                Ok(())
            })
            .await
    }

    pub(crate) async fn forget(&self, account_id: &str) -> Result<(), StoreError> {
        let (issuer, account_id) = (self.issuer.clone(), account_id.to_owned());
        self.store
            .call(move |conn| {
                conn.execute(
                    "DELETE FROM provisioning_credential WHERE issuer = ?1 AND account_id = ?2",
                    [&issuer, &account_id],
                )?;
                Ok(())
            })
            .await
    }

    pub(crate) async fn credential_ids(&self) -> Result<Vec<String>, StoreError> {
        let issuer = self.issuer.clone();
        self.store
            .call(move |conn| {
                let mut statement = conn.prepare(
                    "SELECT account_id FROM provisioning_credential WHERE issuer = ?1 \
                     ORDER BY account_id",
                )?;
                let ids = statement
                    .query_map([&issuer], |row| row.get(0))?
                    .collect::<Result<Vec<String>, _>>()?;
                Ok(ids)
            })
            .await
    }

    pub(crate) async fn wipe(&self, keep: Vec<String>) -> Result<(), StoreError> {
        let issuer = self.issuer.clone();
        self.store
            .call(move |conn| {
                let tx = conn.transaction()?;
                tx.execute(
                    "DELETE FROM provisioning_profile WHERE issuer = ?1",
                    [&issuer],
                )?;
                tx.execute("DELETE FROM call_history WHERE issuer = ?1", [&issuer])?;
                let ids = {
                    let mut statement = tx.prepare(
                        "SELECT account_id FROM provisioning_credential WHERE issuer = ?1",
                    )?;
                    statement
                        .query_map([&issuer], |row| row.get::<_, String>(0))?
                        .collect::<Result<Vec<String>, _>>()?
                };
                for id in ids.iter().filter(|id| !keep.contains(id)) {
                    tx.execute(
                        "DELETE FROM provisioning_credential WHERE issuer = ?1 AND account_id = ?2",
                        [&issuer, id],
                    )?;
                }
                tx.commit()?;
                Ok(())
            })
            .await
    }
}
