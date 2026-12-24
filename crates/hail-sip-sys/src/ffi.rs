use core::ffi::{c_char, c_int, c_uint, c_void};
use core::mem::{offset_of, size_of};

use openssl_sys::{SSL_CTX, X509, X509_STORE_CTX, X509_VERIFY_PARAM, stack_st_X509};

pub const LEVEL_WARN: c_int = 2;

pub const VIDMODE_OFF: c_int = 0;

pub const BEVENT_REGISTERING: c_int = 0;
pub const BEVENT_REGISTER_OK: c_int = 1;
pub const BEVENT_REGISTER_FAIL: c_int = 2;
pub const BEVENT_UNREGISTERING: c_int = 3;
pub const BEVENT_SHUTDOWN: c_int = 8;
pub const BEVENT_EXIT: c_int = 9;
pub const BEVENT_CALL_INCOMING: c_int = 10;
pub const BEVENT_CALL_OUTGOING: c_int = 11;
pub const BEVENT_CALL_RINGING: c_int = 12;
pub const BEVENT_CALL_PROGRESS: c_int = 13;
pub const BEVENT_CALL_ANSWERED: c_int = 14;
pub const BEVENT_CALL_ESTABLISHED: c_int = 15;
pub const BEVENT_CALL_CLOSED: c_int = 16;
pub const BEVENT_CALL_TRANSFER: c_int = 17;
pub const BEVENT_CALL_TRANSFER_FAILED: c_int = 19;
pub const BEVENT_CALL_DTMF_START: c_int = 20;
pub const BEVENT_CALL_DTMF_END: c_int = 21;
pub const BEVENT_CALL_REMOTE_SDP: c_int = 29;
pub const BEVENT_CALL_HOLD: c_int = 30;
pub const BEVENT_CALL_RESUME: c_int = 31;
pub const BEVENT_SIPSESS_FAILED: c_int = 37;
pub const BEVENT_MAX: c_int = 38;

pub const KEYCODE_REL: c_char = 0x04;

pub const DTMFMODE_RTP_EVENT: c_int = 0;
pub const DTMFMODE_SIP_INFO: c_int = 1;
pub const DTMFMODE_AUTO: c_int = 2;

pub const SDP_INACTIVE: c_int = 0;
pub const SDP_RECVONLY: c_int = 1;
pub const SDP_SENDONLY: c_int = 2;
pub const SDP_SENDRECV: c_int = 3;

pub const AUDIO_ROLE_SOURCE: c_int = 0;
pub const AUDIO_ROLE_PLAYER: c_int = 1;
pub const AUDIO_ROLE_ALERT: c_int = 2;
pub const AUDIO_MODULE_SIZE: usize = 16;
pub const AUDIO_DEVICE_SIZE: usize = 128;

#[repr(C)]
pub struct ModExport {
    pub name: *const c_char,
    _kind: *const c_char,
    _init: Option<unsafe extern "C" fn() -> c_int>,
    _close: Option<unsafe extern "C" fn() -> c_int>,
}

