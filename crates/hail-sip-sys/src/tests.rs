use super::*;

const COMMON_MODULES: [&str; 9] = [
    "auconv", "auresamp", "g711", "libg722", "mwi", "opus", "srtp", "stun", "turn",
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
    fn disposition() -> Option<(libc::sighandler_t, libc::c_int)> {
        sigpipe_disposition()
            .ok()
            .map(|action| (action.sa_sigaction, action.sa_flags))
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
    assert_eq!(before, Some((libc::SIG_IGN, 0)));
    assert_eq!(before, after);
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
