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
