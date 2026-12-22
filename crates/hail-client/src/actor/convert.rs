use std::collections::BTreeMap;

use hail_core::accounts::{
    AccountEntry, AccountOrigin, AccountStatus, AccountsSnapshot, ManualAccess, ManualDetails,
};
use hail_core::audio::{AudioSnapshot, DeviceChoice, ListedDevice, RoleState};
use hail_core::provisioning::LineState;
use hail_core::secrets::Backend;

use crate::engine::{FaultKind, LineInfo, LineRegistration, RegistrationFault};
use crate::wire::{
    AccountKind, AccountStatusWire, AccountWire, AudioWire, DEFAULT_ROLE, DeviceWire,
    ManualDetailsWire, ManualPolicyWire, RegistrationFailureWire, RegistrationReasonWire, RoleWire,
    SecretBackendWire, SecretStoreWire,
};

pub(super) const MANUAL_KEY_PREFIX: &str = "manual:";

pub(crate) fn secret_store(backend: Backend) -> SecretStoreWire {
    let (backend, reason) = match backend {
        Backend::DataProtectionKeychain => (SecretBackendWire::DataProtectionKeychain, None),
        Backend::SecretService => (SecretBackendWire::SecretService, None),
        Backend::LoginKeychain => (SecretBackendWire::LoginKeychain, None),
        Backend::Memory => (SecretBackendWire::Memory, None),
        Backend::Ephemeral { reason } => (
            SecretBackendWire::Ephemeral,
            Some(reason.as_str().to_owned()),
        ),
    };
    SecretStoreWire { backend, reason }
}

pub(crate) fn policy(access: &ManualAccess) -> ManualPolicyWire {
    match access {
        ManualAccess::Standalone | ManualAccess::Allow => ManualPolicyWire::Allow,
        ManualAccess::AllowDomains(_) => ManualPolicyWire::AllowDomains,
        ManualAccess::ViewOnly => ManualPolicyWire::ViewOnly,
        _ => ManualPolicyWire::Deny,
    }
}

pub(crate) fn accounts(
    snapshot: &AccountsSnapshot,
    lines: &BTreeMap<String, LineInfo>,
) -> Vec<AccountWire> {
    snapshot
        .accounts
        .iter()
        .filter_map(|entry| account(entry, lines))
        .collect()
}

fn account(entry: &AccountEntry, lines: &BTreeMap<String, LineInfo>) -> Option<AccountWire> {
    let id = entry.id.clone()?;
    let (kind, info) = match entry.origin {
        AccountOrigin::Provisioned => (AccountKind::Provisioned, lines.get(&id)),
        AccountOrigin::Manual => (
            AccountKind::Manual,
            lines.get(&format!("{MANUAL_KEY_PREFIX}{id}")),
        ),
    };
    let details = entry.manual.as_ref();
    let address = match (details, info) {
        (Some(details), _) => manual_aor(details),
        (None, Some(info)) => info.aor.clone(),
        (None, None) => String::new(),
    };
    let auth_user = match entry.origin {
        AccountOrigin::Manual => details.and_then(|details| details.auth_user.clone()),
        AccountOrigin::Provisioned => info.and_then(|info| info.auth_user.clone()),
    };
    let registration = info.and_then(|info| info.registration.as_ref());
    let status = status(&entry.status, registration);
    Some(AccountWire {
        id,
        kind,
        label: entry.label.clone().unwrap_or_default(),
        address,
        auth_user,
        locked: entry.locked,
        status,
        registration_failure: registration_failure(&entry.status, status, registration),
        manual: details.map(manual_details),
    })
}

fn registration_failure(
    account: &AccountStatus,
    status: AccountStatusWire,
    registration: Option<&LineRegistration>,
) -> Option<RegistrationFailureWire> {
    if status != AccountStatusWire::Failed {
        return None;
    }
    let (AccountStatus::Line(LineState::Active), Some(LineRegistration::Failed(fault))) =
        (account, registration)
    else {
        return None;
    };
    let reason = reason(fault)?;
    Some(RegistrationFailureWire {
        reason,
        status: fault.status,
        text: fault.text.clone(),
    })
}

