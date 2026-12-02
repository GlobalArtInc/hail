use std::path::Path;

#[test]
fn queries_without_an_organisation_scope_do_not_compile() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/*.rs");
}

#[test]
fn every_public_repository_function_takes_an_organisation_scope() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/store");
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if ["scope.rs", "error.rs", "mod.rs"]
            .iter()
            .any(|name| path.ends_with(name))
        {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        for (start, _) in source.match_indices("\npub ") {
            let item = &source[start + 1..];
            let Some(signature_end) = item.find('{') else {
                continue;
            };
            let signature = &item[..signature_end];
            if !(signature.starts_with("pub async fn ") || signature.starts_with("pub fn ")) {
                continue;
            }
            checked += 1;
            assert!(
                signature.contains("scope: &OrgScope"),
                "{} has a public function without a scope: {signature}",
                path.display()
            );
        }
    }
    assert!(checked > 40, "only {checked} functions found");
}

const UNSCOPED_FILES: [&str; 2] = ["scope.rs", "organisations.rs"];

fn sql_argument(source: &str, open: usize) -> (String, usize) {
    let bytes = source.as_bytes();
    let mut sql = String::new();
    let mut depth = 0;
    let mut in_string = false;
    let mut index = open;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            match byte {
                b'\\' if bytes.get(index + 1) == Some(&b'\n') => {
                    index += 2;
                    while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
                        index += 1;
                    }
                    continue;
                }
                b'\\' => {
                    sql.push(bytes[index + 1] as char);
                    index += 1;
                }
                b'"' => in_string = false,
                _ => sql.push(byte as char),
            }
        } else {
            match byte {
                b'"' => in_string = true,
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return (sql, index);
                    }
                }
                _ => {}
            }
        }
        index += 1;
    }
    panic!("unbalanced query call");
}

fn scoped(sql: &str) -> bool {
    let sql = sql.trim_start().to_lowercase();
    if sql.contains("org_id = $") {
        return true;
    }
    let Some(columns) = sql.strip_prefix("insert into ") else {
        return false;
    };
    let columns = columns.split(')').next().unwrap_or_default();
    columns
        .split(['(', ','])
        .any(|column| column.trim() == "org_id")
}

#[test]
fn every_store_statement_is_bound_to_the_organisation() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/store");
    let mut checked = 0;
    let mut failures = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if UNSCOPED_FILES.contains(&name.as_str()) {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        for (start, _) in source.match_indices("sqlx::query") {
            let open = start + source[start..].find('(').unwrap();
            let (sql, _) = sql_argument(&source, open);
            let line = source[..start].matches('\n').count() + 1;
            checked += 1;
            if !scoped(&sql) {
                failures.push(format!("{name}:{line}: {sql}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "statements without org_id:\n{}",
        failures.join("\n")
    );
    assert!(checked > 60, "only {checked} statements found");
}
