use std::fmt;
use std::num::NonZeroU32;
use std::sync::Arc;

use sqlx::postgres::PgRow;
use sqlx::{Connection, Decode, PgConnection, PgPool, Postgres, Row, Type};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::envelope::{self, Binding, Envelope, WrappedDek};
use super::key::{KekId, Keyring};
use super::{SecretError, SecretFuture, SecretRef, SecretStore, check_purpose, check_size};
use crate::store::OrgScope;

pub const ROTATE_LOCK: i64 = 0x6861_696c_5f6b_656b;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KekUsage {
    pub kek_id: KekId,
    pub secrets: i64,
}

pub struct PgSecretStore {
    pool: PgPool,
    keyring: Arc<Keyring>,
}

impl fmt::Debug for PgSecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PgSecretStore")
            .field("keyring", &self.keyring)
            .finish_non_exhaustive()
    }
}

fn field<'r, T>(row: &'r PgRow, name: &'static str) -> Result<T, SecretError>
where
    T: Decode<'r, Postgres> + Type<Postgres>,
{
    row.try_get(name).map_err(|_| SecretError::Malformed(name))
}

fn kek_id_of(text: &str) -> Result<KekId, SecretError> {
    text.parse().map_err(|_| SecretError::Malformed("kek_id"))
}

fn wrapped_dek(row: &PgRow) -> Result<WrappedDek, SecretError> {
    let kek_id: String = field(row, "kek_id")?;
    Ok(WrappedDek {
        kek_id: kek_id_of(&kek_id)?,
        wrapped: field(row, "wrapped_dek")?,
        nonce: field(row, "dek_nonce")?,
    })
}

impl PgSecretStore {
    pub fn new(pool: PgPool, keyring: Arc<Keyring>) -> PgSecretStore {
        PgSecretStore { pool, keyring }
    }

    pub fn current_kek(&self) -> &KekId {
        self.keyring.current().id()
    }

    pub fn previous_keks(&self) -> Vec<KekId> {
        self.keyring.previous_ids()
    }

    async fn insert(
        &self,
        scope: &OrgScope,
        purpose: &str,
        plaintext: &[u8],
    ) -> Result<SecretRef, SecretError> {
        check_purpose(purpose)?;
        check_size(plaintext)?;
        let secret_id = Uuid::now_v7();
        let binding = Binding {
            org_id: scope.org_id(),
            secret_id,
            purpose,
        };
        let sealed = envelope::seal(self.keyring.current(), &binding, plaintext)?;
        sqlx::query(
            "insert into secret (org_id, id, purpose, kek_id, wrapped_dek, dek_nonce, ciphertext, nonce) \
             values ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(scope.org_id())
        .bind(secret_id)
        .bind(purpose)
        .bind(sealed.dek.kek_id.as_str())
        .bind(&sealed.dek.wrapped)
        .bind(&sealed.dek.nonce)
        .bind(&sealed.ciphertext)
        .bind(&sealed.nonce)
        .execute(&self.pool)
        .await?;
        Ok(SecretRef(secret_id))
    }

    async fn read(
        &self,
        scope: &OrgScope,
        reference: &SecretRef,
    ) -> Result<Zeroizing<Vec<u8>>, SecretError> {
        let row = sqlx::query(
            "select purpose, kek_id, wrapped_dek, dek_nonce, ciphertext, nonce \
             from secret where org_id = $1 and id = $2",
        )
        .bind(scope.org_id())
        .bind(reference.0)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(SecretError::NotFound)?;
        let purpose: String = field(&row, "purpose")?;
        let sealed = Envelope {
            dek: wrapped_dek(&row)?,
            ciphertext: field(&row, "ciphertext")?,
            nonce: field(&row, "nonce")?,
        };
        let binding = Binding {
            org_id: scope.org_id(),
            secret_id: reference.0,
            purpose: &purpose,
        };
        envelope::open(&self.keyring, &binding, &sealed)
    }

    async fn overwrite(
        &self,
        scope: &OrgScope,
        reference: &SecretRef,
        plaintext: &[u8],
    ) -> Result<(), SecretError> {
        check_size(plaintext)?;
        let purpose: String =
            sqlx::query_scalar("select purpose from secret where org_id = $1 and id = $2")
                .bind(scope.org_id())
                .bind(reference.0)
                .fetch_optional(&self.pool)
                .await?
                .ok_or(SecretError::NotFound)?;
        let binding = Binding {
            org_id: scope.org_id(),
            secret_id: reference.0,
            purpose: &purpose,
        };
        let sealed = envelope::seal(self.keyring.current(), &binding, plaintext)?;
        let result = sqlx::query(
            "update secret set kek_id = $4, wrapped_dek = $5, dek_nonce = $6, ciphertext = $7, \
             nonce = $8, updated_at = now() where org_id = $1 and id = $2 and purpose = $3",
        )
        .bind(scope.org_id())
        .bind(reference.0)
        .bind(&purpose)
        .bind(sealed.dek.kek_id.as_str())
        .bind(&sealed.dek.wrapped)
        .bind(&sealed.dek.nonce)
        .bind(&sealed.ciphertext)
        .bind(&sealed.nonce)
        .execute(&self.pool)
        .await?;
        match result.rows_affected() {
            0 => Err(SecretError::NotFound),
            _ => Ok(()),
        }
    }

    async fn remove(&self, scope: &OrgScope, reference: &SecretRef) -> Result<(), SecretError> {
        let result = sqlx::query("delete from secret where org_id = $1 and id = $2")
            .bind(scope.org_id())
            .bind(reference.0)
            .execute(&self.pool)
            .await?;
        match result.rows_affected() {
            0 => Err(SecretError::NotFound),
            _ => Ok(()),
        }
    }

    pub async fn usage(&self) -> Result<Vec<KekUsage>, SecretError> {
        let rows = sqlx::query(
            "select kek_id, count(*) as secrets from secret group by kek_id order by kek_id",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let kek_id: String = field(row, "kek_id")?;
                Ok(KekUsage {
                    kek_id: kek_id_of(&kek_id)?,
                    secrets: field(row, "secrets")?,
                })
            })
            .collect()
    }