fn reason(fault: &RegistrationFault) -> Option<RegistrationReasonWire> {
    match fault.kind {
        FaultKind::Credentials => Some(RegistrationReasonWire::Credentials),
        FaultKind::Forbidden => Some(RegistrationReasonWire::Forbidden),
        FaultKind::Limit => Some(RegistrationReasonWire::Limit),
        FaultKind::NotFound => Some(RegistrationReasonWire::NotFound),
        FaultKind::Tls => Some(RegistrationReasonWire::Tls),
        FaultKind::Server => Some(RegistrationReasonWire::Server),
        FaultKind::Other => Some(RegistrationReasonWire::Other),
        FaultKind::Network => None,
    }
}

fn manual_aor(details: &ManualDetails) -> String {
    if details.domain.contains(':') {
        format!("sip:{}@[{}]", details.username, details.domain)
    } else {
        format!("sip:{}@{}", details.username, details.domain)
    }
}

fn manual_details(details: &ManualDetails) -> ManualDetailsWire {
    ManualDetailsWire {
        display_name: details.display_name.clone(),
        username: details.username.clone(),
        auth_user: details.auth_user.clone(),
        domain: details.domain.clone(),
        port: details.port,
        transport: details.transport,
        srtp: details.srtp,
    }
}

pub(crate) fn status(
    status: &AccountStatus,
    registration: Option<&LineRegistration>,
) -> AccountStatusWire {
    match status {
        AccountStatus::DisabledByPolicy => AccountStatusWire::OffByPolicy,
        AccountStatus::Line(LineState::Pending) => AccountStatusWire::Registering,
        AccountStatus::Line(LineState::Paused) => AccountStatusWire::WaitingNetwork,
        AccountStatus::Line(LineState::Active) => match registration {
            Some(LineRegistration::Registered) => AccountStatusWire::Registered,
            Some(LineRegistration::Registering | LineRegistration::Unregistered) | None => {
                AccountStatusWire::Registering
            }
            Some(LineRegistration::Failed(fault)) if fault.kind == FaultKind::Network => {
                AccountStatusWire::WaitingNetwork
            }
            Some(LineRegistration::Failed(_)) => AccountStatusWire::Failed,
        },
        AccountStatus::Line(
            LineState::NeedsUpdate(_)
            | LineState::NoCredentials
            | LineState::Refused { .. }
            | LineState::Failed(_),
        ) => AccountStatusWire::Failed,
    }
}

pub(crate) fn audio(snapshot: &AudioSnapshot) -> AudioWire {
    AudioWire {
        available: snapshot.available,
        inputs: devices(&snapshot.inputs),
        outputs: devices(&snapshot.outputs),
        capture: role(&snapshot.capture),
        playback: role(&snapshot.playback),
        ring: role(&snapshot.ring),
    }
}

fn devices(listed: &[ListedDevice]) -> Vec<DeviceWire> {
    listed
        .iter()
        .map(|device| DeviceWire {
            id: device.id.as_str().to_owned(),
            name: device.name.clone(),
        })
        .collect()
}

