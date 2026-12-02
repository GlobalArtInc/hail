use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex};

use hail_server::passwords::{HashCall, HashHook};

pub struct Gate {
    pub armed: AtomicBool,
    pub entered: Barrier,
    pub release: Barrier,
}

pub fn gate() -> (Arc<Gate>, HashHook) {
    let gate = Arc::new(Gate {
        armed: AtomicBool::new(false),
        entered: Barrier::new(2),
        release: Barrier::new(2),
    });
    let held = gate.clone();
    let hook: HashHook = Arc::new(move |_| {
        if held.armed.swap(false, Ordering::SeqCst) {
            held.entered.wait();
            held.release.wait();
        }
    });
    (gate, hook)
}

pub async fn wait(gate: &Arc<Gate>, pick: fn(&Gate) -> &Barrier) {
    let gate = gate.clone();
    tokio::task::spawn_blocking(move || {
        pick(&gate).wait();
    })
    .await
    .unwrap();
}

pub fn recorder() -> (Arc<Mutex<Vec<HashCall>>>, HashHook) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let recorded = calls.clone();
    let hook: HashHook = Arc::new(move |call| recorded.lock().unwrap().push(call));
    (calls, hook)
}
