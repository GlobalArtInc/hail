use std::net::{Ipv4Addr, Ipv6Addr};

use hail_proto::profile::{ManualAccounts as Mode, Policy};

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ManualAccess {
    Unresolved,
    Standalone,
    Pending,
    Allow,
    Deny,
    AllowDomains(Vec<String>),
    ViewOnly,
}

impl ManualAccess {
    pub(crate) fn from_policy(policy: &Policy) -> ManualAccess {
        match policy.manual_accounts {
            None | Some(Mode::Allow) => ManualAccess::Allow,
            Some(Mode::Deny) => ManualAccess::Deny,
            Some(Mode::ViewOnly) => ManualAccess::ViewOnly,
            Some(Mode::AllowDomains) => {
                let mut domains: Vec<String> = Vec::new();
                for domain in policy
                    .manual_account_domains
                    .iter()
                    .filter_map(|entry| normalized(entry))
                {
                    if !domains.contains(&domain) {
                        domains.push(domain);
                    }
                }
                ManualAccess::AllowDomains(domains)
            }
        }
    }

    pub fn permits(&self, domain: &str) -> bool {
        match self {
            ManualAccess::Standalone | ManualAccess::Allow | ManualAccess::ViewOnly => true,
            ManualAccess::Unresolved | ManualAccess::Pending | ManualAccess::Deny => false,
            ManualAccess::AllowDomains(domains) => domains
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(domain)),
        }
    }

    pub fn permits_changes(&self, domain: &str) -> bool {
        *self != ManualAccess::ViewOnly && self.permits(domain)
    }
}

fn normalized(entry: &str) -> Option<String> {
    let domain = entry.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Ok(address) = domain.parse::<Ipv4Addr>() {
        return Some(address.to_string());
    }
    if let Ok(address) = domain.parse::<Ipv6Addr>() {
        return Some(address.to_string());
    }
    (!domain.is_empty()).then_some(domain)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn access(policy: serde_json::Value) -> ManualAccess {
        ManualAccess::from_policy(&serde_json::from_value::<Policy>(policy).unwrap())
    }

    #[test]
    fn absent_key_allows_and_unknown_value_falls_back_to_deny() {
        assert_eq!(access(json!({})), ManualAccess::Allow);
        assert_eq!(
            access(json!({"manual_accounts": "allow"})),
            ManualAccess::Allow
        );
        assert_eq!(
            access(json!({"manual_accounts": "deny"})),
            ManualAccess::Deny
        );
        assert_eq!(
            access(json!({"manual_accounts": "sometimes"})),
            ManualAccess::Deny
        );
    }

    #[test]
    fn domain_list_is_normalised_and_matched_exactly_ignoring_case() {
        let list = access(json!({
            "manual_accounts": "allow_domains",
            "manual_account_domains": [" PBX.Example. ", "pbx.example", "", "other.example"]
        }));
        assert_eq!(
            list,
            ManualAccess::AllowDomains(vec!["pbx.example".to_owned(), "other.example".to_owned()])
        );
        assert!(list.permits("pbx.example"));
        assert!(list.permits("PBX.EXAMPLE"));
        assert!(!list.permits("evil.pbx.example"));
        assert!(!list.permits("example"));
    }

    #[test]
    fn ip_literals_in_the_list_match_the_canonical_form_of_an_account_domain() {
        let list = access(json!({
            "manual_accounts": "allow_domains",
            "manual_account_domains": ["2001:DB8:0:0::1", "192.0.2.7"]
        }));
        assert!(list.permits("2001:db8::1"));
        assert!(list.permits("192.0.2.7"));
        assert!(!list.permits("2001:db8::2"));
    }

    #[test]
    fn view_only_runs_every_account_but_permits_no_change() {
        let view_only = access(json!({
            "manual_accounts": "view_only",
            "manual_account_domains": ["pbx.example"]
        }));
        assert_eq!(view_only, ManualAccess::ViewOnly);
        assert!(view_only.permits("other.example"));
        assert!(!view_only.permits_changes("pbx.example"));
        assert!(ManualAccess::Allow.permits_changes("pbx.example"));
        assert!(!ManualAccess::Deny.permits_changes("pbx.example"));
    }

    #[test]
    fn an_empty_domain_list_permits_nothing_and_only_standalone_and_allow_permit_everything() {
        let empty = access(json!({"manual_accounts": "allow_domains"}));
        assert!(!empty.permits("pbx.example"));
        assert!(ManualAccess::Standalone.permits("pbx.example"));
        assert!(ManualAccess::Allow.permits("pbx.example"));
        for closed in [
            ManualAccess::Unresolved,
            ManualAccess::Pending,
            ManualAccess::Deny,
        ] {
            assert!(!closed.permits("pbx.example"));
        }
    }
}
