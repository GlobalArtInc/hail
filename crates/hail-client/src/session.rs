use std::sync::Arc;
use std::time::Duration;

use hail_core::auth::{AuthClient, SecretKey, SecretKind, SecretStore, Server, Session};
use hail_core::provisioning::wipe_without_session;
use hail_core::{Core, PlainSettings, SettingValue};
use hail_proto::discovery::Issuer;

pub const SESSION_ISSUER_SETTING: &str = "session.issuer";
pub const SIGN_OUT_STOP_WAIT: Duration = Duration::from_secs(35);

pub(crate) enum Stored {
    None,
    Issuer(Issuer),
    Unreadable,
}

pub(crate) enum Restored {
    NoSession,
    Session { session: Session, server: Server },
    Unreachable,
}

pub(crate) async fn stored(settings: &PlainSettings) -> Stored {
    match settings.get(SESSION_ISSUER_SETTING).await {
        Ok(None) => Stored::None,
        Ok(Some(SettingValue::Text(text))) => match text.parse::<Issuer>() {
            Ok(issuer) => Stored::Issuer(issuer),
            Err(_) => {
                tracing::warn!("the issuer of the stored session is not valid; it is ignored");
                Stored::None
            }
        },
        Ok(Some(_)) => {
            tracing::warn!("the issuer of the stored session is not text; it is ignored");
            Stored::None
        }
        Err(error) => {
            tracing::warn!(%error, "the stored session could not be read");
            Stored::Unreadable
        }
    }
}

pub(crate) async fn remember(settings: &PlainSettings, issuer: &Issuer) -> Result<(), ()> {
    settings
        .set(SESSION_ISSUER_SETTING, issuer.as_str())
        .await
        .map_err(|error| {
            tracing::warn!(%error, "the session could not be stored");
        })
}

pub(crate) async fn forget(settings: &PlainSettings) {
    if let Err(error) = settings.remove(SESSION_ISSUER_SETTING).await {
        tracing::warn!(%error, "the stored session could not be removed");
    }
}

pub(crate) async fn delete_token(secrets: Arc<dyn SecretStore>, issuer: &Issuer) -> Result<(), ()> {
    let key = SecretKey::new(SecretKind::RefreshToken, issuer);
    match tokio::task::spawn_blocking(move || secrets.delete(&key)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => {
            tracing::warn!(%error, "the refresh token could not be deleted");
            Err(())
        }
        Err(_) => {
            tracing::warn!("the secret store task stopped while the refresh token was deleted");
            Err(())
        }
    }
}

pub(crate) async fn wipe(
    core: &Core,
    secrets: &Arc<dyn SecretStore>,
    issuer: &Issuer,
) -> Result<(), ()> {
    wipe_without_session(core, secrets, issuer)
        .await
        .map_err(|error| {
            tracing::warn!(%error, "the data of the session could not be removed from this device");
        })
}

pub(crate) async fn end_offline(
    core: &Core,
    secrets: Arc<dyn SecretStore>,
    issuer: &Issuer,
) -> Result<(), ()> {
    wipe(core, &secrets, issuer).await?;
    delete_token(secrets, issuer).await
}

pub(crate) async fn end_stored(core: Arc<Core>, secrets: Arc<dyn SecretStore>) -> Result<(), ()> {
    let settings = core.settings();
    match stored(&settings).await {
        Stored::None => {}
        Stored::Unreadable => return Err(()),
        Stored::Issuer(issuer) => end_offline(&core, secrets, &issuer).await?,
    }
    forget(&settings).await;
    Ok(())
}

async fn abandon(core: &Core, secrets: &Arc<dyn SecretStore>, issuer: &Issuer) -> Restored {
    tracing::info!("the stored session has no refresh token; its data is removed");
    if wipe(core, secrets, issuer).await.is_ok() {
        forget(&core.settings()).await;
    }
    Restored::NoSession
}

pub(crate) async fn reload(
    core: Arc<Core>,
    secrets: Arc<dyn SecretStore>,
    auth: AuthClient,
) -> Restored {
    match stored(&core.settings()).await {
        Stored::None => Restored::NoSession,
        Stored::Unreadable => Restored::Unreachable,
        Stored::Issuer(issuer) => restore(core, issuer, secrets, auth).await,
    }
}

pub(crate) async fn restore(
    core: Arc<Core>,
    issuer: Issuer,
    secrets: Arc<dyn SecretStore>,
    auth: AuthClient,
) -> Restored {
    let key = SecretKey::new(SecretKind::RefreshToken, &issuer);
    let store = Arc::clone(&secrets);
    let stored =
        tokio::task::spawn_blocking(move || store.load(&key).map(|token| token.is_some())).await;
    match stored {
        Ok(Ok(true)) => {}
        Ok(Ok(false)) => return abandon(&core, &secrets, &issuer).await,
        Ok(Err(error)) => {
            tracing::warn!(%error, "the stored session could not be read from the secret store");
            return Restored::Unreachable;
        }
        Err(_) => {
            tracing::warn!("the secret store task stopped while the session was restored");
            return Restored::Unreachable;
        }
    }
    let server = match auth.discover(issuer.as_str()).await {
        Ok(server) => server,
        Err(error) => {
            tracing::warn!(%error, "the server of the stored session could not be reached");
            return Restored::Unreachable;
        }
    };
    if server.issuer().as_str() != issuer.as_str() {
        tracing::warn!(
            "the server names another issuer than the stored session; it is not restored"
        );
        return Restored::Unreachable;
    }
    match auth.restore(&server).await {
        Ok(Some(session)) => Restored::Session { session, server },
        Ok(None) => abandon(&core, &secrets, &issuer).await,
        Err(error) => {
            tracing::warn!(%error, "the stored session could not be restored");
            Restored::Unreachable
        }
    }
}
