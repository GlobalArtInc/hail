#![deny(unsafe_op_in_unsafe_fn)]

extern crate openssl_sys;

pub mod ffi;

#[cfg(test)]
mod tests;

use core::ffi::{CStr, c_int};
use std::fmt;
use std::io;
use std::mem::MaybeUninit;
use std::ptr;
use std::sync::{Mutex, MutexGuard, TryLockError};

static ENGINE_LOCK: Mutex<()> = Mutex::new(());

const PROBE_CONFIG: &[u8] = b"sip_listen\t127.0.0.1:0\n";

const MAX_STATIC_MODULES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProbeError {
    SignalState(i32),
    LibreInit(i32),
    Config(i32),
    BaresipInit(i32),
    ModuleInit { module: String, code: i32 },
    ModuleTable,
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SignalState(code) => {
                write!(f, "cannot read the SIGPIPE disposition (error {code})")
            }
            Self::LibreInit(code) => write!(f, "libre initialisation failed (error {code})"),
            Self::Config(code) => write!(f, "baresip configuration failed (error {code})"),
            Self::BaresipInit(code) => write!(f, "baresip initialisation failed (error {code})"),
            Self::ModuleInit { module, code } => {
                write!(f, "module {module} failed to initialise (error {code})")
            }
            Self::ModuleTable => f.write_str("baresip module table is malformed"),
        }
    }
}

impl std::error::Error for ProbeError {}

pub fn engine_probe() -> Result<Vec<String>, ProbeError> {
    let lock = engine_lock();
    probe_locked(&lock)
}

fn probe_locked(_lock: &MutexGuard<'static, ()>) -> Result<Vec<String>, ProbeError> {
    let mut session = Session::default();
    session.start()?;
    session.load_static_modules()?;
    session.loaded_modules()
}

fn engine_lock() -> MutexGuard<'static, ()> {
    ENGINE_LOCK.lock().unwrap_or_else(|poisoned| {
        ENGINE_LOCK.clear_poison();
        poisoned.into_inner()
    })
}

pub struct EngineLease {
    _guard: MutexGuard<'static, ()>,
}

impl EngineLease {
    pub fn try_acquire() -> Option<EngineLease> {
        let guard = match ENGINE_LOCK.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => {
                ENGINE_LOCK.clear_poison();
                poisoned.into_inner()
            }
            Err(TryLockError::WouldBlock) => return None,
        };
        Some(EngineLease { _guard: guard })
    }
}

impl fmt::Debug for EngineLease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EngineLease")
    }
}

#[derive(Clone, Copy)]
pub struct StaticModule(*const ffi::ModExport);

impl StaticModule {
    pub fn export(self) -> *const ffi::ModExport {
        self.0
    }

    pub fn name(self) -> Result<String, ProbeError> {
        unsafe { export_name(self.0) }
    }
}

impl fmt::Debug for StaticModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Ok(name) => write!(f, "StaticModule({name})"),
            Err(_) => f.write_str("StaticModule(?)"),
        }
    }
}

pub fn static_modules() -> Result<Vec<StaticModule>, ProbeError> {
    let table: *const *const ffi::ModExport = (&raw const ffi::mod_table).cast();
    let mut modules = Vec::new();
    for i in 0..MAX_STATIC_MODULES {
        let entry = unsafe { *table.add(i) };
        if entry.is_null() {
            return Ok(modules);
        }
        modules.push(StaticModule(entry));
    }
    Err(ProbeError::ModuleTable)
}

#[cfg(debug_assertions)]
pub fn allocated_blocks(_lease: &EngineLease) -> Option<usize> {
    let mut stat = ffi::MemStat::default();
    let code = unsafe { ffi::mem_get_stat(&mut stat) };
    (code == 0).then_some(stat.blocks_cur)
}

fn load_static_modules() -> Result<(), ProbeError> {
    for module in static_modules()? {
        let mut handle: *mut ffi::Mod = ptr::null_mut();
        let code = unsafe { ffi::mod_add(&mut handle, module.export()) };
        if code != 0 {
            return Err(ProbeError::ModuleInit {
                module: module.name()?,
                code,
            });
        }
    }
    Ok(())
}

#[derive(Default)]
struct Session {
    log_level: Option<c_int>,
    sigpipe: Option<libc::sigaction>,
    libre: bool,
    conf: bool,
    baresip: bool,
    modules: bool,
}

impl Session {
    fn start(&mut self) -> Result<(), ProbeError> {
        self.log_level = Some(unsafe { ffi::log_level_get() });
        unsafe { ffi::log_level_set(ffi::LEVEL_WARN) };
        self.sigpipe = Some(sigpipe_disposition()?);

        self.libre = true;
        check(unsafe { ffi::libre_init() }, ProbeError::LibreInit)?;

        self.conf = true;
        check(
            unsafe { ffi::conf_configure_buf(PROBE_CONFIG.as_ptr(), PROBE_CONFIG.len()) },
            ProbeError::Config,
        )?;

        self.baresip = true;
        check(
            unsafe { ffi::baresip_init(ffi::conf_config()) },
            ProbeError::BaresipInit,
        )
    }

    fn load_static_modules(&mut self) -> Result<(), ProbeError> {
        self.modules = true;
        load_static_modules()
    }

    fn loaded_modules(&self) -> Result<Vec<String>, ProbeError> {
        let list = unsafe { ffi::mod_list() };
        let count = usize::try_from(unsafe { ffi::list_count(list) })
            .map_err(|_| ProbeError::ModuleTable)?;
        let mut names = Vec::with_capacity(count);
        let mut le = unsafe { ffi::list_head(list) };
        while !le.is_null() {
            if names.len() == count {
                return Err(ProbeError::ModuleTable);
            }
            let module = unsafe { (*le).data }.cast::<ffi::Mod>();
            names.push(unsafe { export_name(ffi::mod_export(module)) }?);
            le = unsafe { (*le).next };
        }
        if names.len() != count {
            return Err(ProbeError::ModuleTable);
        }
        Ok(names)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            if self.conf {
                ffi::conf_close();
            }
            if self.baresip {
                ffi::baresip_close();
            }
            if self.modules {
                ffi::mod_close();
            }
            if self.libre {
                ffi::re_thread_async_close();
                ffi::libre_close();
            }
            if let Some(previous) = self.sigpipe.take() {
                let code = libc::sigaction(libc::SIGPIPE, &previous, ptr::null_mut());
                debug_assert_eq!(code, 0, "SIGPIPE disposition not restored");
            }
            if let Some(level) = self.log_level {
                ffi::log_level_set(level);
            }
        }
    }
}

fn sigpipe_disposition() -> Result<libc::sigaction, ProbeError> {
    let mut current = MaybeUninit::<libc::sigaction>::zeroed();
    let code = unsafe { libc::sigaction(libc::SIGPIPE, ptr::null(), current.as_mut_ptr()) };
    if code != 0 {
        let errno = io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or_default();
        return Err(ProbeError::SignalState(errno));
    }
    Ok(unsafe { current.assume_init() })
}

fn check(code: c_int, err: fn(i32) -> ProbeError) -> Result<(), ProbeError> {
    if code == 0 { Ok(()) } else { Err(err(code)) }
}

unsafe fn export_name(me: *const ffi::ModExport) -> Result<String, ProbeError> {
    if me.is_null() {
        return Err(ProbeError::ModuleTable);
    }
    let name = unsafe { (*me).name };
    if name.is_null() {
        return Err(ProbeError::ModuleTable);
    }
    unsafe { CStr::from_ptr(name) }
        .to_str()
        .map(str::to_owned)
        .map_err(|_| ProbeError::ModuleTable)
}
