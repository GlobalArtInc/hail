mod common;
mod credentials_support;
mod profile_support;
mod tokens_support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::{Bytes, to_bytes};
use axum::http::StatusCode;
use credentials_support::{api, line, request};
use profile_support::assign_user;
use tokens_support::{DESKTOP_CLIENT, Harness};
use tower::ServiceExt;
use zeroize::Zeroizing;

const PROBE: &str = "credentials-probe-3f8a61d0c7e95b24";
const MAGIC: u64 = 0x4352_4544_5052_4200;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
}

static UNWIPED: AtomicUsize = AtomicUsize::new(0);

fn holds_probe(block: &[u8]) -> bool {
    block
        .windows(PROBE.len())
        .any(|window| window == PROBE.as_bytes())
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
            if holds_probe(contents) {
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

struct Armed;

impl Armed {
    fn new() -> Armed {
        UNWIPED.store(0, Ordering::SeqCst);
        ARMED.with(|armed| armed.set(true));
        Armed
    }

    fn unwiped(self) -> usize {
        drop(self);
        UNWIPED.load(Ordering::SeqCst)
    }
}

impl Drop for Armed {
    fn drop(&mut self) {
        ARMED.with(|armed| armed.set(false));
    }
}

#[test]
fn the_check_sees_an_unwiped_response_body() {
    let armed = Armed::new();
    drop(Bytes::from(PROBE.as_bytes().to_vec()));
    drop(Bytes::from_owner(Zeroizing::new(PROBE.as_bytes().to_vec())));
    assert_eq!(armed.unwiped(), 1);
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "needs postgres: run scripts/test-db.sh run-tests"]
async fn a_delivered_password_is_wiped_when_the_response_body_is_freed() {
    let h = Harness::new(4).await;
    let api = api(&h);
    let ada = h.user("ada@own.test").await;
    let direct = line(&h, "sip:1001@pbx.example", Some(PROBE)).await;
    assign_user(&h, direct, ada, 1).await;
    let access = h.sign_in(ada, None).await.access;
    let id = direct.to_string();

    let armed = Armed::new();
    let delivery = request("POST", &access, &id, Some(DESKTOP_CLIENT), None);
    let response = api.clone().oneshot(delivery).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    assert!(
        holds_probe(&bytes),
        "the response does not carry the password"
    );
    drop(bytes);
    assert_eq!(armed.unwiped(), 0);
}
