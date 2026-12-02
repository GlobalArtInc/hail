mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::TestDb;
use common::secrets::{KEK_A, keyring};
use hail_server::config::{KekSource, SecretsConfig};
use hail_server::secrets::{Keyring, PURPOSE_SIP_ACCOUNT as SIP, PgSecretStore, SecretStore};
use hail_server::store;

const KEK_Z: &str = "enTu5AEaMd2fsdV9FviemludFZTDxCEIghnmaooe9Gg=";
const KEK_Z_HEAD: [u8; 16] = [
    0x7a, 0x74, 0xee, 0xe4, 0x01, 0x1a, 0x31, 0xdd, 0x9f, 0xb1, 0xd5, 0x7d, 0x16, 0xf8, 0x9e, 0x9a,
];
const PLAINTEXT: &[u8; 32] = b"zeroize-probe-6c1f0e93a8d24b7751";

static ARMED: AtomicUsize = AtomicUsize::new(0);
static UNWIPED: AtomicUsize = AtomicUsize::new(0);

struct WipeCheck;

fn holds(block: &[u8], needle: &[u8]) -> bool {
    block.windows(needle.len()).any(|window| window == needle)
}

unsafe impl GlobalAlloc for WipeCheck {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if ARMED.load(Ordering::SeqCst) > 0 {
            let block = unsafe { std::slice::from_raw_parts(ptr, layout.size()) };
            if holds(block, PLAINTEXT) || holds(block, &KEK_Z_HEAD) {
                UNWIPED.fetch_add(1, Ordering::SeqCst);
            }
        }
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: WipeCheck = WipeCheck;

struct Armed;

impl Armed {
    fn new() -> Armed {
        ARMED.fetch_add(1, Ordering::SeqCst);
        Armed
    }
}

impl Drop for Armed {
    fn drop(&mut self) {
        ARMED.fetch_sub(1, Ordering::SeqCst);
    }
}

#[test]
fn loaded_keys_leave_no_key_bytes_in_freed_memory() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<_> = (0..5)
        .map(|index| {
            let path = dir.path().join(format!("kek-{index}"));
            std::fs::write(&path, if index == 2 { KEK_Z } else { KEK_A }).unwrap();
            path
        })
        .collect();
    let template = SecretsConfig {
        kek: Some(KekSource::File(files[0].clone())),
        previous_keks_files: files,
    };
    let armed = Armed::new();
    for _ in 0..3 {
        let keyring = Keyring::load(&mut template.clone()).unwrap();
        assert_eq!(keyring.previous_ids().len(), 1);
        drop(keyring);
        drop(common::secrets::keyring(KEK_Z, &[KEK_A, KEK_A]));
    }
    drop(armed);
    assert_eq!(UNWIPED.load(Ordering::SeqCst), 0);
}

#[tokio::test]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn plaintexts_and_keys_are_wiped_before_their_memory_is_freed() {
    let (database, pool) = TestDb::migrated().await;
    let scope = store::ensure_single_organisation(&pool, "Own", "own")
        .await
        .unwrap();
    let armed = Armed::new();
    let old = PgSecretStore::new(pool.clone(), keyring(KEK_A, &[]));
    let reference = old.put(&scope, SIP, PLAINTEXT).await.unwrap();
    let secrets = PgSecretStore::new(pool.clone(), keyring(KEK_Z, &[KEK_A]));
    for _ in 0..3 {
        let read = secrets.get(&scope, SIP, &reference).await.unwrap();
        assert!(read.as_slice() == PLAINTEXT);
    }
    secrets.rotate(NonZeroU32::MIN).await.unwrap();
    secrets
        .replace(&scope, SIP, &reference, PLAINTEXT)
        .await
        .unwrap();
    assert!(
        secrets
            .get(&scope, SIP, &reference)
            .await
            .unwrap()
            .as_slice()
            == PLAINTEXT
    );
    drop((old, secrets));
    drop(armed);
    assert_eq!(UNWIPED.load(Ordering::SeqCst), 0);
    pool.close().await;
    database.drop_database().await;
}