    pub async fn verify(&self) -> Result<Vec<KekUsage>, SecretError> {
        let usage = self.usage().await?;
        let missing = self.missing(usage.iter().map(|entry| &entry.kek_id));
        if !missing.is_empty() {
            return Err(SecretError::KeyUnavailable { kek_ids: missing });
        }
        for entry in &usage {
            let probe = sqlx::query(
                "select org_id, id, kek_id, wrapped_dek, dek_nonce from secret \
                 where kek_id = $1 order by org_id, id limit 1",
            )
            .bind(entry.kek_id.as_str())
            .fetch_optional(&self.pool)
            .await?;
            let Some(row) = probe else {
                continue;
            };
            let opened = envelope::probe(
                &self.keyring,
                field(&row, "org_id")?,
                field(&row, "id")?,
                &wrapped_dek(&row)?,
            );
            match opened {
                Ok(()) => {}
                Err(SecretError::Authentication) => {
                    return Err(SecretError::KeyMismatch {
                        kek_id: entry.kek_id.clone(),
                    });
                }
                Err(error) => return Err(error),
            }
        }
        Ok(usage)
    }

    fn missing<'a>(&self, ids: impl Iterator<Item = &'a KekId>) -> Vec<KekId> {
        ids.filter(|id| self.keyring.find(id).is_none())
            .cloned()
            .collect()
    }

    pub async fn rotate(&self, batch_size: NonZeroU32) -> Result<u64, SecretError> {
        let mut connection = self.pool.acquire().await?.detach();
        sqlx::query("select pg_advisory_lock($1)")
            .bind(ROTATE_LOCK)
            .execute(&mut connection)
            .await?;
        let outcome = self.rotate_locked(&mut connection, batch_size).await;
        let released = sqlx::query("select pg_advisory_unlock($1)")
            .bind(ROTATE_LOCK)
            .execute(&mut connection)
            .await;
        if let Err(error) = released {
            tracing::warn!(%error, "cannot release the rotation lock; closing its connection");
        }
        if let Err(error) = connection.close().await {
            tracing::warn!(%error, "cannot close the rotation connection cleanly");
        }
        outcome
    }

    async fn rotate_locked(
        &self,
        connection: &mut PgConnection,
        batch_size: NonZeroU32,
    ) -> Result<u64, SecretError> {
        let current = self.current_kek().as_str();
        let pending: Vec<String> = sqlx::query_scalar(
            "select distinct kek_id from secret where kek_id <> $1 order by kek_id",
        )
        .bind(current)
        .fetch_all(&mut *connection)
        .await?;
        let pending = pending
            .iter()
            .map(|text| kek_id_of(text))
            .collect::<Result<Vec<KekId>, SecretError>>()?;
        let missing = self.missing(pending.iter());
        if !missing.is_empty() {
            return Err(SecretError::KeyUnavailable { kek_ids: missing });
        }
        let mut rewrapped = 0_u64;
        loop {
            let batch = self
                .rotate_batch(connection, current, i64::from(batch_size.get()))
                .await?;
            if batch == 0 {
                return Ok(rewrapped);
            }
            rewrapped += batch;
        }
    }

    async fn rotate_batch(
        &self,
        connection: &mut PgConnection,
        current: &str,
        limit: i64,
    ) -> Result<u64, SecretError> {
        let mut transaction = connection.begin().await?;
        let rows = sqlx::query(
            "select org_id, id, kek_id, wrapped_dek, dek_nonce from secret \
             where kek_id <> $1 order by org_id, id limit $2 for update",
        )
        .bind(current)
        .bind(limit)
        .fetch_all(&mut *transaction)
        .await?;
        for row in &rows {
            let org_id: Uuid = field(row, "org_id")?;
            let secret_id: Uuid = field(row, "id")?;
            let old = wrapped_dek(row)?;
            let new = envelope::rewrap(&self.keyring, org_id, secret_id, &old)?;
            let result = sqlx::query(
                "update secret set kek_id = $3, wrapped_dek = $4, dek_nonce = $5 \
                 where org_id = $1 and id = $2 and kek_id = $6",
            )
            .bind(org_id)
            .bind(secret_id)
            .bind(new.kek_id.as_str())
            .bind(&new.wrapped)
            .bind(&new.nonce)
            .bind(old.kek_id.as_str())
            .execute(&mut *transaction)
            .await?;
            if result.rows_affected() != 1 {
                return Err(SecretError::NotFound);
            }
        }
        transaction.commit().await?;
        Ok(rows.len() as u64)
    }
}

