use crate::auth::secrets::ACCOUNT_HASH_LEN;
use crate::auth::{SecretKey, SecretKind, SecretStoreError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Account(String);

impl Account {
    pub(crate) fn of(key: &SecretKey) -> Result<Account, SecretStoreError> {
        Account::checked(key.kind(), key.account())
    }

    fn checked(kind: SecretKind, account: String) -> Result<Account, SecretStoreError> {
        if is_opaque(kind, &account) {
            Ok(Account(account))
        } else {
            Err(SecretStoreError::Failed(
                "the secret key does not map to an opaque account",
            ))
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_opaque(kind: SecretKind, account: &str) -> bool {
    let Some((name, hash)) = account.split_once('.') else {
        return false;
    };
    name == kind.as_str()
        && hash.len() == ACCOUNT_HASH_LEN
        && hash
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use hail_proto::discovery::Issuer;

    use super::*;

    fn issuer(text: &str) -> Issuer {
        text.parse().unwrap()
    }

    #[test]
    fn accounts_are_pinned_so_stored_secrets_stay_reachable() {
        let issuer = issuer("https://hail.example.com");
        assert_eq!(
            SecretKey::new(SecretKind::RefreshToken, &issuer).account(),
            "refresh_token.54fba3f2706dd7e3d4080028ef694aaf"
        );
        assert_eq!(
            SecretKey::sip_password(&issuer, "account-1").account(),
            "sip_password.ee801d36a3a15a56157d24acec0ab10a"
        );
    }

    #[test]
    fn accounts_hide_the_issuer_and_the_subject() {
        let issuer = issuer("https://pbx.corp.example:8443/tenant");
        for key in [
            SecretKey::new(SecretKind::RefreshToken, &issuer),
            SecretKey::new(SecretKind::DeviceId, &issuer),
            SecretKey::sip_password(&issuer, "alice@corp.example"),
        ] {
            let account = Account::of(&key).unwrap();
            let text = account.as_str();
            assert!(text.starts_with(key.kind().as_str()));
            for leak in [
                "pbx", "corp", "example", "8443", "tenant", "alice", ":", "/", " ", "@",
            ] {
                assert!(!text.contains(leak), "{leak} leaked into {text}");
            }
        }
    }

    #[test]
    fn accounts_separate_kinds_issuers_and_subjects() {
        let first = issuer("https://one.example");
        let second = issuer("https://two.example");
        let accounts = [
            SecretKey::new(SecretKind::RefreshToken, &first).account(),
            SecretKey::new(SecretKind::DeviceId, &first).account(),
            SecretKey::new(SecretKind::SipPassword, &first).account(),
            SecretKey::sip_password(&first, "").account(),
            SecretKey::sip_password(&first, "a").account(),
            SecretKey::sip_password(&second, "a").account(),
            SecretKey::new(SecretKind::RefreshToken, &second).account(),
        ];
        for (index, account) in accounts.iter().enumerate() {
            assert!(!accounts[index + 1..].contains(account), "{account}");
        }
        let suffix = |account: &str| account.split_once('.').unwrap().1.to_owned();
        assert_eq!(suffix(&accounts[0]), suffix(&accounts[1]));
        assert_ne!(suffix(&accounts[2]), suffix(&accounts[3]));
    }

    fn every_kind() -> [SecretKind; 4] {
        let kinds = [
            SecretKind::RefreshToken,
            SecretKind::DeviceId,
            SecretKind::SipPassword,
            SecretKind::ManualPassword,
        ];
        for kind in kinds {
            match kind {
                SecretKind::RefreshToken
                | SecretKind::DeviceId
                | SecretKind::SipPassword
                | SecretKind::ManualPassword => {}
            }
        }
        kinds
    }

    #[test]
    fn only_the_kind_of_the_key_and_a_hash_pass_the_backend_guard() {
        let hash = "0123456789abcdef0123456789abcdef";
        for kind in every_kind() {
            let account = format!("{}.{hash}", kind.as_str());
            assert_eq!(
                Account::checked(kind, account.clone()).unwrap().as_str(),
                account
            );
            for other in every_kind().into_iter().filter(|other| *other != kind) {
                assert_eq!(
                    Account::checked(other, account.clone()),
                    Err(SecretStoreError::Failed(
                        "the secret key does not map to an opaque account"
                    )),
                    "{account}"
                );
            }
        }
        for account in [
            String::new(),
            hash.to_owned(),
            format!("token.{hash}"),
            format!("refresh_token.{}", &hash[1..]),
            format!("refresh_token.{hash}0"),
            format!("refresh_token.{}", hash.to_uppercase()),
            format!("refresh_token.{}g", &hash[1..]),
            "refresh_token.hail.example.com".to_owned(),
            "refresh_token https://hail.example.com".to_owned(),
            "refresh_token:hail.example.com/0123456789abcdef".to_owned(),
            format!("refresh_token.{}/{}", &hash[..16], &hash[17..]),
        ] {
            assert_eq!(
                Account::checked(SecretKind::RefreshToken, account.clone()),
                Err(SecretStoreError::Failed(
                    "the secret key does not map to an opaque account"
                )),
                "{account}"
            );
        }
    }
}
