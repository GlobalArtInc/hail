use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

pub const DEFAULT_MIN_CHARS: usize = 12;
pub const DEFAULT_MAX_BYTES: usize = 1024;

pub fn normalize_username(input: &str) -> String {
    let composed: String = input.nfkc().collect();
    composed.trim().to_lowercase().nfkc().collect()
}

pub fn normalize_password(input: &str) -> Zeroizing<String> {
    let mut normalized = Zeroizing::new(String::with_capacity(input.len() * 3 + 16));
    normalized.extend(input.nfkc());
    normalized
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasswordPolicy {
    pub min_chars: usize,
    pub max_bytes: usize,
}

impl Default for PasswordPolicy {
    fn default() -> PasswordPolicy {
        PasswordPolicy {
            min_chars: DEFAULT_MIN_CHARS,
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyViolation {
    TooLong,
    Blank,
    TooShort,
    MatchesUsername,
    Reused,
}

impl PolicyViolation {
    pub fn label(self) -> &'static str {
        match self {
            PolicyViolation::TooLong => "too_long",
            PolicyViolation::Blank => "blank",
            PolicyViolation::TooShort => "too_short",
            PolicyViolation::MatchesUsername => "matches_username",
            PolicyViolation::Reused => "reused",
        }
    }
}

impl PasswordPolicy {
    pub fn fits(&self, password: &str) -> bool {
        password.len() <= self.max_bytes
    }

    pub fn check(&self, password: &str, username: &str) -> Result<(), PolicyViolation> {
        if !self.fits(password) {
            return Err(PolicyViolation::TooLong);
        }
        if password.trim().is_empty() {
            return Err(PolicyViolation::Blank);
        }
        if password.chars().count() < self.min_chars {
            return Err(PolicyViolation::TooShort);
        }
        if normalize_username(password) == normalize_username(username) {
            return Err(PolicyViolation::MatchesUsername);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_names_are_width_and_case_folded_and_trimmed() {
        assert_eq!(normalize_username("  Ada@Example.COM "), "ada@example.com");
        assert_eq!(
            normalize_username("\u{ff21}\u{ff24}\u{ff21}@example.com"),
            "ada@example.com"
        );
        assert_eq!(normalize_username("\u{3000}ada\u{3000}"), "ada");
        for input in ["\u{130}stanbul", "Stra\u{df}e", "e\u{301}cole"] {
            let once = normalize_username(input);
            assert_eq!(normalize_username(&once), once);
        }
    }

    #[test]
    fn passwords_are_compared_in_nfkc_form_with_their_case_kept() {
        assert_eq!(unicode_normalization::UNICODE_VERSION, (18, 0, 0));
        let composed = normalize_password("caf\u{e9} cr\u{e8}me br\u{fb}l\u{e9}e");
        let decomposed = normalize_password("cafe\u{301} cre\u{300}me bru\u{302}le\u{301}e");
        assert_eq!(*composed, *decomposed);
        assert_eq!(
            *normalize_password("\u{ff30}\u{ff41}\u{ff53}\u{ff53}"),
            "Pass"
        );
        assert_eq!(*normalize_password("\u{fb01}ne"), "fine");
        assert_eq!(*normalize_password("Secret"), "Secret");
        assert_eq!(normalize_password("\u{fdfa}").len(), 33);
    }

    #[test]
    fn each_rule_rejects_its_case_and_accepts_the_boundary() {
        let policy = PasswordPolicy::default();
        let user = "ada@example.com";
        assert_eq!(
            policy.check("abcdefghijk", user),
            Err(PolicyViolation::TooShort)
        );
        assert_eq!(policy.check("abcdefghijkl", user), Ok(()));
        assert_eq!(policy.check("\u{1f511}".repeat(12).as_str(), user), Ok(()));
        assert_eq!(
            policy.check(&" ".repeat(20), user),
            Err(PolicyViolation::Blank)
        );
        assert_eq!(policy.check("", user), Err(PolicyViolation::Blank));
        assert_eq!(
            policy.check(" ADA@Example.com", user),
            Err(PolicyViolation::MatchesUsername)
        );
        assert_eq!(policy.check(&"a".repeat(1024), user), Ok(()));
        assert_eq!(
            policy.check(&"a".repeat(1025), user),
            Err(PolicyViolation::TooLong)
        );
    }
}
