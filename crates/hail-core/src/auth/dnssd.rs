use std::cmp::Ordering;
use std::ffi::{CStr, CString, c_char, c_void};
use std::io::ErrorKind;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::time::{Duration, Instant};

use crate::auth::srv::{SrvError, SrvTarget, by_preference};

type ServiceRef = *mut c_void;
type QueryReply = unsafe extern "C" fn(
    ServiceRef,
    u32,
    u32,
    i32,
    *const c_char,
    u16,
    u16,
    u16,
    *const c_void,
    u32,
    *mut c_void,
);

unsafe extern "C" {
    fn DNSServiceQueryRecord(
        service: *mut ServiceRef,
        flags: u32,
        interface: u32,
        name: *const c_char,
        rrtype: u16,
        rrclass: u16,
        reply: QueryReply,
        context: *mut c_void,
    ) -> i32;
    fn DNSServiceRefSockFD(service: ServiceRef) -> i32;
    fn DNSServiceProcessResult(service: ServiceRef) -> i32;
    fn DNSServiceRefDeallocate(service: ServiceRef);
}

const NO_ERROR: i32 = 0;
const NO_SUCH_NAME: i32 = -65538;
const NO_SUCH_RECORD: i32 = -65554;
const FLAG_MORE_COMING: u32 = 0x1;
const FLAG_ADD: u32 = 0x2;
const FLAG_RETURN_INTERMEDIATES: u32 = 0x1000;
const ANY_INTERFACE: u32 = 0;
const TYPE_SRV: u16 = 33;
const CLASS_IN: u16 = 1;
const FIXED_FIELDS: usize = 6;
const MAX_LABEL: u8 = 63;
const MAX_WIRE_NAME: usize = 255;
const MAX_QUERY_NAME: usize = 1008;
const MAX_RECORDS: usize = 32;
const TIMED_OUT: &str = "the lookup timed out";

fn failed(code: i32) -> SrvError {
    SrvError(format!("the DNS-SD query failed with error {code}"))
}

fn parse_srv(rdata: &[u8]) -> Option<SrvTarget> {
    let (fixed, mut name) = rdata.split_at_checked(FIXED_FIELDS)?;
    let [p0, p1, w0, w1, o0, o1] = <[u8; FIXED_FIELDS]>::try_from(fixed).ok()?;
    if name.len() > MAX_WIRE_NAME {
        return None;
    }
    let mut target = String::with_capacity(name.len());
    loop {
        let (&length, rest) = name.split_first()?;
        if length == 0 {
            if !rest.is_empty() {
                return None;
            }
            break;
        }
        if length > MAX_LABEL {
            return None;
        }
        let (label, rest) = rest.split_at_checked(usize::from(length))?;
        let plain = label
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        if !plain {
            return None;
        }
        target.extend(label.iter().copied().map(char::from));
        target.push('.');
        name = rest;
    }
    if target.is_empty() {
        target.push('.');
    }
    Some(SrvTarget {
        priority: u16::from_be_bytes([p0, p1]),
        weight: u16::from_be_bytes([w0, w1]),
        port: u16::from_be_bytes([o0, o1]),
        target,
    })
}

#[derive(Debug, Default)]
struct Collector {
    records: Vec<SrvTarget>,
    answered: bool,
    finished: Option<Result<(), SrvError>>,
}

impl Collector {
    fn reply(&mut self, flags: u32, error: i32, rrtype: u16, rdata: &[u8]) {
        if self.finished.is_some() {
            return;
        }
        match error {
            NO_ERROR => {}
            NO_SUCH_RECORD | NO_SUCH_NAME => {
                self.finished = Some(Ok(()));
                return;
            }
            code => {
                self.finished = Some(Err(failed(code)));
                return;
            }
        }
        if rrtype == TYPE_SRV {
            let parsed = parse_srv(rdata);
            if flags & FLAG_ADD == 0 {
                if let Some(removed) = parsed {
                    self.records.retain(|kept| *kept != removed);
                }
            } else {
                self.answered = true;
                if let Some(added) = parsed {
                    self.keep(added);
                }
            }
        }
        if self.answered && flags & FLAG_MORE_COMING == 0 {
            self.finished = Some(Ok(()));
        }
    }

    fn keep(&mut self, target: SrvTarget) {
        if self.records.contains(&target) {
            return;
        }
        let at = self
            .records
            .partition_point(|kept| by_preference(kept, &target) != Ordering::Greater);
        if at < MAX_RECORDS {
            self.records.insert(at, target);
            self.records.truncate(MAX_RECORDS);
        }
    }

    fn abandon(&mut self) {
        self.finished = Some(Err(SrvError(
            "the DNS-SD reply could not be read".to_owned(),
        )));
    }

    fn finish(&mut self) -> Option<Result<Vec<SrvTarget>, SrvError>> {
        let finished = self.finished.take()?;
        Some(finished.map(|()| std::mem::take(&mut self.records)))
    }
}