fn role(state: &RoleState) -> RoleWire {
    RoleWire {
        choice: match &state.choice {
            DeviceChoice::Device(id) => id.as_str().to_owned(),
            _ => DEFAULT_ROLE.to_owned(),
        },
        active: state.active.as_ref().map(|id| id.as_str().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use hail_core::auth::StoreUnavailable;
    use hail_proto::tolerant::UpdateReason;

    use super::*;

    fn failed(kind: FaultKind, status: Option<u16>, text: Option<&str>) -> LineRegistration {
        LineRegistration::Failed(RegistrationFault {
            kind,
            status,
            text: text.map(str::to_owned),
        })
    }

    fn failure_of(
        account: AccountStatus,
        registration: Option<LineRegistration>,
    ) -> (AccountStatusWire, Option<RegistrationFailureWire>) {
        let wire = status(&account, registration.as_ref());
        (
            wire,
            registration_failure(&account, wire, registration.as_ref()),
        )
    }

    #[test]
    fn a_refused_registration_carries_its_reason_and_reply() {
        let active = AccountStatus::Line(LineState::Active);
        let (wire, failure) = failure_of(
            active.clone(),
            Some(failed(
                FaultKind::Forbidden,
                Some(403),
                Some("403 Forbidden"),
            )),
        );
        assert_eq!(wire, AccountStatusWire::Failed);
        assert_eq!(
            failure,
            Some(RegistrationFailureWire {
                reason: RegistrationReasonWire::Forbidden,
                status: Some(403),
                text: Some("403 Forbidden".to_owned()),
            })
        );
        let (_, tls) = failure_of(active, Some(failed(FaultKind::Tls, None, None)));
        assert_eq!(
            tls.map(|failure| failure.reason),
            Some(RegistrationReasonWire::Tls)
        );
    }

    #[test]
    fn no_reason_travels_unless_the_sip_registration_failed() {
        let active = AccountStatus::Line(LineState::Active);
        let (wire, failure) =
            failure_of(active.clone(), Some(failed(FaultKind::Network, None, None)));
        assert_eq!((wire, failure), (AccountStatusWire::WaitingNetwork, None));
        let (wire, failure) = failure_of(active, Some(LineRegistration::Registered));
        assert_eq!((wire, failure), (AccountStatusWire::Registered, None));
        let (wire, failure) = failure_of(
            AccountStatus::Line(LineState::NoCredentials),
            Some(failed(
                FaultKind::Forbidden,
                Some(403),
                Some("403 Forbidden"),
            )),
        );
        assert_eq!((wire, failure), (AccountStatusWire::Failed, None));
    }

    #[test]
    fn line_states_and_registrations_map_to_one_status() {
        use AccountStatusWire as Wire;
        let active = AccountStatus::Line(LineState::Active);
        let cases = [
            (
                active.clone(),
                Some(LineRegistration::Registered),
                Wire::Registered,
            ),
            (active.clone(), None, Wire::Registering),
            (
                active.clone(),
                Some(failed(FaultKind::Network, None, None)),
                Wire::WaitingNetwork,
            ),
            (
                active.clone(),
                Some(failed(
                    FaultKind::Credentials,
                    Some(401),
                    Some("401 Unauthorized"),
                )),
                Wire::Failed,
            ),
            (
                active.clone(),
                Some(LineRegistration::Unregistered),
                Wire::Registering,
            ),
            (
                active,
                Some(failed(FaultKind::Other, None, None)),
                Wire::Failed,
            ),
            (
                AccountStatus::Line(LineState::Pending),
                None,
                Wire::Registering,
            ),
            (
                AccountStatus::Line(LineState::Paused),
                None,
                Wire::WaitingNetwork,
            ),
            (
                AccountStatus::Line(LineState::NoCredentials),
                None,
                Wire::Failed,
            ),
            (
                AccountStatus::Line(LineState::NeedsUpdate(UpdateReason::Malformed)),
                None,
                Wire::Failed,
            ),
            (AccountStatus::DisabledByPolicy, None, Wire::OffByPolicy),
        ];
        for (status_in, registration, expected) in cases {
            assert_eq!(
                status(&status_in, registration.as_ref()),
                expected,
                "{status_in:?}"
            );
        }
    }

    #[test]
    fn only_an_explicit_permission_opens_manual_accounts() {
        assert_eq!(policy(&ManualAccess::Standalone), ManualPolicyWire::Allow);
        assert_eq!(policy(&ManualAccess::Allow), ManualPolicyWire::Allow);
        assert_eq!(
            policy(&ManualAccess::AllowDomains(Vec::new())),
            ManualPolicyWire::AllowDomains
        );
        assert_eq!(policy(&ManualAccess::ViewOnly), ManualPolicyWire::ViewOnly);
        for closed in [
            ManualAccess::Unresolved,
            ManualAccess::Pending,
            ManualAccess::Deny,
        ] {
            assert_eq!(policy(&closed), ManualPolicyWire::Deny);
        }
    }

    #[test]
    fn only_an_ephemeral_store_carries_a_reason() {
        let ephemeral = secret_store(Backend::Ephemeral {
            reason: StoreUnavailable::MissingEntitlement,
        });
        assert_eq!(ephemeral.backend, SecretBackendWire::Ephemeral);
        assert_eq!(ephemeral.reason.as_deref(), Some("missing_entitlement"));
        let login = secret_store(Backend::LoginKeychain);
        assert_eq!(login.backend, SecretBackendWire::LoginKeychain);
        assert_eq!(login.reason, None);
    }
}
