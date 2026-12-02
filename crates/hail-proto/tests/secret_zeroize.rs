use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use hail_proto::Secret;

const PROBE: &str = "secret-probe-0d9b37c1e45a8f26";
const QUOTED_PROBE: &str = "\"secret-probe-0d9b37c1e45a8f26\"";
const MAGIC: u64 = 0x5345_4352_4554_5000;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
}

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
        let armed = ARMED.try_with(Cell::get).unwrap_or(false);
        unsafe {
            let block = base.add(offset);
            block
                .sub(8)
                .cast::<u64>()
                .write_unaligned(if armed { MAGIC } else { 0 });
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

fn unwiped_after(work: impl FnOnce()) -> usize {
    UNWIPED.store(0, Ordering::SeqCst);
    ARMED.with(|armed| armed.set(true));
    work();
    ARMED.with(|armed| armed.set(false));
    UNWIPED.load(Ordering::SeqCst)
}

#[test]
fn dropped_secrets_leave_no_value_in_freed_memory() {
    assert_eq!(unwiped_after(|| drop(PROBE.to_owned())), 1);
    let dropped = unwiped_after(|| {
        let secret = Secret::new(PROBE.to_owned());
        let copy = secret.clone();
        let parsed: Secret = serde_json::from_str(QUOTED_PROBE).unwrap();
        assert!(secret.expose() == copy.expose() && copy == parsed);
        drop((secret, copy, parsed));
    });
    assert_eq!(dropped, 0);
}
