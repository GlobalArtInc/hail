use std::collections::HashSet;
use std::fmt;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sqlx::postgres::PgRow;
use sqlx::{Connection, Decode, PgConnection, PgPool, Postgres, Row, Type};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::envelope::{self, Binding, Envelope, WrappedDek};
use super::key::{KekId, Keyring};
use super::{
    FailedRow, RowProblem, SecretError, SecretFuture, SecretRef, SecretStore, check_purpose,
    check_size,
};
use crate::store::OrgScope;

pub const ROTATE_LOCK: i64 = 0x6861_696c_5f6b_656b;
const PROBE_ROWS: i64 = 5;
const PROBE_BUDGET: Duration = Duration::from_secs(2);
const ROTATE_PASSES: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KekUsage {
    pub kek_id: KekId,
    pub secrets: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RotateReport {
    pub rewrapped: u64,
    pub failed: Vec<FailedRow>,
    pub remaining: u64,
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

fn row_key(row: &PgRow) -> Result<(Uuid, Uuid), SecretError> {
    Ok((field(row, "org_id")?, field(row, "id")?))
}

fn row_problem(row: &PgRow, error: SecretError) -> Result<RowProblem, SecretError> {
    let kek_id = field::<String>(row, "kek_id")
        .ok()
        .and_then(|text| text.parse::<KekId>().ok());
    match (error, kek_id) {
        (SecretError::Malformed(column), _) => Ok(RowProblem::Malformed(column)),
        (SecretError::Authentication, Some(kek_id)) => Ok(RowProblem::Damaged(kek_id)),
        (SecretError::KeyUnavailable { .. }, Some(kek_id)) => {
            Ok(RowProblem::KeyUnavailable(kek_id))
        }
        (other, _) => Err(other),
    }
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
        purpose: &str,
        reference: &SecretRef,
    ) -> Result<Zeroizing<Vec<u8>>, SecretError> {
        check_purpose(purpose)?;
        let row = sqlx::query(
            "select kek_id, wrapped_dek, dek_nonce, ciphertext, nonce \
             from secret where org_id = $1 and id = $2 and purpose = $3",
        )
        .bind(scope.org_id())
        .bind(reference.0)
        .bind(purpose)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(SecretError::NotFound)?;
        let sealed = Envelope {
            dek: wrapped_dek(&row)?,
            ciphertext: field(&row, "ciphertext")?,
            nonce: field(&row, "nonce")?,
        };
        let binding = Binding {
            org_id: scope.org_id(),
            secret_id: reference.0,
            purpose,
        };
        envelope::open(&self.keyring, &binding, &sealed)
    }

    async fn overwrite(
        &self,
        scope: &OrgScope,
        purpose: &str,
        reference: &SecretRef,
        plaintext: &[u8],
    ) -> Result<(), SecretError> {
        check_purpose(purpose)?;
        check_size(plaintext)?;
        let binding = Binding {
            org_id: scope.org_id(),
            secret_id: reference.0,
            purpose,
        };
        let sealed = envelope::seal(self.keyring.current(), &binding, plaintext)?;
        let result = sqlx::query(
            "update secret set kek_id = $4, wrapped_dek = $5, dek_nonce = $6, ciphertext = $7, \
             nonce = $8, updated_at = now() where org_id = $1 and id = $2 and purpose = $3",
        )
        .bind(scope.org_id())
        .bind(reference.0)
        .bind(purpose)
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

    async fn remove(
        &self,
        scope: &OrgScope,
        purpose: &str,
        reference: &SecretRef,
    ) -> Result<(), SecretError> {
        check_purpose(purpose)?;
        let result =
            sqlx::query("delete from secret where org_id = $1 and id = $2 and purpose = $3")
                .bind(scope.org_id())
                .bind(reference.0)
                .bind(purpose)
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
        let started = Instant::now();
        let mut failed = Vec::new();
        for entry in &usage {
            let limit = if started.elapsed() < PROBE_BUDGET {
                PROBE_ROWS
            } else {
                1
            };
            let rows = sqlx::query(
                "select org_id, id, purpose, kek_id, wrapped_dek, dek_nonce, ciphertext, nonce \
                 from secret where kek_id = $1 order by org_id, id limit $2",
            )
            .bind(entry.kek_id.as_str())
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
            for row in &rows {
                let (org_id, secret_id) = row_key(row)?;
                if let Err(error) = self.open_row(row, org_id, secret_id) {
                    failed.push(FailedRow {
                        org_id,
                        secret_id,
                        problem: row_problem(row, error)?,
                    });
                }
            }
        }
        if failed.is_empty() {
            Ok(usage)
        } else {
            Err(SecretError::FailedRows { rows: failed })
        }
    }

    fn open_row(&self, row: &PgRow, org_id: Uuid, secret_id: Uuid) -> Result<(), SecretError> {
        let purpose: String = field(row, "purpose")?;
        let sealed = Envelope {
            dek: wrapped_dek(row)?,
            ciphertext: field(row, "ciphertext")?,
            nonce: field(row, "nonce")?,
        };
        let binding = Binding {
            org_id,
            secret_id,
            purpose: &purpose,
        };
        envelope::open(&self.keyring, &binding, &sealed).map(drop)
    }

    fn missing<'a>(&self, ids: impl Iterator<Item = &'a KekId>) -> Vec<KekId> {
        ids.filter(|id| self.keyring.find(id).is_none())
            .cloned()
            .collect()
    }

    pub async fn rotate(&self, batch_size: NonZeroU32) -> Result<RotateReport, SecretError> {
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
    ) -> Result<RotateReport, SecretError> {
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
        let mut report = RotateReport::default();
        let mut failed = HashSet::new();
        for _ in 0..ROTATE_PASSES {
            self.rotate_pass(connection, batch_size, &mut report, &mut failed)
                .await?;
            let left: Vec<(Uuid, Uuid)> =
                sqlx::query_as("select org_id, id from secret where kek_id <> $1")
                    .bind(current)
                    .fetch_all(&mut *connection)
                    .await?;
            report.remaining = left.iter().filter(|key| !failed.contains(*key)).count() as u64;
            if report.remaining == 0 {
                break;
            }
        }
        if report.remaining > 0 {
            tracing::warn!(
                secrets = report.remaining,
                "secrets were written under another key encryption key during the rotation; run it again"
            );
        }
        Ok(report)
    }

    async fn rotate_pass(
        &self,
        connection: &mut PgConnection,
        batch_size: NonZeroU32,
        report: &mut RotateReport,
        failed: &mut HashSet<(Uuid, Uuid)>,
    ) -> Result<(), SecretError> {
        let mut cursor: Option<(Uuid, Uuid)> = None;
        loop {
            let mut transaction = connection.begin().await?;
            let rows = sqlx::query(
                "select org_id, id, kek_id, wrapped_dek, dek_nonce from secret \
                 where kek_id <> $1 and ($3::uuid is null or (org_id, id) > ($3::uuid, $4::uuid)) \
                 order by org_id, id limit $2 for update",
            )
            .bind(self.current_kek().as_str())
            .bind(i64::from(batch_size.get()))
            .bind(cursor.map(|key| key.0))
            .bind(cursor.map(|key| key.1))
            .fetch_all(&mut *transaction)
            .await?;
            let Some(last) = rows.last() else {
                transaction.commit().await?;
                return Ok(());
            };
            cursor = Some(row_key(last)?);
            for row in &rows {
                let key = row_key(row)?;
                if failed.contains(&key) {
                    continue;
                }
                let rewrapped = wrapped_dek(row).and_then(|old| {
                    envelope::rewrap(&self.keyring, key.0, key.1, &old).map(|new| (old, new))
                });
                let (old, new) = match rewrapped {
                    Ok(pair) => pair,
                    Err(error) => {
                        report.failed.push(FailedRow {
                            org_id: key.0,
                            secret_id: key.1,
                            problem: row_problem(row, error)?,
                        });
                        failed.insert(key);
                        continue;
                    }
                };
                let result = sqlx::query(
                    "update secret set kek_id = $3, wrapped_dek = $4, dek_nonce = $5 \
                     where org_id = $1 and id = $2 and kek_id = $6",
                )
                .bind(key.0)
                .bind(key.1)
                .bind(new.kek_id.as_str())
                .bind(&new.wrapped)
                .bind(&new.nonce)
                .bind(old.kek_id.as_str())
                .execute(&mut *transaction)
                .await?;
                report.rewrapped += result.rows_affected();
            }
            transaction.commit().await?;
        }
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
        purpose: &'a str,
        reference: &'a SecretRef,
    ) -> SecretFuture<'a, Zeroizing<Vec<u8>>> {
        Box::pin(self.read(scope, purpose, reference))
    }

    fn replace<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        reference: &'a SecretRef,
        plaintext: &'a [u8],
    ) -> SecretFuture<'a, ()> {
        Box::pin(self.overwrite(scope, purpose, reference, plaintext))
    }

    fn delete<'a>(
        &'a self,
        scope: &'a OrgScope,
        purpose: &'a str,
        reference: &'a SecretRef,
    ) -> SecretFuture<'a, ()> {
        Box::pin(self.remove(scope, purpose, reference))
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
        let row = FailedRow {
            org_id: Uuid::nil(),
            secret_id: Uuid::max(),
            problem: RowProblem::Damaged(id.clone()),
        };
        let errors = [
            SecretError::NotFound,
            SecretError::Authentication,
            SecretError::KeyUnavailable {
                kek_ids: vec![id.clone()],
            },
            SecretError::FailedRows { rows: vec![row] },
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
        assert!(printed.contains(&format!("secret {}/{}", Uuid::nil(), Uuid::max())));
        assert!(!printed.contains("does not open") && !printed.contains("mismatch"));
        assert!(
            !printed.contains(&KEK[..20]) && !printed.contains("abcdef0123456789abcd"),
            "{printed}"
        );
    }
}
