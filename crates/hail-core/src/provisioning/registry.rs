use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Debug, Clone, Default)]
pub(crate) struct Registry {
    epochs: Arc<Mutex<BTreeMap<String, u64>>>,
}

pub(crate) struct Claim {
    registry: Registry,
    issuer: String,
    epoch: u64,
}

impl Registry {
    fn epochs(&self) -> MutexGuard<'_, BTreeMap<String, u64>> {
        self.epochs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn claim(&self, issuer: &str) -> Claim {
        let mut epochs = self.epochs();
        let epoch = epochs.get(issuer).map_or(0, |epoch| epoch.wrapping_add(1));
        epochs.insert(issuer.to_owned(), epoch);
        Claim {
            registry: self.clone(),
            issuer: issuer.to_owned(),
            epoch,
        }
    }
}

impl Claim {
    pub(crate) fn current(&self) -> bool {
        self.registry.epochs().get(&self.issuer) == Some(&self.epoch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_claim_on_the_same_issuer_supersedes_the_older_one() {
        let registry = Registry::default();
        let older = registry.claim("https://a.example");
        let other = registry.claim("https://b.example");
        assert!(older.current());
        let newer = registry.claim("https://a.example");
        assert!(!older.current());
        assert!(newer.current());
        assert!(other.current());
    }
}
