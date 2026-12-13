use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use hail_core::provisioning::DeviceFailure;
use hail_proto::device::{DeviceUpdate, HpkeSuite, PushRegistration};
use hail_proto::keys::HpkePublicKey;
use serde_json::Value;

use crate::actor::{Actor, Reply, SessionState, Work};
use crate::config::direct_push_allowed;
use crate::error::ErrorCode;
use crate::request::{PushEnvironment, PushRegister};

const RETRY_DELAYS: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(120),
    Duration::from_secs(600),
];
const LONGEST_RETRY: Duration = RETRY_DELAYS[RETRY_DELAYS.len() - 1];

#[derive(Clone, PartialEq, Eq)]
struct Registration {
    token: String,
    environment: PushEnvironment,
    hpke_public_key: HpkePublicKey,
    model: Option<String>,
    os_version: Option<String>,
}

impl From<PushRegister> for Registration {
    fn from(args: PushRegister) -> Registration {
        Registration {
            token: args.token,
            environment: args.environment,
            hpke_public_key: args.hpke_public_key,
            model: args.model,
            os_version: args.os_version,
        }
    }
}

impl Registration {
    fn update(&self) -> DeviceUpdate {
        DeviceUpdate {
            model: self.model.clone(),
            os_version: self.os_version.clone(),
            push: Some(PushRegistration {
                handle: format!("apns:{}:{}", self.environment.as_str(), self.token),
                hpke_public_key: self.hpke_public_key,
                hpke_suite: HpkeSuite::X25519Sha256Chacha20Poly1305,
            }),
        }
    }
}

impl fmt::Debug for Registration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Registration")
            .field("token", &"[redacted]")
            .field("environment", &self.environment)
            .field("hpke_public_key", &"[redacted]")
            .field("model", &self.model)
            .field("os_version", &self.os_version)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::actor) struct DeviceTarget {
    session: u64,
    registration: Registration,
}

#[derive(Default)]
pub(in crate::actor) struct DeviceSync {
    registration: Option<Registration>,
    sent: Option<DeviceTarget>,
    refused: Option<DeviceTarget>,
    current: Option<DeviceTarget>,
    failures: usize,
    generation: u64,
    in_flight: bool,
    waiting: bool,
}

impl Actor {
    pub(in crate::actor) fn push_register(&mut self, args: PushRegister, reply: Reply) {
        if !args.usable() {
            tracing::warn!("a malformed push registration was refused");
            self.answer(reply, Err(ErrorCode::InvalidArgument));
            return;
        }
        let registration = Registration::from(args);
        if self.device.registration.as_ref() != Some(&registration) {
            self.device.refused = None;
            self.device.registration = Some(registration);
        }
        self.answer(reply, Ok(Value::Null));
        self.sync_device();
    }

    pub(in crate::actor) fn sync_device(&mut self) {
        let wanted = self.wanted_device();
        if wanted == self.device.current {
            return;
        }
        self.device.generation += 1;
        self.device.failures = 0;
        self.device.waiting = false;
        self.device.current = wanted;
        self.send_device();
    }

    pub(in crate::actor) fn device_sent(
        &mut self,
        target: DeviceTarget,
        outcome: Result<(), DeviceFailure>,
    ) {
        self.device.in_flight = false;
        let current = self.device.current.as_ref() == Some(&target);
        match outcome {
            Ok(()) => {
                tracing::info!("push registration sent");
                self.device.sent = Some(target);
            }
            Err(DeviceFailure::Unreachable {
                status,
                retry_after,
            }) => {
                tracing::info!(status, "push registration failed");
                if current {
                    self.retry_device(retry_after);
                    return;
                }
            }
            Err(DeviceFailure::Refused { status }) => {
                tracing::warn!(status, "push registration failed");
                self.device.refused = Some(target);
            }
            Err(DeviceFailure::SessionEnded) => {
                tracing::info!(reason = "session_ended", "push registration failed");
                self.device.refused = Some(target);
            }
        }
        if current {
            self.device.current = None;
        }
        self.resume_device();
    }

    pub(in crate::actor) fn device_retry(&mut self, generation: u64) {
        if generation != self.device.generation || !self.device.waiting {
            return;
        }
        self.device.waiting = false;
        self.resume_device();
    }

    fn wanted_device(&self) -> Option<DeviceTarget> {
        let registration = self.device.registration.as_ref()?;
        let SessionState::SignedIn { issuer, .. } = &self.session else {
            return None;
        };
        let provisioning = self.provisioning.as_ref()?;
        if !direct_push_allowed(&self.direct_push_issuers, issuer.url())
            || !provisioning.snapshot().push_enabled
        {
            return None;
        }
        let target = DeviceTarget {
            session: self.session_epoch,
            registration: registration.clone(),
        };
        let settled = self.device.sent.as_ref() == Some(&target)
            || self.device.refused.as_ref() == Some(&target);
        (!settled).then_some(target)
    }

    fn resume_device(&mut self) {
        if self.wanted_device() != self.device.current {
            self.sync_device();
        } else if !self.device.waiting {
            self.send_device();
        }
    }

    fn send_device(&mut self) {
        if self.device.in_flight {
            return;
        }
        let Some(target) = self.device.current.clone() else {
            return;
        };
        let Some(provisioning) = &self.provisioning else {
            return;
        };
        let updater = provisioning.device();
        self.device.in_flight = true;
        self.work.spawn(async move {
            let outcome = updater.update(&target.registration.update()).await;
            Work::DeviceSent {
                target: Box::new(target),
                outcome,
            }
        });
    }

    fn retry_device(&mut self, retry_after: Option<Duration>) {
        let step = RETRY_DELAYS[self.device.failures.min(RETRY_DELAYS.len() - 1)];
        let delay = step.max(retry_after.unwrap_or_default().min(LONGEST_RETRY));
        self.device.failures = self.device.failures.saturating_add(1);
        self.device.generation += 1;
        self.device.waiting = true;
        let generation = self.device.generation;
        let timer = Arc::clone(&self.provisioning_config.timer);
        let deadline = timer.sleep_until(timer.now() + delay);
        self.work.spawn(async move {
            deadline.await;
            Work::DeviceRetry { generation }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const KEY: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";

    fn registration() -> Registration {
        Registration {
            token: TOKEN.to_owned(),
            environment: PushEnvironment::Production,
            hpke_public_key: KEY.parse().unwrap(),
            model: Some("iPhone16,2".to_owned()),
            os_version: None,
        }
    }

    #[test]
    fn the_update_carries_the_apns_handle_the_key_and_both_device_fields() {
        let body = serde_json::to_value(registration().update()).unwrap();
        assert_eq!(
            body,
            serde_json::json!({
                "model": "iPhone16,2",
                "push": {
                    "handle": format!("apns:production:{TOKEN}"),
                    "hpke_public_key": KEY,
                    "hpke_suite": "x25519-sha256-chacha20poly1305"
                }
            })
        );
    }

    #[test]
    fn no_debug_output_of_a_kept_registration_shows_the_token_or_the_key() {
        let target = DeviceTarget {
            session: 3,
            registration: registration(),
        };
        let printed = format!("{target:?} {target:#?} {:?}", registration());
        for secret in [TOKEN, KEY, "apns:"] {
            assert!(!printed.contains(secret), "{printed}");
        }
        assert!(printed.contains("[redacted]"));
    }
}
