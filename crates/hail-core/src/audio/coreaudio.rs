use std::collections::BTreeMap;
use std::ffi::{CStr, c_char, c_void};
use std::mem::size_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use super::{
    AudioBackend, AudioDeviceId, AudioError, DeviceInfo, DeviceList, DeviceWatch, HotPlug,
    MAX_DEVICES,
};

type OsStatus = i32;
type ObjectId = u32;
type CfStringRef = *const c_void;
type ListenerProc =
    unsafe extern "C" fn(ObjectId, u32, *const PropertyAddress, *mut c_void) -> OsStatus;

#[repr(C)]
struct PropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

const fn code(text: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*text)
}

const SYSTEM_OBJECT: ObjectId = 1;
const UNKNOWN_OBJECT: ObjectId = 0;
const DEVICES: u32 = code(b"dev#");
const DEFAULT_INPUT: u32 = code(b"dIn ");
const DEFAULT_OUTPUT: u32 = code(b"dOut");
const STREAMS: u32 = code(b"stm#");
const DEVICE_UID: u32 = code(b"uid ");
const NAME: u32 = code(b"lnam");
const SCOPE_GLOBAL: u32 = code(b"glob");
const SCOPE_INPUT: u32 = code(b"inpt");
const SCOPE_OUTPUT: u32 = code(b"outp");
const ELEMENT_MAIN: u32 = 0;
const UTF8: u32 = 0x0800_0100;
const MAX_TEXT_BYTES: isize = 4_096;
const LISTENER_PANICKED: OsStatus = i32::from_be_bytes(*b"what");
const WATCHED: [u32; 3] = [DEVICES, DEFAULT_INPUT, DEFAULT_OUTPUT];

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyDataSize(
        object: ObjectId,
        address: *const PropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
    ) -> OsStatus;
    fn AudioObjectGetPropertyData(
        object: ObjectId,
        address: *const PropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> OsStatus;
    fn AudioObjectAddPropertyListener(
        object: ObjectId,
        address: *const PropertyAddress,
        listener: ListenerProc,
        client: *mut c_void,
    ) -> OsStatus;
    fn AudioObjectRemovePropertyListener(
        object: ObjectId,
        address: *const PropertyAddress,
        listener: ListenerProc,
        client: *mut c_void,
    ) -> OsStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringGetLength(text: CfStringRef) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(text: CfStringRef, buffer: *mut c_char, size: isize, encoding: u32)
    -> u8;
    fn CFRelease(object: *const c_void);
}

static LISTENERS: Mutex<BTreeMap<usize, HotPlug>> = Mutex::new(BTreeMap::new());
static NEXT_LISTENER: AtomicUsize = AtomicUsize::new(1);

pub(crate) struct CoreAudioBackend;

impl AudioBackend for CoreAudioBackend {
    fn devices(&self) -> Result<DeviceList, AudioError> {
        let mut devices = Vec::new();
        let mut ids = Vec::new();
        for object in device_objects()? {
            let Some(device) = describe(object) else {
                continue;
            };
            ids.push((object, device.id.clone()));
            devices.push(device);
        }
        let uid_of = |object: ObjectId| {
            ids.iter()
                .find(|(candidate, _)| *candidate == object)
                .map(|(_, id)| id.clone())
        };
        Ok(DeviceList {
            default_input: default_object(DEFAULT_INPUT)?.and_then(uid_of),
            default_output: default_object(DEFAULT_OUTPUT)?.and_then(uid_of),
            devices,
        })
    }

    fn watch(&self, changed: HotPlug) -> Result<DeviceWatch, AudioError> {
        let key = NEXT_LISTENER.fetch_add(1, Ordering::Relaxed);
        listeners().insert(key, changed);
        let mut registration = Registration {
            key,
            added: Vec::new(),
        };
        for selector in WATCHED {
            let address = global(selector);
            let status = unsafe {
                AudioObjectAddPropertyListener(SYSTEM_OBJECT, &address, on_change, client(key))
            };
            check(status, "watching audio devices")?;
            registration.added.push(selector);
        }
        Ok(DeviceWatch::new(registration))
    }
}

struct Registration {
    key: usize,
    added: Vec<u32>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        for selector in &self.added {
            let address = global(*selector);
            unsafe {
                AudioObjectRemovePropertyListener(
                    SYSTEM_OBJECT,
                    &address,
                    on_change,
                    client(self.key),
                );
            }
        }
        listeners().remove(&self.key);
    }
}

struct OwnedString(CfStringRef);

