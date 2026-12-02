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

const NON_ALIAS_WORDS: [&str; 22] = [
    "where",
    "on",
    "join",
    "left",
    "right",
    "inner",
    "outer",
    "full",
    "cross",
    "natural",
    "order",
    "group",
    "limit",
    "using",
    "set",
    "returning",
    "for",
    "union",
    "having",
    "offset",
    "lateral",
    "and",
];

fn organisation_tables() -> Vec<String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut tables = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let source = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        for (start, _) in source.match_indices("create table ") {
            let rest = &source[start + "create table ".len()..];
            let name = rest.split_whitespace().next().unwrap();
            let end = rest.find("\n);").unwrap_or(rest.len());
            if rest[..end].contains("org_id uuid") {
                tables.push(name.to_owned());
            }
        }
    }
    tables
}

fn is_identifier(token: &str) -> bool {
    token
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && token.chars().next().is_some_and(|c| !c.is_ascii_digit())
}

fn unfiltered_references(sql: &str, tables: &[String]) -> Vec<String> {
    let padded = sql
        .to_lowercase()
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace(',', " , ");
    let tokens: Vec<&str> = padded.split_whitespace().collect();
    let mut bound: Vec<String> = Vec::new();
    let mut joined: Vec<(String, String)> = Vec::new();
    let mut bare_budget = 0;
    for window in tokens.windows(3) {
        if let [left, "=", right] = window {
            if right.starts_with('$') {
                match left.strip_suffix(".org_id") {
                    Some(alias) => bound.push(alias.to_owned()),
                    None if *left == "org_id" => bare_budget += 1,
                    None => {}
                }
            }
            if let (Some(a), Some(b)) =
                (left.strip_suffix(".org_id"), right.strip_suffix(".org_id"))
            {
                joined.push((a.to_owned(), b.to_owned()));
            }
        }
    }
    loop {
        let before = bound.len();
        for (a, b) in &joined {
            let a_bound = bound.contains(a);
            let b_bound = bound.contains(b);
            if a_bound && !b_bound {
                bound.push(b.clone());
            } else if b_bound && !a_bound {
                bound.push(a.clone());
            }
        }
        if bound.len() == before {
            break;
        }
    }
    let mut failures = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if !["from", "join", "update"].contains(token) {
            continue;
        }
        let Some(table) = tokens
            .get(index + 1)
            .filter(|t| tables.iter().any(|n| n == *t))
        else {
            continue;
        };
        let mut next = tokens.get(index + 2).copied();
        if next == Some("as") {
            next = tokens.get(index + 3).copied();
        }
        let alias =
            next.filter(|t| is_identifier(t) && !NON_ALIAS_WORDS.contains(t) && *t != "set");
        let qualifier = alias.unwrap_or(table);
        if bound.iter().any(|name| name == qualifier) {
            continue;
        }
        if alias.is_none() && bare_budget > 0 {
            bare_budget -= 1;
            continue;
        }
        failures.push(format!("{table} {}", alias.unwrap_or("")));
    }
    failures
}

#[test]
fn the_reference_check_sees_a_filter_hidden_by_a_subquery() {
    let tables = vec!["policy".to_owned(), "group_member".to_owned()];
    let hidden = "select p.id from policy p where p.scope = 'org' and p.id in \
                  (select m.group_id from group_member m where m.org_id = $1)";
    assert_eq!(unfiltered_references(hidden, &tables), vec!["policy p"]);
    let filtered = "select p.id from policy p where p.org_id = $1 and p.id in \
                    (select m.group_id from group_member m where m.org_id = p.org_id)";
    assert!(unfiltered_references(filtered, &tables).is_empty());
    let joined_to_nothing = "select p.id from policy p join group_member m on m.org_id = p.org_id";
    assert_eq!(
        unfiltered_references(joined_to_nothing, &tables),
        vec!["policy p", "group_member m"]
    );
    let bare = "delete from policy where org_id = $1 and id = $2";
    assert!(unfiltered_references(bare, &tables).is_empty());
    let two_bare =
        "select 1 from policy where id in (select group_id from group_member) and org_id = $1";
    assert_eq!(
        unfiltered_references(two_bare, &tables),
        vec!["group_member "]
    );
}

#[test]
fn every_table_in_a_store_statement_is_filtered_by_its_own_alias() {
    let tables = organisation_tables();
    assert!(tables.len() > 15, "only {} tables found", tables.len());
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
            for failure in unfiltered_references(&sql, &tables) {
                failures.push(format!("{name}:{line}: {failure}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "table references without their own org_id filter:\n{}",
        failures.join("\n")
    );
    assert!(checked > 60, "only {checked} statements found");
}