impl SecretStore for PgSecretStore {
    fn put<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, SecretRef> {
        Box::pin(self.insert(scope, purpose, plaintext))
    }

    fn get<'a>(
        &'a self,
        scope: &'a OrgScope,
        reference: &'a SecretRef,
    ) -> SecretFuture<'a, Zeroizing<Vec<u8>>> {
        Box::pin(self.read(scope, reference))
    }

    fn replace<'a>(
        &'a self,
        scope: &'a OrgScope,
        reference: &'a SecretRef,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, ()> {
        Box::pin(self.overwrite(scope, reference, plaintext))
    }

    fn delete<'a>(&'a self, scope: &'a OrgScope, reference: &'a SecretRef) -> SecretFuture<'a, ()> {
        Box::pin(self.remove(scope, reference))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::Kek;

    const KEK: &str = "q83vASNFZ4mrze8BI0VniavN7wEjRWeJq83vASNFZ4k=";

    #[tokio::test]
    async fn the_store_and_its_errors_print_key_ids_only() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://hail:hail@127.0.0.1:1/hail")
            .unwrap();
        let kek = Kek::from_base64(KEK).unwrap();
        let id = kek.id().clone();
        let store = PgSecretStore::new(pool, Arc::new(Keyring::new(kek, Vec::new())));
        let errors = [
            SecretError::NotFound,
            SecretError::Authentication,
            SecretError::KeyUnavailable {
                kek_ids: vec![id.clone()],
            },
            SecretError::KeyMismatch { kek_id: id.clone() },
            SecretError::Malformed("nonce"),
        ];
        let printed = format!(
            "{store:?} {errors:?} {}",
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" ")
        );
        assert!(printed.contains(id.as_str()), "{printed}");
        assert!(
            !printed.contains(&KEK[..20]) && !printed.contains("abcdef0123456789abcd"),
            "{printed}"
        );
    }
}