impl Drop for OwnedString {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

impl OwnedString {
    fn to_text(&self) -> Option<String> {
        let length = unsafe { CFStringGetLength(self.0) };
        let size = unsafe { CFStringGetMaximumSizeForEncoding(length, UTF8) }.checked_add(1)?;
        if size <= 1 || size > MAX_TEXT_BYTES {
            return None;
        }
        let mut buffer = vec![0u8; usize::try_from(size).ok()?];
        let copied =
            unsafe { CFStringGetCString(self.0, buffer.as_mut_ptr().cast(), size, UTF8) } != 0;
        if !copied {
            return None;
        }
        let text = CStr::from_bytes_until_nul(&buffer).ok()?.to_str().ok()?;
        Some(text.to_owned())
    }
}

unsafe extern "C" fn on_change(
    _object: ObjectId,
    _count: u32,
    _addresses: *const PropertyAddress,
    client: *mut c_void,
) -> OsStatus {
    let notify = AssertUnwindSafe(|| {
        let listener = listeners().get(&client.addr()).cloned();
        if let Some(listener) = listener {
            listener();
        }
    });
    match catch_unwind(notify) {
        Ok(()) => 0,
        Err(_) => LISTENER_PANICKED,
    }
}

fn listeners() -> std::sync::MutexGuard<'static, BTreeMap<usize, HotPlug>> {
    LISTENERS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn client(key: usize) -> *mut c_void {
    ptr::without_provenance_mut(key)
}

fn global(selector: u32) -> PropertyAddress {
    scoped(selector, SCOPE_GLOBAL)
}

fn scoped(selector: u32, scope: u32) -> PropertyAddress {
    PropertyAddress {
        selector,
        scope,
        element: ELEMENT_MAIN,
    }
}

fn check(status: OsStatus, operation: &'static str) -> Result<(), AudioError> {
    if status == 0 {
        Ok(())
    } else {
        Err(AudioError::Platform { operation, status })
    }
}

fn device_objects() -> Result<Vec<ObjectId>, AudioError> {
    let address = global(DEVICES);
    let mut size = 0u32;
    let status = unsafe {
        AudioObjectGetPropertyDataSize(SYSTEM_OBJECT, &address, 0, ptr::null(), &mut size)
    };
    check(status, "listing audio devices")?;
    let count = (size as usize / size_of::<ObjectId>()).min(MAX_DEVICES);
    let mut objects = vec![UNKNOWN_OBJECT; count];
    let mut size = u32::try_from(count * size_of::<ObjectId>()).unwrap_or(0);
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &address,
            0,
            ptr::null(),
            &mut size,
            objects.as_mut_ptr().cast(),
        )
    };
    check(status, "listing audio devices")?;
    objects.truncate(size as usize / size_of::<ObjectId>());
    objects.retain(|object| *object != UNKNOWN_OBJECT);
    Ok(objects)
}

fn default_object(selector: u32) -> Result<Option<ObjectId>, AudioError> {
    let address = global(selector);
    let mut object = UNKNOWN_OBJECT;
    let mut size = size_of::<ObjectId>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &address,
            0,
            ptr::null(),
            &mut size,
            (&raw mut object).cast(),
        )
    };
    check(status, "reading the default audio device")?;
    Ok((object != UNKNOWN_OBJECT).then_some(object))
}

fn describe(object: ObjectId) -> Option<DeviceInfo> {
    let input = has_streams(object, SCOPE_INPUT);
    let output = has_streams(object, SCOPE_OUTPUT);
    if !input && !output {
        return None;
    }
    Some(DeviceInfo {
        id: AudioDeviceId::new(text_property(object, DEVICE_UID)?),
        name: text_property(object, NAME)?,
        input,
        output,
    })
}

fn has_streams(object: ObjectId, scope: u32) -> bool {
    let address = scoped(STREAMS, scope);
    let mut size = 0u32;
    let status =
        unsafe { AudioObjectGetPropertyDataSize(object, &address, 0, ptr::null(), &mut size) };
    status == 0 && size > 0
}

fn text_property(object: ObjectId, selector: u32) -> Option<String> {
    let address = global(selector);
    let mut text: CfStringRef = ptr::null();
    let mut size = size_of::<CfStringRef>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            &address,
            0,
            ptr::null(),
            &mut size,
            (&raw mut text).cast(),
        )
    };
    if status != 0 || text.is_null() {
        return None;
    }
    OwnedString(text).to_text()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    #[ignore = "needs CoreAudio with at least one device: run on a Mac"]
    fn lists_the_devices_of_this_mac() {
        let list = CoreAudioBackend.devices().expect("CoreAudio lists devices");
        for device in &list.devices {
            println!(
                "{} {:?} input={} output={}",
                device.id, device.name, device.input, device.output
            );
        }
        assert!(!list.devices.is_empty());
        let sanitized = list.clone().sanitized();
        assert_eq!(sanitized.default_input, list.default_input);
        assert_eq!(sanitized.default_output, list.default_output);
    }

    #[test]
    fn a_panicking_listener_does_not_abort_the_process() {
        let key = NEXT_LISTENER.fetch_add(1, Ordering::Relaxed);
        listeners().insert(key, Arc::new(|| panic!("listener failed")));
        let status = unsafe { on_change(SYSTEM_OBJECT, 0, ptr::null(), client(key)) };
        listeners().remove(&key);
        assert_eq!(status, LISTENER_PANICKED);
    }

    #[test]
    #[ignore = "manual: plug or unplug a headset within 30 seconds"]
    fn reports_a_headset_plugged_in_or_out() {
        let seen = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&seen);
        let watch = CoreAudioBackend
            .watch(Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }))
            .expect("CoreAudio accepts listeners");
        let deadline = Instant::now() + Duration::from_secs(30);
        while seen.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        drop(watch);
        assert!(
            seen.load(Ordering::SeqCst) > 0,
            "no device change was reported"
        );
        assert!(listeners().is_empty(), "the listener is unregistered");
    }
}