#[repr(C)]
pub struct Le {
    _prev: *mut Le,
    pub next: *mut Le,
    _list: *mut List,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct List {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Mod {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Config {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Ua {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Call {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Account {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Bevent {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Audio {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Stream {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct SdpMedia {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Mqueue {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Tls {
    _opaque: [u8; 0],
}

pub type TmrH = unsafe extern "C" fn(arg: *mut c_void);
pub type MqueueH = unsafe extern "C" fn(id: c_int, data: *mut c_void, arg: *mut c_void);
pub type BeventH = unsafe extern "C" fn(ev: c_int, event: *mut Bevent, arg: *mut c_void);
pub type UaExitH = unsafe extern "C" fn(arg: *mut c_void);
pub type ReSignalH = unsafe extern "C" fn(sig: c_int);
pub type CertVerifyH = unsafe extern "C" fn(ctx: *mut X509_STORE_CTX, arg: *mut c_void) -> c_int;

#[repr(C)]
pub struct Tmr {
    _le: Le,
    _llock: usize,
    _th: Option<TmrH>,
    _arg: *mut c_void,
    _jfs: u64,
    _file: *const c_char,
    _line: c_int,
}

impl Tmr {
    pub const fn zeroed() -> Tmr {
        Tmr {
            _le: Le {
                _prev: core::ptr::null_mut(),
                next: core::ptr::null_mut(),
                _list: core::ptr::null_mut(),
                data: core::ptr::null_mut(),
            },
            _llock: 0,
            _th: None,
            _arg: core::ptr::null_mut(),
            _jfs: 0,
            _file: core::ptr::null(),
            _line: 0,
        }
    }
}

pub const TMR_LAYOUT: [usize; 8] = [
    size_of::<Tmr>(),
    offset_of!(Tmr, _le),
    offset_of!(Tmr, _llock),
    offset_of!(Tmr, _th),
    offset_of!(Tmr, _arg),
    offset_of!(Tmr, _jfs),
    offset_of!(Tmr, _file),
    offset_of!(Tmr, _line),
];

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(TMR_LAYOUT[0] == 80);
    assert!(TMR_LAYOUT[1] == 0);
    assert!(TMR_LAYOUT[2] == 32);
    assert!(TMR_LAYOUT[3] == 40);
    assert!(TMR_LAYOUT[4] == 48);
    assert!(TMR_LAYOUT[5] == 56);
    assert!(TMR_LAYOUT[6] == 64);
    assert!(TMR_LAYOUT[7] == 72);
};

#[cfg(debug_assertions)]
#[repr(C)]
#[derive(Default)]
pub struct MemStat {
    pub bytes_cur: usize,
    pub blocks_cur: usize,
}

unsafe extern "C" {
    pub static mod_table: [*const ModExport; 0];

    pub fn log_level_get() -> c_int;
    pub fn log_level_set(level: c_int);
    pub fn log_enable_stdout(enable: bool);

    pub fn libre_init() -> c_int;
    pub fn libre_close();
    pub fn re_thread_async_close();
    pub fn re_main(signalh: Option<ReSignalH>) -> c_int;
    pub fn re_cancel();

    pub fn mem_deref(data: *mut c_void) -> *mut c_void;

    pub fn mqueue_alloc(mqp: *mut *mut Mqueue, h: Option<MqueueH>, arg: *mut c_void) -> c_int;
    pub fn mqueue_push(mq: *mut Mqueue, id: c_int, data: *mut c_void) -> c_int;

    pub fn tmr_init(tmr: *mut Tmr);
    pub fn tmr_start_dbg(
        tmr: *mut Tmr,
        delay: u64,
        th: Option<TmrH>,
        arg: *mut c_void,
        file: *const c_char,
        line: c_int,
    );
    pub fn tmr_cancel(tmr: *mut Tmr);

    pub fn tls_add_cafile_path(
        tls: *mut Tls,
        cafile: *const c_char,
        capath: *const c_char,
    ) -> c_int;
    pub fn tls_add_capem(tls: *const Tls, capem: *const c_char) -> c_int;
    pub fn tls_ssl_ctx(tls: *const Tls) -> *mut SSL_CTX;

    pub fn SSL_CTX_set_cert_verify_callback(
        ctx: *mut SSL_CTX,
        cb: Option<CertVerifyH>,
        arg: *mut c_void,
    );
    pub fn X509_STORE_CTX_get0_cert(ctx: *const X509_STORE_CTX) -> *mut X509;
    pub fn X509_STORE_CTX_get0_untrusted(ctx: *const X509_STORE_CTX) -> *mut stack_st_X509;
    pub fn X509_STORE_CTX_get0_param(ctx: *const X509_STORE_CTX) -> *mut X509_VERIFY_PARAM;
    pub fn X509_VERIFY_PARAM_get0_host(param: *mut X509_VERIFY_PARAM, idx: c_int) -> *mut c_char;
    pub fn X509_VERIFY_PARAM_get1_ip_asc(param: *mut X509_VERIFY_PARAM) -> *mut c_char;
    pub fn ERR_set_mark() -> c_int;
    pub fn ERR_pop_to_mark() -> c_int;

    pub fn conf_configure_buf(buf: *const u8, sz: usize) -> c_int;
    pub fn conf_path_set(path: *const c_char) -> c_int;
    pub fn conf_config() -> *mut Config;
    pub fn conf_close();

    pub fn baresip_init(cfg: *mut Config) -> c_int;
    pub fn baresip_close();

    pub fn mod_add(mp: *mut *mut Mod, me: *const ModExport) -> c_int;
    pub fn mod_close();
    pub fn mod_list() -> *mut List;
    pub fn mod_export(m: *const Mod) -> *const ModExport;

    pub fn list_head(list: *const List) -> *mut Le;
    pub fn list_count(list: *const List) -> u32;

    pub fn ua_init(software: *const c_char, udp: bool, tcp: bool, tls: bool) -> c_int;
    pub fn ua_close();
    pub fn ua_stop_all(forced: bool);
    pub fn uag_set_exit_handler(exith: Option<UaExitH>, arg: *mut c_void);
    pub fn uag_tls() -> *mut Tls;
    pub fn uag_list() -> *mut List;

    pub fn ua_alloc(uap: *mut *mut Ua, aor: *const c_char) -> c_int;
    pub fn ua_register(ua: *mut Ua) -> c_int;
    pub fn ua_destroy(ua: *mut Ua) -> c_uint;
    pub fn ua_account(ua: *const Ua) -> *mut Account;
    pub fn ua_calls(ua: *const Ua) -> *mut List;
    pub fn ua_connect(
        ua: *mut Ua,
        callp: *mut *mut Call,
        from_uri: *const c_char,
        req_uri: *const c_char,
        vmode: c_int,
    ) -> c_int;
    pub fn ua_answer(ua: *mut Ua, call: *mut Call, vmode: c_int) -> c_int;
    pub fn ua_hangup(ua: *mut Ua, call: *mut Call, scode: u16, reason: *const c_char);

    pub fn account_set_auth_user(acc: *mut Account, user: *const c_char) -> c_int;
    pub fn account_set_auth_pass(acc: *mut Account, pass: *const c_char) -> c_int;
    pub fn account_set_dtmfmode(acc: *mut Account, mode: c_int) -> c_int;
    pub fn account_dtmfmode(acc: *const Account) -> c_int;

    pub fn call_peeruri(call: *const Call) -> *const c_char;
    pub fn call_peername(call: *const Call) -> *const c_char;
    pub fn call_id(call: *const Call) -> *const c_char;
    pub fn call_scode(call: *const Call) -> u16;
    pub fn call_hold(call: *mut Call, hold: bool) -> c_int;
    pub fn call_is_onhold(call: *const Call) -> bool;
    pub fn call_refresh_allowed(call: *const Call) -> bool;
    pub fn call_send_digit(call: *mut Call, key: c_char) -> c_int;
    pub fn call_transfer(call: *mut Call, uri: *const c_char) -> c_int;
    pub fn call_replace_transfer(call: *mut Call, source_call: *mut Call) -> c_int;
    pub fn call_notify_sipfrag(call: *mut Call, scode: u16, reason: *const c_char, ...) -> c_int;
    pub fn call_audio(call: *const Call) -> *mut Audio;

    pub fn audio_strm(au: *const Audio) -> *mut Stream;
    pub fn audio_started(au: *const Audio) -> bool;
    pub fn audio_set_source(au: *mut Audio, module: *const c_char, device: *const c_char) -> c_int;
    pub fn audio_set_player(au: *mut Audio, module: *const c_char, device: *const c_char) -> c_int;
    pub fn audio_set_devicename(au: *mut Audio, src: *const c_char, play: *const c_char) -> c_int;
    pub fn audio_mute(au: *mut Audio, muted: bool);
    pub fn stream_sdpmedia(strm: *const Stream) -> *mut SdpMedia;
    pub fn sdp_media_rdir(m: *const SdpMedia) -> c_int;
    pub fn sdp_media_dir(m: *const SdpMedia) -> c_int;

    pub fn bevent_register(eh: Option<BeventH>, arg: *mut c_void) -> c_int;
    pub fn bevent_unregister(eh: Option<BeventH>);
    pub fn bevent_get_call(event: *const Bevent) -> *mut Call;
    pub fn bevent_get_ua(event: *const Bevent) -> *mut Ua;
    pub fn bevent_get_text(event: *const Bevent) -> *const c_char;
    pub fn bevent_str(ev: c_int) -> *const c_char;

    pub fn hail_sip_tmr_layout(field: usize) -> usize;
    pub fn hail_sip_uuid_clear();
    pub fn hail_sip_listen_unhandled() -> c_int;
    pub fn hail_sip_collect_addresses() -> c_int;
    pub fn hail_sip_network_reset() -> c_int;
    #[cfg(target_os = "android")]
    pub fn hail_sip_dns_start() -> c_int;
    #[cfg(target_os = "android")]
    pub fn hail_sip_dns_stop();
    pub fn hail_sip_audio_config_set(
        role: c_int,
        module: *const c_char,
        device: *const c_char,
    ) -> c_int;
    pub fn hail_sip_audio_config_get(role: c_int, device: bool) -> *const c_char;
    pub fn hail_sip_audio_probe(role: c_int, module: *const c_char, device: *const c_char)
    -> c_int;

    #[cfg(target_os = "ios")]
    pub fn audiosess_interrupt(interrupted: bool);

    #[cfg(debug_assertions)]
    pub fn mem_get_stat(mstat: *mut MemStat) -> c_int;
}
