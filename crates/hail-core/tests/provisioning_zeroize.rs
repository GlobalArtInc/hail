mod common;
mod provisioning_support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use hail_core::provisioning::ProvisioningStatus;
use provisioning_support::{Lab, account, lock, profile};

const PROBE: &str = "provisioning-probe-7d21c9e04b6a";
const MAGIC: u64 = 0x5052_4f56_5052_4f42;

static ARMED: AtomicBool = AtomicBool::new(false);
static UNWIPED: AtomicUsize = AtomicUsize::new(0);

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
        let tag = if ARMED.load(Ordering::SeqCst) {
            MAGIC
        } else {
            0
        };
        unsafe {
            let block = base.add(offset);
            block.sub(8).cast::<u64>().write_unaligned(tag);
            block
        }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let offset = header(layout.align());
        let tag = unsafe { block.sub(8).cast::<u64>().read_unaligned() };
        if tag == MAGIC {
            let contents = unsafe { std::slice::from_raw_parts(block, layout.size()) };
            if contents
                .windows(PROBE.len())
                .any(|window| window == PROBE.as_bytes())
            {
                UNWIPED.fetch_add(1, Ordering::SeqCst);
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

fn arm(armed: bool) {
    ARMED.store(armed, Ordering::SeqCst);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stored_password_leaves_no_copy_in_freed_memory_when_lines_start_from_the_cache() {
    let mut lab = Lab::start(
        profile(vec![account("first", "pbx.example")]),
        &[("first", PROBE)],
    )
    .await;
    lab.active(&["first"]).await;
    lab.server.stop();
    assert_eq!(
        lab.provisioning().sync_now().await.unwrap().status,
        ProvisioningStatus::Offline
    );
    lab.halt().await;
    lock(&lab.engine.lines).clear();

    UNWIPED.store(0, Ordering::SeqCst);
    arm(true);
    lab.launch();
    lab.active(&["first"]).await;
    lab.halt().await;
    lock(&lab.engine.lines).clear();
    arm(false);
    assert_eq!(UNWIPED.load(Ordering::SeqCst), 0);

    arm(true);
    drop(std::hint::black_box(PROBE.to_owned()));
    arm(false);
    assert_eq!(UNWIPED.load(Ordering::SeqCst), 1);
}
