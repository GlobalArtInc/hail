use super::*;

const COMMON_MODULES: [&str; 10] = [
    "auconv", "aufile", "auresamp", "g711", "libg722", "mwi", "opus", "srtp", "stun", "turn",
];

#[cfg(target_os = "macos")]
const PLATFORM_MODULES: &[&str] = &["coreaudio"];

#[cfg(not(target_os = "macos"))]
const PLATFORM_MODULES: &[&str] = &[];

fn expected_modules() -> Vec<String> {
    let mut modules: Vec<String> = COMMON_MODULES
        .iter()
        .chain(PLATFORM_MODULES)
        .map(|m| (*m).to_owned())
        .collect();
    modules.sort_unstable();
    modules
}

fn sorted(mut modules: Vec<String>) -> Vec<String> {
    modules.sort_unstable();
    modules
}

#[test]
fn probe_loads_exactly_the_stage_one_module_set() {
    let modules = engine_probe().expect("engine probe failed");
    assert_eq!(sorted(modules), expected_modules());
}

#[test]
fn repeated_probes_in_one_process_succeed() {
    for _ in 0..25 {
        let modules = engine_probe().expect("engine probe failed");
        assert_eq!(sorted(modules), expected_modules());
    }
}

#[test]
fn concurrent_probes_are_serialised() {
    let handles: Vec<_> = (0..4)
        .map(|_| std::thread::spawn(|| engine_probe().map(sorted)))
        .collect();
    for handle in handles {
        let modules = handle
            .join()
            .expect("probe thread panicked")
            .expect("engine probe failed");
        assert_eq!(modules, expected_modules());
    }
}

#[test]
fn probe_recovers_from_a_poisoned_lock() {
    let poisoner = std::thread::spawn(|| {
        let _lock = engine_lock();
        panic!("poison the engine lock");
    });
    assert!(poisoner.join().is_err());
    let modules = engine_probe().expect("engine probe failed after poisoning");
    assert_eq!(sorted(modules), expected_modules());
}

#[test]
fn probe_restores_the_sigpipe_disposition() {
    fn disposition() -> Option<libc::sighandler_t> {
        sigpipe_disposition().ok().map(|action| action.sa_sigaction)
    }

    let lock = engine_lock();
    let ignore = libc::sigaction {
        sa_sigaction: libc::SIG_IGN,
        ..unsafe { std::mem::zeroed() }
    };
    let installed = unsafe { libc::sigaction(libc::SIGPIPE, &ignore, ptr::null_mut()) };
    let before = disposition();
    let probe = probe_locked(&lock);
    let after = disposition();
    drop(lock);

    assert_eq!(installed, 0, "cannot install SIG_IGN for SIGPIPE");
    probe.expect("engine probe failed");
    assert_eq!(before, Some(libc::SIG_IGN));
    assert_eq!(after, before);
}

#[cfg(debug_assertions)]
#[test]
fn probe_releases_every_libre_allocation() {
    fn blocks() -> Option<usize> {
        let mut stat = ffi::MemStat::default();
        let code = unsafe { ffi::mem_get_stat(&mut stat) };
        (code == 0).then_some(stat.blocks_cur)
    }

    let lock = engine_lock();
    let baseline = blocks();
    let rounds: Vec<_> = (0..25).map(|_| (probe_locked(&lock), blocks())).collect();
    drop(lock);

    let baseline = baseline.expect("libre memory statistics unavailable");
    for (probe, after) in rounds {
        probe.expect("engine probe failed");
        assert_eq!(after, Some(baseline));
    }
}

#[test]
fn a_held_lease_blocks_a_second_lease_and_the_probe() {
    let (held_tx, held_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let lease = acquire_lease();
        held_tx.send(()).expect("test thread is waiting");
        release_rx.recv().expect("test thread releases the lease");
        drop(lease);
    });
    held_rx.recv().expect("holder took the lease");
    assert!(EngineLease::try_acquire().is_none());

    let (probe_tx, probe_rx) = std::sync::mpsc::channel();
    let prober = std::thread::spawn(move || {
        probe_tx
            .send(engine_probe().map(sorted))
            .expect("test thread is waiting");
    });
    let waited = probe_rx.recv_timeout(std::time::Duration::from_millis(300));
    release_tx.send(()).expect("holder is waiting");
    holder.join().expect("holder panicked");
    let probe = probe_rx
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("probe finished after the lease was released");
    prober.join().expect("probe thread panicked");

    assert!(waited.is_err(), "probe ran while the lease was held");
    assert_eq!(probe.expect("engine probe failed"), expected_modules());
}

fn acquire_lease() -> EngineLease {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        if let Some(lease) = EngineLease::try_acquire() {
            return lease;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "lease never became free"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn mirrored_event_values_match_the_library_names() {
    let expected = [
        (ffi::BEVENT_REGISTERING, "REGISTERING"),
        (ffi::BEVENT_REGISTER_OK, "REGISTER_OK"),
        (ffi::BEVENT_REGISTER_FAIL, "REGISTER_FAIL"),
        (ffi::BEVENT_UNREGISTERING, "UNREGISTERING"),
        (ffi::BEVENT_SHUTDOWN, "SHUTDOWN"),
        (ffi::BEVENT_EXIT, "EXIT"),
        (ffi::BEVENT_CALL_INCOMING, "CALL_INCOMING"),
        (ffi::BEVENT_CALL_OUTGOING, "CALL_OUTGOING"),
        (ffi::BEVENT_CALL_RINGING, "CALL_RINGING"),
        (ffi::BEVENT_CALL_PROGRESS, "CALL_PROGRESS"),
        (ffi::BEVENT_CALL_ANSWERED, "CALL_ANSWERED"),
        (ffi::BEVENT_CALL_ESTABLISHED, "CALL_ESTABLISHED"),
        (ffi::BEVENT_CALL_CLOSED, "CALL_CLOSED"),
        (ffi::BEVENT_CALL_TRANSFER, "TRANSFER"),
        (ffi::BEVENT_CALL_TRANSFER_FAILED, "TRANSFER_FAILED"),
        (ffi::BEVENT_CALL_DTMF_START, "CALL_DTMF_START"),
        (ffi::BEVENT_CALL_DTMF_END, "CALL_DTMF_END"),
        (ffi::BEVENT_CALL_HOLD, "CALL_HOLD"),
        (ffi::BEVENT_CALL_RESUME, "CALL_RESUME"),
        (ffi::BEVENT_SIPSESS_FAILED, "SIPSESS_FAILED"),
        (ffi::BEVENT_MAX, "?"),
    ];
    for (value, name) in expected {
        let text = unsafe { CStr::from_ptr(ffi::bevent_str(value)) };
        assert_eq!(text.to_str(), Ok(name), "event value {value}");
    }
}
