use std::sync::Arc;

use hail_proto::discovery::Issuer;

use crate::auth::{SecretKey, SecretStore, secrets};
use crate::core::Core;
use crate::events::CoreEvent;
use crate::provisioning::ProvisioningError;
use crate::provisioning::cache::Cache;

pub async fn wipe_without_session(
    core: &Core,
    store: &Arc<dyn SecretStore>,
    issuer: &Issuer,
) -> Result<(), ProvisioningError> {
    let cache = Cache::new(core.store().clone(), issuer.as_str());
    let ids = cache.credential_ids().await.map_err(|error| {
        tracing::warn!(%error, "the stored credentials of a session cannot be listed");
        ProvisioningError::WipeIncomplete
    })?;
    let mut kept = Vec::new();
    for id in ids {
        if let Err(error) = secrets::delete(store, SecretKey::sip_password(issuer, &id)).await {
            tracing::warn!(%error, account = %id, "a provisioned password cannot be deleted");
            kept.push(id);
        }
    }
    let complete = kept.is_empty();
    if let Err(error) = cache.wipe(kept).await {
        tracing::warn!(%error, "the profile cache of a session cannot be cleared");
        return Err(ProvisioningError::WipeIncomplete);
    }
    core.bus().publish(CoreEvent::HistoryChanged);
    if complete {
        Ok(())
    } else {
        Err(ProvisioningError::WipeIncomplete)
    }
}
