use std::env;
use std::process::Command;

use hail_core::secrets::{SECRET_STORE_ENV, SecretStoreChoice};

use super::Launcher;

const CHILD_ENV: &str = "HAIL_TEST_DESKTOP_STORE_CASE";

#[test]
fn the_sip_user_agent_names_the_app_and_its_version() {
    let agent = super::user_agent();
    assert_eq!(agent, format!("Hail/{}", super::VERSION));
    assert!(agent.bytes().all(|byte| (0x20..0x7f).contains(&byte)));
    assert!(agent.len() <= 128);
}

type Case = (Option<&'static str>, Option<SecretStoreChoice>);

#[cfg(feature = "mas")]
const CASES: [Case; 5] = [
    (None, Some(SecretStoreChoice::Auto)),
    (Some("auto"), Some(SecretStoreChoice::Auto)),
    (Some("memory"), Some(SecretStoreChoice::Auto)),
    (Some("login-keychain"), Some(SecretStoreChoice::Auto)),
    (Some("bogus"), Some(SecretStoreChoice::Auto)),
];

#[cfg(all(not(feature = "mas"), feature = "preview-keychain"))]
const CASES: [Case; 5] = [
    (None, Some(SecretStoreChoice::LoginKeychain)),
    (Some("auto"), Some(SecretStoreChoice::Auto)),
    (Some("memory"), Some(SecretStoreChoice::Memory)),
    (
        Some("login-keychain"),
        Some(SecretStoreChoice::LoginKeychain),
    ),
    (Some("bogus"), None),
];

#[cfg(all(
    not(feature = "mas"),
    not(feature = "preview-keychain"),
    debug_assertions
))]
const CASES: [Case; 5] = [
    (None, Some(SecretStoreChoice::Auto)),
    (Some("auto"), Some(SecretStoreChoice::Auto)),
    (Some("memory"), Some(SecretStoreChoice::Memory)),
    (
        Some("login-keychain"),
        Some(SecretStoreChoice::LoginKeychain),
    ),
    (Some("bogus"), None),
];

#[cfg(all(
    not(feature = "mas"),
    not(feature = "preview-keychain"),
    not(debug_assertions)
))]
const CASES: [Case; 5] = [
    (None, Some(SecretStoreChoice::Auto)),
    (Some("auto"), Some(SecretStoreChoice::Auto)),
    (Some("memory"), Some(SecretStoreChoice::Auto)),
    (Some("login-keychain"), Some(SecretStoreChoice::Auto)),
    (Some("bogus"), Some(SecretStoreChoice::Auto)),
];

#[test]
fn the_system_launcher_picks_the_store_of_this_build() {
    if let Some(case) = env::var_os(CHILD_ENV) {
        let index: usize = case.to_str().unwrap().parse().unwrap();
        let (_, expected) = CASES[index];
        assert_eq!((Launcher::system().choice)().ok(), expected);
        return;
    }
    let module = module_path!().split_once("::").unwrap().1;
    let name = format!("{module}::the_system_launcher_picks_the_store_of_this_build");
    for (index, (value, _)) in CASES.iter().enumerate() {
        let mut child = Command::new(env::current_exe().unwrap());
        child
            .args(["--exact", name.as_str(), "--test-threads=1"])
            .env(CHILD_ENV, index.to_string());
        match value {
            Some(value) => child.env(SECRET_STORE_ENV, value),
            None => child.env_remove(SECRET_STORE_ENV),
        };
        let output = child.output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{value:?}: {stdout}");
        assert!(stdout.contains("1 passed"), "{value:?}: {stdout}");
    }
}
