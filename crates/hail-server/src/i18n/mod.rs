mod catalog;
mod keys;
mod negotiate;

use std::sync::OnceLock;

use axum::http::{HeaderMap, HeaderValue, header};

pub use catalog::{Catalog, CatalogError};
pub use keys::Key;
pub use negotiate::negotiate;

pub const MAX_HEADER_BYTES: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Locale {
    #[default]
    En,
    Ru,
}

impl Locale {
    pub const ALL: [Locale; 2] = [Locale::En, Locale::Ru];

    pub fn tag(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::Ru => "ru",
        }
    }

    pub fn header_value(self) -> HeaderValue {
        HeaderValue::from_static(self.tag())
    }

    fn index(self) -> usize {
        match self {
            Locale::En => 0,
            Locale::Ru => 1,
        }
    }

    fn source(self) -> &'static str {
        match self {
            Locale::En => include_str!("../../locales/en.json"),
            Locale::Ru => include_str!("../../locales/ru.json"),
        }
    }

    pub fn from_headers(headers: &HeaderMap) -> Locale {
        let mut joined = String::new();
        for value in headers.get_all(header::ACCEPT_LANGUAGE) {
            let Ok(text) = value.to_str() else {
                continue;
            };
            if !joined.is_empty() {
                joined.push(',');
            }
            joined.push_str(text);
            if joined.len() > MAX_HEADER_BYTES {
                return Locale::default();
            }
        }
        if joined.is_empty() {
            return Locale::default();
        }
        negotiate(&joined)
    }
}

pub fn mark_localized(headers: &mut HeaderMap, locale: Locale) {
    headers.insert(header::CONTENT_LANGUAGE, locale.header_value());
    headers.append(header::VARY, HeaderValue::from_static("accept-language"));
}

struct Catalogs {
    by_locale: Vec<Catalog>,
}

fn load() -> Result<Catalogs, CatalogError> {
    let english = Catalog::parse(Locale::En, Locale::En.source(), None)?;
    let mut by_locale = Vec::with_capacity(Locale::ALL.len());
    for locale in Locale::ALL {
        by_locale.push(Catalog::parse(locale, locale.source(), Some(&english))?);
    }
    Ok(Catalogs { by_locale })
}

fn catalogs() -> &'static Result<Catalogs, CatalogError> {
    static CATALOGS: OnceLock<Result<Catalogs, CatalogError>> = OnceLock::new();
    CATALOGS.get_or_init(load)
}

pub fn verify() -> Result<(), CatalogError> {
    match catalogs() {
        Ok(_) => Ok(()),
        Err(error) => Err(error.clone()),
    }
}

pub fn render(locale: Locale, key: Key, params: &[(&str, &str)]) -> String {
    match catalogs() {
        Ok(catalogs) => catalogs.by_locale[locale.index()].render(key, params),
        Err(_) => key.id().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn headers(values: &[&str]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for value in values {
            map.append(
                header::ACCEPT_LANGUAGE,
                HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    #[test]
    fn the_embedded_catalogs_are_complete_and_agree() {
        verify().unwrap();
        for locale in Locale::ALL {
            for key in Key::ALL {
                assert!(!render(locale, *key, &[]).is_empty(), "{locale:?} {key:?}");
            }
        }
    }

    #[test]
    fn the_locales_answer_with_their_own_texts() {
        assert_eq!(render(Locale::En, Key::FieldPassword, &[]), "Password");
        assert_eq!(render(Locale::Ru, Key::FieldPassword, &[]), "Пароль");
        for key in Key::ALL {
            if matches!(key, Key::ClientUnknown) {
                continue;
            }
            assert_ne!(
                render(
                    Locale::En,
                    *key,
                    &[("client", "x"), ("min", "1"), ("max", "2")]
                ),
                render(
                    Locale::Ru,
                    *key,
                    &[("client", "x"), ("min", "1"), ("max", "2")]
                ),
                "{key:?} is not translated"
            );
        }
    }

    #[test]
    fn parameters_reach_every_placeholder() {
        for locale in Locale::ALL {
            let min = render(locale, Key::PolicyTooShort, &[("min", "12")]);
            let max = render(locale, Key::PolicyTooLong, &[("max", "256")]);
            assert!(min.contains("12") && !min.contains('{'), "{min}");
            assert!(max.contains("256") && !max.contains('{'), "{max}");
            let page = render(locale, Key::PageContinueTo, &[("client", "Hail")]);
            assert!(page.contains("Hail") && !page.contains('{'), "{page}");
        }
    }

    #[test]
    fn the_request_headers_choose_the_locale() {
        assert_eq!(Locale::from_headers(&HeaderMap::new()), Locale::En);
        assert_eq!(
            Locale::from_headers(&headers(&["ru-RU,ru;q=0.9"])),
            Locale::Ru
        );
        assert_eq!(
            Locale::from_headers(&headers(&["en;q=0.1", "ru;q=0.8"])),
            Locale::Ru
        );
    }

    #[test]
    fn unreadable_or_oversized_headers_fall_back_to_english() {
        let mut map = HeaderMap::new();
        map.insert(
            header::ACCEPT_LANGUAGE,
            HeaderValue::from_bytes(b"ru\xff").unwrap(),
        );
        assert_eq!(Locale::from_headers(&map), Locale::En);
        let exact = format!("{}ru", " ".repeat(MAX_HEADER_BYTES - 2));
        assert_eq!(exact.len(), MAX_HEADER_BYTES);
        assert_eq!(Locale::from_headers(&headers(&[&exact])), Locale::Ru);
        let over = format!("{}ru", " ".repeat(MAX_HEADER_BYTES - 1));
        assert_eq!(Locale::from_headers(&headers(&[&over])), Locale::En);
    }
}
