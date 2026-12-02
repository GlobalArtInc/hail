mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::num::NonZeroU32;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::TestDb;
use common::secrets::{KEK_A, keyring};
use hail_server::config::{KekSource, SecretsConfig};
use hail_server::secrets::{Kek, Keyring, PURPOSE_SIP_ACCOUNT as SIP, PgSecretStore, SecretStore};
use hail_server::store;
use zeroize::Zeroizing;

const KEK_Z: &str = "enTu5AEaMd2fsdV9FviemludFZTDxCEIghnmaooe9Gg=";
const KEK_Z_HEAD: [u8; 16] = [
    0x7a, 0x74, 0xee, 0xe4, 0x01, 0x1a, 0x31, 0xdd, 0x9f, 0xb1, 0xd5, 0x7d, 0x16, 0xf8, 0x9e, 0x9a,
];
const PLAINTEXT: &[u8; 32] = b"zeroize-probe-6c1f0e93a8d24b7751";
const MAGIC: u64 = 0x5749_5045_4348_4b00;
const CONTROL: u64 = 1;
const KEYS: u64 = 2;
const STORE: u64 = 3;

thread_local! {
    static ARM: Cell<u64> = const { Cell::new(0) };
}

static UNWIPED: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

fn holds(block: &[u8], needle: &[u8]) -> bool {
    block.windows(needle.len()).any(|window| window == needle)
}

fn secret_bytes(block: &[u8]) -> bool {
    holds(block, PLAINTEXT) || holds(block, &KEK_Z_HEAD) || holds(block, &KEK_Z.as_bytes()[..24])
}

fn header(align: usize) -> usize {
    align.max(16)
}

struct WipeCheck;

unsafe impl GlobalAlloc for WipeCheck {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let offset = header(layout.align());
        let Some(size) = layout.size().checked_add(offset) else {
            return ptr::null_mut();
        };
        let Ok(outer) = Layout::from_size_align(size, layout.align()) else {
            return ptr::null_mut();
        };
        let base = unsafe { System.alloc_zeroed(outer) };
        if base.is_null() {
            return base;
        }
        let arm = ARM.try_with(Cell::get).unwrap_or(0);
        let tag = if arm == 0 { 0 } else { MAGIC | arm };
        unsafe {
            let block = base.add(offset);
            block.sub(8).cast::<u64>().write_unaligned(tag);
            block
        }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let offset = header(layout.align());
        let tag = unsafe { block.sub(8).cast::<u64>().read_unaligned() };
        if tag & !0xff == MAGIC {
            let contents = unsafe { std::slice::from_raw_parts(block, layout.size()) };
            if secret_bytes(contents) {
                let slot = usize::from((tag & 0xff) as u8) % UNWIPED.len();
                UNWIPED[slot].fetch_add(1, Ordering::SeqCst);
            }
        }
        unsafe {
            let outer = Layout::from_size_align_unchecked(layout.size() + offset, layout.align());
            System.dealloc(block.sub(offset), outer);
        }
    }
}

#[global_allocator]
static ALLOCATOR: WipeCheck = WipeCheck;

struct Armed(u64);

impl Armed {
    fn new(id: u64) -> Armed {
        UNWIPED[id as usize].store(0, Ordering::SeqCst);
        ARM.with(|arm| arm.set(id));
        Armed(id)
    }

    fn unwiped(self) -> usize {
        let id = self.0;
        drop(self);
        UNWIPED[id as usize].load(Ordering::SeqCst)
    }
}

impl Drop for Armed {
    fn drop(&mut self) {
        ARM.with(|arm| arm.set(0));
    }
}

#[test]
fn the_check_sees_an_unwiped_copy() {
    let armed = Armed::new(CONTROL);
    drop(PLAINTEXT.to_vec());
    drop(Zeroizing::new(PLAINTEXT.to_vec()));
    assert_eq!(armed.unwiped(), 1);
}

#[test]
fn loaded_and_dropped_keys_leave_no_key_bytes_in_freed_memory() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<_> = (0..5)
        .map(|index| {
            let path = dir.path().join(format!("kek-{index}"));
            std::fs::write(&path, if index == 2 { KEK_Z } else { KEK_A }).unwrap();
            path
        })
        .collect();
    let from_files = SecretsConfig {
        kek: Some(KekSource::File(files[2].clone())),
        previous_keks_files: files,
    };
    let armed = Armed::new(KEYS);
    for _ in 0..3 {
        let keyring = Keyring::load(&mut from_files.clone()).unwrap();
        assert_eq!(keyring.previous_ids().len(), 1);
        drop(keyring);
        let mut from_value = SecretsConfig {
            kek: Some(KekSource::Value(Zeroizing::new(KEK_Z.to_owned()))),
            previous_keks_files: Vec::new(),
        };
        drop(Keyring::load(&mut from_value).unwrap());
        drop(from_value);
        drop(Keyring::new(
            Kek::from_base64(KEK_Z).unwrap(),
            vec![
                Kek::from_base64(KEK_A).unwrap(),
                Kek::from_base64(KEK_Z).unwrap(),
            ],
        ));
    }
    assert_eq!(armed.unwiped(), 0);
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn plaintexts_and_keys_are_wiped_before_their_memory_is_freed() {
    let (database, pool) = TestDb::migrated().await;
    let scope = store::ensure_single_organisation(&pool, "Own", "own")
        .await
        .unwrap();
    let armed = Armed::new(STORE);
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
    let read = secrets.get(&scope, SIP, &reference).await.unwrap();
    assert!(read.as_slice() == PLAINTEXT);
    drop((read, old, secrets));
    assert_eq!(armed.unwiped(), 0);
    pool.close().await;
    database.drop_database().await;
}
