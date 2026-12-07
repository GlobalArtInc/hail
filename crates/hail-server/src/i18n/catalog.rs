use std::collections::{BTreeMap, BTreeSet};

use super::{Key, Locale};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CatalogError {
    #[error("the `{locale}` catalog is not a JSON object of strings: {reason}")]
    Parse {
        locale: &'static str,
        reason: String,
    },
    #[error("the `{locale}` catalog lacks the key `{key}`")]
    Missing {
        locale: &'static str,
        key: &'static str,
    },
    #[error("the `{locale}` catalog has the unknown key `{key}`")]
    Unknown { locale: &'static str, key: String },
    #[error("the `{locale}` text for `{key}` is empty or has a malformed placeholder")]
    Malformed {
        locale: &'static str,
        key: &'static str,
    },
    #[error("the `{locale}` text for `{key}` uses different placeholders than the reference")]
    Placeholders {
        locale: &'static str,
        key: &'static str,
    },
}

#[derive(Debug)]
pub struct Catalog {
    entries: Vec<String>,
}

fn placeholders(template: &str) -> Option<BTreeSet<&str>> {
    let mut found = BTreeSet::new();
    let mut rest = template;
    while let Some(position) = rest.find(['{', '}']) {
        if rest.as_bytes()[position] == b'}' {
            return None;
        }
        let after = &rest[position + 1..];
        let end = after.find('}')?;
        let name = &after[..end];
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            return None;
        }
        found.insert(name);
        rest = &after[end + 1..];
    }
    Some(found)
}

impl Catalog {
    pub fn parse(
        locale: Locale,
        source: &str,
        reference: Option<&Catalog>,
    ) -> Result<Catalog, CatalogError> {
        let tag = locale.tag();
        let mut texts: BTreeMap<String, String> =
            serde_json::from_str(source).map_err(|error| CatalogError::Parse {
                locale: tag,
                reason: error.to_string(),
            })?;
        let mut entries = Vec::with_capacity(Key::ALL.len());
        for key in Key::ALL {
            let Some(text) = texts.remove(key.id()) else {
                let Some(reference) = reference else {
                    return Err(CatalogError::Missing {
                        locale: tag,
                        key: key.id(),
                    });
                };
                entries.push(reference.get(*key).to_owned());
                continue;
            };
            let own = placeholders(&text).filter(|_| !text.trim().is_empty());
            let Some(own) = own else {
                return Err(CatalogError::Malformed {
                    locale: tag,
                    key: key.id(),
                });
            };
            if let Some(reference) = reference
                && placeholders(reference.get(*key)).as_ref() != Some(&own)
            {
                return Err(CatalogError::Placeholders {
                    locale: tag,
                    key: key.id(),
                });
            }
            entries.push(text);
        }
        if let Some(unknown) = texts.into_keys().next() {
            return Err(CatalogError::Unknown {
                locale: tag,
                key: unknown,
            });
        }
        Ok(Catalog { entries })
    }

    pub fn get(&self, key: Key) -> &str {
        &self.entries[key.index()]
    }

    pub fn render(&self, key: Key, params: &[(&str, &str)]) -> String {
        let template = self.get(key);
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else {
                out.push_str(&rest[start..]);
                return out;
            };
            let name = &after[..end];
            match params.iter().find(|(candidate, _)| *candidate == name) {
                Some((_, value)) => out.push_str(value),
                None => out.push_str(&rest[start..start + end + 2]),
            }
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn complete() -> BTreeMap<String, String> {
        Key::ALL
            .iter()
            .map(|key| (key.id().to_owned(), format!("text for {}", key.id())))
            .collect()
    }

    fn encode(entries: &BTreeMap<String, String>) -> String {
        serde_json::to_string(entries).unwrap()
    }

    #[test]
    fn a_missing_key_is_refused() {
        let mut entries = complete();
        entries.remove(Key::PolicyReused.id());
        assert_eq!(
            Catalog::parse(Locale::Ru, &encode(&entries), None).unwrap_err(),
            CatalogError::Missing {
                locale: "ru",
                key: Key::PolicyReused.id()
            }
        );
    }

    #[test]
    fn a_key_missing_from_a_language_falls_back_to_the_reference_text() {
        let reference = Catalog::parse(Locale::En, &encode(&complete()), None).unwrap();
        let mut entries = complete();
        entries.remove(Key::PolicyReused.id());
        entries.insert(Key::PageBusy.id().to_owned(), "own text".to_owned());
        let catalog = Catalog::parse(Locale::Ru, &encode(&entries), Some(&reference)).unwrap();
        assert_eq!(
            catalog.get(Key::PolicyReused),
            format!("text for {}", Key::PolicyReused.id())
        );
        assert_eq!(catalog.get(Key::PageBusy), "own text");
    }

    #[test]
    fn an_unknown_key_or_a_malformed_file_is_refused() {
        let mut entries = complete();
        entries.insert("signin.extra".to_owned(), "x".to_owned());
        assert!(matches!(
            Catalog::parse(Locale::Ru, &encode(&entries), None),
            Err(CatalogError::Unknown { .. })
        ));
        assert!(matches!(
            Catalog::parse(Locale::Ru, "[1]", None),
            Err(CatalogError::Parse { .. })
        ));
    }

    #[test]
    fn empty_texts_and_broken_placeholders_are_refused() {
        for bad in ["", "  ", "a {oops", "a } b", "a {} b", "a {Upper} b"] {
            let mut entries = complete();
            entries.insert(Key::PageBusy.id().to_owned(), bad.to_owned());
            assert!(
                matches!(
                    Catalog::parse(Locale::Ru, &encode(&entries), None),
                    Err(CatalogError::Malformed { .. })
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn placeholders_must_match_the_reference() {
        let mut reference = complete();
        reference.insert(
            Key::PolicyTooShort.id().to_owned(),
            "at least {min}".to_owned(),
        );
        let reference = Catalog::parse(Locale::En, &encode(&reference), None).unwrap();
        for bad in ["no number", "at least {max}", "{min} and {max}"] {
            let mut entries = complete();
            entries.insert(Key::PolicyTooShort.id().to_owned(), bad.to_owned());
            assert!(
                matches!(
                    Catalog::parse(Locale::Ru, &encode(&entries), Some(&reference)),
                    Err(CatalogError::Placeholders { .. })
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn rendering_substitutes_once_and_keeps_unknown_names() {
        let mut entries = complete();
        entries.insert(
            Key::PolicyTooShort.id().to_owned(),
            "min {min}, again {min}, other {other}".to_owned(),
        );
        let catalog = Catalog::parse(Locale::En, &encode(&entries), None).unwrap();
        assert_eq!(
            catalog.render(Key::PolicyTooShort, &[("min", "{min}")]),
            "min {min}, again {min}, other {other}"
        );
        assert_eq!(
            catalog.render(Key::PolicyTooShort, &[("min", "8")]),
            "min 8, again 8, other {other}"
        );
    }
}
