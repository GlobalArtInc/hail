use std::collections::{BTreeMap, BTreeSet};

use super::*;

const NOT_YET_TRANSLATED: [Key; 0] = [];

fn keys_of(locale: Locale) -> BTreeSet<String> {
    let texts: BTreeMap<String, String> = serde_json::from_str(locale.source()).unwrap();
    texts.into_keys().collect()
}

fn render_all(locale: Locale) -> Vec<String> {
    let params = [("client", "x"), ("min", "1"), ("max", "2")];
    Key::ALL
        .iter()
        .map(|key| render(locale, *key, &params))
        .collect()
}

#[test]
fn the_locale_table_matches_the_enum() {
    for (position, locale) in Locale::ALL.into_iter().enumerate() {
        assert_eq!(locale.index(), position, "{locale:?}");
    }
    let tags: BTreeSet<&str> = Locale::ALL.into_iter().map(Locale::tag).collect();
    assert_eq!(tags.len(), Locale::ALL.len());
    assert_eq!(Locale::default(), Locale::En);
}

#[test]
fn every_language_has_exactly_the_english_keys() {
    let english = keys_of(Locale::En);
    assert_eq!(
        english,
        Key::ALL.iter().map(|key| key.id().to_owned()).collect()
    );
    for locale in Locale::ALL {
        let own = keys_of(locale);
        let unknown: Vec<&String> = own.difference(&english).collect();
        let missing: Vec<&String> = english
            .iter()
            .filter(|key| {
                !own.contains(*key) && !NOT_YET_TRANSLATED.iter().any(|listed| listed.id() == *key)
            })
            .collect();
        assert!(
            unknown.is_empty() && missing.is_empty(),
            "{locale:?}: unknown {unknown:?}, missing {missing:?}"
        );
    }
}

#[test]
fn every_language_is_translated_and_keeps_its_placeholders() {
    verify().unwrap();
    let english = render_all(Locale::En);
    for locale in Locale::ALL.into_iter().filter(|l| *l != Locale::En) {
        let own = render_all(locale);
        let same = own.iter().zip(&english).filter(|(a, b)| a == b).count();
        assert!(same * 10 < english.len(), "{locale:?}: {same} untranslated");
        assert!(
            own.iter()
                .all(|text| !text.is_empty() && !text.contains('{'))
        );
    }
}

#[test]
fn a_key_missing_from_a_language_shows_the_english_text() {
    let english = Catalog::parse(Locale::En, Locale::En.source(), None).unwrap();
    let mut texts: BTreeMap<String, String> = serde_json::from_str(Locale::De.source()).unwrap();
    texts.remove(Key::FieldPassword.id());
    let source = serde_json::to_string(&texts).unwrap();
    let german = Catalog::parse(Locale::De, &source, Some(&english)).unwrap();
    assert_eq!(german.get(Key::FieldPassword), "Password");
    assert_ne!(
        german.get(Key::FieldUsername),
        english.get(Key::FieldUsername)
    );
}
