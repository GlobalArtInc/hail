use core::ffi::{c_char, c_int, c_void};

pub(crate) const LEVEL_WARN: c_int = 2;

#[repr(C)]
pub(crate) struct ModExport {
    pub(crate) name: *const c_char,
    _kind: *const c_char,
    _init: Option<unsafe extern "C" fn() -> c_int>,
    _close: Option<unsafe extern "C" fn() -> c_int>,
}

#[repr(C)]
pub(crate) struct Le {
    _prev: *mut Le,
    pub(crate) next: *mut Le,
    _list: *mut List,
    pub(crate) data: *mut c_void,
}

#[repr(C)]
pub(crate) struct List {
    _opaque: [u8; 0],
}

#[repr(C)]
pub(crate) struct Mod {
    _opaque: [u8; 0],
}

#[repr(C)]
pub(crate) struct Config {
    _opaque: [u8; 0],
}

#[cfg(all(test, debug_assertions))]
#[repr(C)]
#[derive(Default)]
pub(crate) struct MemStat {
    pub(crate) bytes_cur: usize,
    pub(crate) blocks_cur: usize,
}

unsafe extern "C" {
    pub(crate) static mod_table: [*const ModExport; 0];

    pub(crate) fn log_level_get() -> c_int;
    pub(crate) fn log_level_set(level: c_int);

    pub(crate) fn libre_init() -> c_int;
    pub(crate) fn libre_close();
    pub(crate) fn re_thread_async_close();

    pub(crate) fn conf_configure_buf(buf: *const u8, sz: usize) -> c_int;
    pub(crate) fn conf_config() -> *mut Config;
    pub(crate) fn conf_close();

    pub(crate) fn baresip_init(cfg: *mut Config) -> c_int;
    pub(crate) fn baresip_close();

    pub(crate) fn mod_add(mp: *mut *mut Mod, me: *const ModExport) -> c_int;
    pub(crate) fn mod_close();
    pub(crate) fn mod_list() -> *mut List;
    pub(crate) fn mod_export(m: *const Mod) -> *const ModExport;

    pub(crate) fn list_head(list: *const List) -> *mut Le;
    pub(crate) fn list_count(list: *const List) -> u32;

    #[cfg(all(test, debug_assertions))]
    pub(crate) fn mem_get_stat(mstat: *mut MemStat) -> c_int;
}