unsafe extern "C" fn on_reply(
    _service: ServiceRef,
    flags: u32,
    _interface: u32,
    error: i32,
    _name: *const c_char,
    rrtype: u16,
    _rrclass: u16,
    length: u16,
    rdata: *const c_void,
    _ttl: u32,
    context: *mut c_void,
) {
    let collector = context.cast::<Collector>();
    if collector.is_null() {
        return;
    }
    let deliver = AssertUnwindSafe(|| {
        let rdata: &[u8] = if error == NO_ERROR && !rdata.is_null() {
            unsafe { std::slice::from_raw_parts(rdata.cast::<u8>(), usize::from(length)) }
        } else {
            &[]
        };
        unsafe { &mut *collector }.reply(flags, error, rrtype, rdata);
    });
    if catch_unwind(deliver).is_err() {
        unsafe { &mut *collector }.abandon();
    }
}

struct Query {
    service: ServiceRef,
    collector: *mut Collector,
}

impl Query {
    fn start(name: &CStr) -> Result<Query, SrvError> {
        let collector = Box::into_raw(Box::new(Collector::default()));
        let mut service: ServiceRef = ptr::null_mut();
        let status = unsafe {
            DNSServiceQueryRecord(
                &mut service,
                FLAG_RETURN_INTERMEDIATES,
                ANY_INTERFACE,
                name.as_ptr(),
                TYPE_SRV,
                CLASS_IN,
                on_reply,
                collector.cast(),
            )
        };
        if status != NO_ERROR || service.is_null() {
            drop(unsafe { Box::from_raw(collector) });
            return Err(if status == NO_ERROR {
                SrvError("the DNS-SD query did not start".to_owned())
            } else {
                failed(status)
            });
        }
        Ok(Query { service, collector })
    }

    fn socket(&self) -> Result<RawFd, SrvError> {
        let socket = unsafe { DNSServiceRefSockFD(self.service) };
        if socket < 0 {
            return Err(SrvError("the DNS-SD query has no socket".to_owned()));
        }
        Ok(socket)
    }

    fn process(&mut self) -> Result<(), SrvError> {
        match unsafe { DNSServiceProcessResult(self.service) } {
            NO_ERROR => Ok(()),
            code => Err(failed(code)),
        }
    }

    fn finish(&mut self) -> Option<Result<Vec<SrvTarget>, SrvError>> {
        unsafe { &mut *self.collector }.finish()
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe { DNSServiceRefDeallocate(self.service) };
        drop(unsafe { Box::from_raw(self.collector) });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wake {
    Ready,
    Cancelled,
    TimedOut,
}

fn wait(socket: RawFd, cancel: RawFd, deadline: Instant) -> Result<Wake, SrvError> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(Wake::TimedOut);
        }
        let millis = i32::try_from(left.as_nanos().div_ceil(1_000_000)).unwrap_or(i32::MAX);
        let mut fds = [
            libc::pollfd {
                fd: cancel,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: socket,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, millis) };
        if ready < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(SrvError(format!("waiting for DNS-SD failed: {error}")));
        }
        let [cancel_events, socket_events] = fds.map(|fd| fd.revents);
        if cancel_events != 0 {
            return Ok(Wake::Cancelled);
        }
        if socket_events & libc::POLLNVAL != 0 {
            return Err(SrvError("the DNS-SD socket is closed".to_owned()));
        }
        if socket_events != 0 {
            return Ok(Wake::Ready);
        }
    }
}

fn run(name: &CStr, cancel: &UnixStream, deadline: Instant) -> Result<Vec<SrvTarget>, SrvError> {
    let mut query = Query::start(name)?;
    let socket = query.socket()?;
    loop {
        match wait(socket, cancel.as_raw_fd(), deadline)? {
            Wake::Ready => query.process()?,
            Wake::Cancelled => return Err(SrvError("the lookup was cancelled".to_owned())),
            Wake::TimedOut => return Err(SrvError(TIMED_OUT.to_owned())),
        }
        if let Some(outcome) = query.finish() {
            return outcome;
        }
    }
}

pub(crate) async fn lookup_srv(name: &str, timeout: Duration) -> Result<Vec<SrvTarget>, SrvError> {
    if name.len() > MAX_QUERY_NAME {
        return Err(SrvError("the name is too long to look up".to_owned()));
    }
    let name =
        CString::new(name).map_err(|_| SrvError("the name cannot be looked up".to_owned()))?;
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| SrvError("the lookup timeout is out of range".to_owned()))?;
    let (cancel, cancelled) = UnixStream::pair()
        .map_err(|error| SrvError(format!("the lookup cannot start: {error}")))?;
    let lookup = tokio::task::spawn_blocking(move || run(&name, &cancelled, deadline));
    let outcome = lookup
        .await
        .map_err(|_| SrvError("the lookup stopped".to_owned()));
    drop(cancel);
    outcome?
}

#[cfg(test)]
#[path = "dnssd_tests.rs"]
mod tests;
