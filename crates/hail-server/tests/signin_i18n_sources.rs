use std::path::{Path, PathBuf};

const SCANNED: &[&str] = &[
    "src/signin/step.rs",
    "src/signin/text.rs",
    "src/signin/hosted.rs",
    "src/signin/password",
    "src/oauth/authorize/page.rs",
    "src/oauth/authorize/words.rs",
];

const LOG_MESSAGES: &[&str] = &[
    "cannot return a sign-in failure reservation",
    "a sign-in failure reservation stays counted: no runtime to return it",
    "the stored password hash cannot be used; reset the password",
    "sign-in attempts for an account are paused after repeated failures",
];

fn files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let mut entries: Vec<_> = std::fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for entry in entries {
            files(&entry, out);
        }
    } else if path.extension().is_some_and(|extension| extension == "rs") {
        out.push(path.to_owned());
    }
}

fn production(source: &str) -> &str {
    source.split("#[cfg(test)]").next().unwrap()
}

fn literals(source: &str) -> Vec<String> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\'' {
            if bytes.get(index + 2) == Some(&b'\'') {
                index += 3;
            } else if bytes.get(index + 1) == Some(&b'\\') && bytes.get(index + 3) == Some(&b'\'') {
                index += 4;
            } else {
                index += 1;
            }
            continue;
        }
        if bytes[index] != b'"' {
            index += 1;
            continue;
        }
        let mut text = String::new();
        index += 1;
        while index < bytes.len() && bytes[index] != b'"' {
            if bytes[index] == b'\\' {
                index += 1;
            }
            text.push(bytes[index.min(bytes.len() - 1)] as char);
            index += 1;
        }
        index += 1;
        found.push(text);
    }
    found
}

fn is_prose(text: &str) -> bool {
    let words = text
        .split_whitespace()
        .filter(|word| word.chars().any(char::is_alphabetic))
        .count();
    let sentence =
        words >= 2 && !text.contains(['<', '{', '}', ';', '=']) && !LOG_MESSAGES.contains(&text);
    let foreign = text.chars().any(|c| !c.is_ascii() && c.is_alphabetic());
    let mut letters = text.chars();
    let title = letters.next().is_some_and(|c| c.is_ascii_uppercase())
        && letters.all(|c| c.is_ascii_lowercase());
    sentence || foreign || title
}

#[test]
fn the_password_method_and_the_sign_in_page_hold_no_user_visible_literal() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sources = Vec::new();
    for path in SCANNED {
        files(&root.join(path), &mut sources);
    }
    assert!(sources.len() >= 8, "{sources:?}");
    let mut offenders = Vec::new();
    for path in sources {
        let source = std::fs::read_to_string(&path).unwrap();
        for text in literals(production(&source)) {
            if is_prose(&text) {
                offenders.push(format!("{}: {text:?}", path.display()));
            }
        }
    }
    assert!(offenders.is_empty(), "{offenders:#?}");
}

#[test]
fn the_scan_recognises_prose_and_lets_identifiers_and_markup_through() {
    for prose in [
        "The email or password is incorrect.",
        "Email",
        "Sign in",
        "Пароль",
        "Hail for desktop",
    ] {
        assert!(is_prose(prose), "{prose}");
    }
    for fine in [
        "username",
        "invalid_credentials",
        "text/html; charset=utf-8",
        "<p class=\"error\" role=\"alert\">{error}</p>\n",
        "new-password",
        "",
    ] {
        assert!(!is_prose(fine), "{fine}");
    }
}

#[test]
fn the_literal_reader_skips_char_literals_and_escapes() {
    let source = "let a = '\"'; let b = \"x \\\" y\"; let c = '\\''; let d = \"two words\";";
    assert_eq!(literals(source), vec!["x \" y", "two words"]);
}
