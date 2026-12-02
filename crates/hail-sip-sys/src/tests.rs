use super::*;

const COMMON_MODULES: [&str; 8] = [
    "g711", "ice", "libg722", "mwi", "opus", "srtp", "stun", "turn",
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

#[cfg(debug_assertions)]
#[test]
fn probe_releases_every_libre_allocation() {
    fn blocks() -> usize {
        let mut stat = ffi::MemStat::default();
        let code = unsafe { ffi::mem_get_stat(&mut stat) };
        assert_eq!(code, 0, "libre memory statistics unavailable");
        stat.blocks_cur
    }

    let lock = engine_lock().expect("engine lock");
    let baseline = blocks();
    for _ in 0..25 {
        probe_locked(&lock).expect("engine probe failed");
        assert_eq!(blocks(), baseline);
    }
}
