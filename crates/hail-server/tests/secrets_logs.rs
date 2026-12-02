mod common;

use std::io::{self, Write};
use std::sync::Mutex;

use common::secrets::{KEK_A, KEK_B, assert_no_key_material, kek_id};
use hail_server::config::{KekSource, SecretsConfig};
use hail_server::secrets::{Kek, Keyring};

static LOGS: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct Sink;

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOGS.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(unix)]
#[test]
fn key_warnings_name_the_key_and_the_file_but_never_the_key() {
    use std::os::unix::fs::PermissionsExt;

    tracing_subscriber::fmt()
        .with_writer(|| Sink)
        .with_ansi(false)
        .init();
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("shared");
    let private = dir.path().join("private");
    for (path, key, mode) in [(&shared, KEK_A, 0o640), (&private, KEK_B, 0o400)] {
        std::fs::write(path, key).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let mut config = SecretsConfig {
        kek: Some(KekSource::File(shared.clone())),
        previous_keks_files: vec![private.clone(), private.clone()],
    };
    let keyring = Keyring::load(&mut config).unwrap();
    assert_eq!(keyring.previous_ids().len(), 1);
    drop(Keyring::new(
        Kek::from_base64(KEK_B).unwrap(),
        vec![Kek::from_base64(KEK_B).unwrap()],
    ));
    let text = String::from_utf8(LOGS.lock().unwrap().clone()).unwrap();
    assert_eq!(text.matches("group or others").count(), 1, "{text}");
    assert!(
        text.contains(shared.to_str().unwrap()) && text.contains("640"),
        "{text}"
    );
    assert!(!text.contains(private.to_str().unwrap()), "{text}");
    assert_eq!(text.matches("more than once").count(), 2, "{text}");
    assert!(text.contains(&kek_id(KEK_B)), "{text}");
    assert_no_key_material(&text);
}
