use crate::accounts::ManualAccess;
use crate::provisioning::actor::Actor;
use crate::provisioning::state::ProvisioningStatus;

impl Actor {
    pub(super) fn manual_access(&self) -> ManualAccess {
        match self.status {
            ProvisioningStatus::SignedOut { .. } | ProvisioningStatus::Revoked { .. } => {
                ManualAccess::Standalone
            }
            _ => self
                .loaded
                .as_ref()
                .map_or(ManualAccess::Pending, |loaded| {
                    ManualAccess::from_policy(&loaded.profile.policy)
                }),
        }
    }

    pub(super) fn announce_access(&self) {
        self.shared.set_access(self.manual_access());
    }
}
