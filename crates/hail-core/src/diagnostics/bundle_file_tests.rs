use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::DiagnosticsError;
use super::bundle_file;
use super::test_dir::TempDir;

const KEPT: &[u8] = b"kept";

fn refused(path: &Path) {
    let written = bundle_file::write_new(path, b"bundle", &AtomicBool::new(false));

    assert!(
        matches!(
            &written,
            Err(DiagnosticsError::Io { source, .. }) if source.kind() == ErrorKind::AlreadyExists
        ),
        "{written:?}"
    );
}

#[test]
fn an_existing_file_at_the_name_is_refused_and_left_as_it_was() {
    let dir = TempDir::new("bundle-file-exists");
    let path = dir.path().join("bundle.tar");
    fs::write(&path, KEPT).unwrap();

    refused(&path);

    assert_eq!(fs::read(&path).unwrap(), KEPT);
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_at_the_name_is_refused_and_its_target_is_untouched() {
    let dir = TempDir::new("bundle-file-link");
    let target = dir.path().join("target");
    let path = dir.path().join("bundle.tar");
    fs::write(&target, KEPT).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();

    refused(&path);

    assert_eq!(fs::read(&target).unwrap(), KEPT);
    assert!(
        fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}
