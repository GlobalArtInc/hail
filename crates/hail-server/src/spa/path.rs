pub const CONSOLE_ROOT: &str = "/console";
pub const CONSOLE_PREFIX: &str = "/console/";
const HASHED_DIRECTORY: &str = "assets";
const RESERVED: [&str; 5] = ["sign-in", "callback", "sign-out", "session", "api"];

#[derive(Debug, PartialEq, Eq)]
pub enum Target<'a> {
    File(&'a str),
    App,
    Missing,
}

fn allowed(byte: u8) -> bool {
    byte.is_ascii_graphic() && byte != b'%' && byte != b'\\'
}

fn plain_segment(segment: &str) -> bool {
    !segment.is_empty() && !segment.starts_with('.')
}

pub fn classify(path: &str) -> Target<'_> {
    if path == CONSOLE_ROOT || path == CONSOLE_PREFIX {
        return Target::App;
    }
    let Some(rest) = path.strip_prefix(CONSOLE_PREFIX) else {
        return Target::Missing;
    };
    let (rest, trailing_slash) = match rest.strip_suffix('/') {
        Some(stripped) => (stripped, true),
        None => (rest, false),
    };
    if !rest.bytes().all(allowed) || !rest.split('/').all(plain_segment) {
        return Target::Missing;
    }
    let first = rest.split('/').next().unwrap_or(rest);
    if RESERVED.contains(&first) {
        return Target::Missing;
    }
    let last = rest.rsplit('/').next().unwrap_or(rest);
    if last.contains('.') {
        return if trailing_slash {
            Target::Missing
        } else {
            Target::File(rest)
        };
    }
    if first == HASHED_DIRECTORY {
        return Target::Missing;
    }
    Target::App
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_root_and_extensionless_paths_are_the_app() {
        assert_eq!(classify("/console"), Target::App);
        assert_eq!(classify("/console/"), Target::App);
        assert_eq!(classify("/console/users/0190a1b2"), Target::App);
    }

    #[test]
    fn one_trailing_slash_still_reaches_the_app() {
        assert_eq!(classify("/console/users/"), Target::App);
        assert_eq!(classify("/console/users/0190a1b2/"), Target::App);
        for path in [
            "/console/users//",
            "/console//",
            "/console/index.html/",
            "/console/assets/index-CK8CmeNq.js/",
            "/console/assets/",
            "/console/sign-in/",
            "/console/callback/",
        ] {
            assert_eq!(classify(path), Target::Missing, "{path}");
        }
    }

    #[test]
    fn paths_with_an_extension_are_files() {
        assert_eq!(classify("/console/index.html"), Target::File("index.html"));
        assert_eq!(
            classify("/console/assets/index-CK8CmeNq.js"),
            Target::File("assets/index-CK8CmeNq.js")
        );
    }

    #[test]
    fn reserved_paths_and_the_hashed_directory_are_never_the_app() {
        for path in [
            "/console/sign-in",
            "/console/callback",
            "/console/sign-out",
            "/console/session",
            "/console/api/v1/admin/session",
            "/console/sign-in/x",
            "/console/assets",
            "/console/assets/missing",
        ] {
            assert_eq!(classify(path), Target::Missing, "{path}");
        }
    }

    #[test]
    fn paths_outside_the_prefix_are_missing() {
        for path in ["/", "/consoles", "/consolex/a", "/api/v1/admin/session", ""] {
            assert_eq!(classify(path), Target::Missing, "{path}");
        }
    }

    #[test]
    fn traversal_and_encoded_forms_are_missing() {
        for path in [
            "/console/..",
            "/console/../metrics",
            "/console/assets/../index.html",
            "/console/./index.html",
            "/console/.env",
            "/console//index.html",
            "/console/%2e%2e/index.html",
            "/console/%2E%2E%2Fsecret",
            "/console/assets%2f..%2findex.html",
            "/console/assets\\..\\index.html",
            "/console/index.html\0.js",
            "/console/index.html%00",
            "/console/a b",
            "/console/caf\u{e9}",
        ] {
            assert_eq!(classify(path), Target::Missing, "{path:?}");
        }
    }
}
