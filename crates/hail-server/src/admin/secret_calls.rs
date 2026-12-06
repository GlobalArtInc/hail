use std::fmt;
use std::time::Duration;

use crate::api::STORE_TIMEOUT;
use crate::secrets::SecretError;
use crate::store::StoreError;

pub enum SecretTrouble {
    Failed(SecretError),
    Stalled,
}

impl SecretTrouble {
    pub fn is_unavailable(&self) -> bool {
        matches!(
            self,
            SecretTrouble::Stalled
                | SecretTrouble::Failed(SecretError::Database(StoreError::Unavailable(_)))
        )
    }
}

impl fmt::Display for SecretTrouble {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretTrouble::Failed(error) => error.fmt(formatter),
            SecretTrouble::Stalled => write!(
                formatter,
                "the secret store did not answer within {} seconds",
                STORE_TIMEOUT.as_secs()
            ),
        }
    }
}

pub async fn bounded<T>(
    work: impl Future<Output = Result<T, SecretError>>,
) -> Result<T, SecretTrouble> {
    within(STORE_TIMEOUT, work).await
}

async fn within<T>(
    limit: Duration,
    work: impl Future<Output = Result<T, SecretError>>,
) -> Result<T, SecretTrouble> {
    match tokio::time::timeout(limit, work).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(SecretTrouble::Failed(error)),
        Err(_) => Err(SecretTrouble::Stalled),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Duration = Duration::from_millis(10);

    #[tokio::test]
    async fn a_store_that_does_not_answer_is_reported_as_stalled() {
        let stalled = within(SHORT, std::future::pending::<Result<(), SecretError>>()).await;
        assert!(matches!(stalled, Err(SecretTrouble::Stalled)));
        assert!(stalled.is_err_and(|trouble| trouble.is_unavailable()));
        let failed = within(SHORT, async { Err::<(), _>(SecretError::Random) }).await;
        assert!(failed.is_err_and(|trouble| !trouble.is_unavailable()));
        assert_eq!(within(SHORT, async { Ok(7) }).await.ok(), Some(7));
    }
}
