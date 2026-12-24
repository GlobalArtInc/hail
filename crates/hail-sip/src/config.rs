use std::ffi::CString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::audio::PreparedAudio;
use crate::error::{EngineError, Limit};
use crate::secret::Secret;
use crate::uri::{Endpoint, MAX_URI_LEN, MAX_USER_LEN, Scheme, SipUri, parse_auth_user};

pub const MAX_ACCOUNTS: usize = 16;
pub const MAX_CALLS: usize = 8;
pub const MAX_DTMF_DIGITS: usize = 32;
pub const MAX_PENDING_TRANSFERS: usize = 4;

const MIN_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_TIMEOUT: Duration = Duration::from_secs(300);

const MAX_USER_AGENT_LEN: usize = 128;
const MAX_AUDIO_PATH_LEN: usize = 120;
const MAX_DATA_DIR_LEN: usize = 200;
const MAX_PASSWORD_LEN: usize = 256;
const MAX_EVENT_BUFFER: usize = 65_536;
const MAX_COMMAND_QUEUE: usize = 1_024;
const MIN_REGISTER_EXPIRES: u32 = 30;
const MAX_REGISTER_EXPIRES: u32 = 86_400;
const INCOMING_CALL_TIMEOUT_SECS: u32 = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EngineConfig {
    pub user_agent: String,
    pub tls_trust: TlsTrust,
    pub tls_policy: TlsPolicy,
    pub event_buffer: usize,
    pub command_queue: usize,
    pub audio: AudioConfig,
    pub data_dir: PathBuf,
    #[cfg(target_os = "android")]
    pub dns_servers: Vec<std::net::IpAddr>,
    pub instance_uuid: Option<Uuid>,
    pub transfer_request_timeout: Duration,
    pub transfer_outcome_timeout: Duration,
    pub hold_outcome_timeout: Duration,
}

impl EngineConfig {
    pub const DEFAULT_USER_AGENT: &'static str = "Hail";
    pub const DEFAULT_EVENT_BUFFER: usize = 256;
    pub const DEFAULT_COMMAND_QUEUE: usize = 64;
    pub const DEFAULT_TRANSFER_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
    pub const DEFAULT_TRANSFER_OUTCOME_TIMEOUT: Duration = Duration::from_secs(90);
    pub const DEFAULT_HOLD_OUTCOME_TIMEOUT: Duration = Duration::from_secs(32);
}

impl Default for EngineConfig {
    fn default() -> EngineConfig {
        EngineConfig {
            user_agent: EngineConfig::DEFAULT_USER_AGENT.to_owned(),
            tls_trust: TlsTrust::SystemRoots,
            tls_policy: TlsPolicy::VerifyServer,
            event_buffer: EngineConfig::DEFAULT_EVENT_BUFFER,
            command_queue: EngineConfig::DEFAULT_COMMAND_QUEUE,
            audio: AudioConfig::Platform,
            data_dir: PathBuf::new(),
            #[cfg(target_os = "android")]
            dns_servers: Vec::new(),
            instance_uuid: None,
            transfer_request_timeout: EngineConfig::DEFAULT_TRANSFER_REQUEST_TIMEOUT,
            transfer_outcome_timeout: EngineConfig::DEFAULT_TRANSFER_OUTCOME_TIMEOUT,
            hold_outcome_timeout: EngineConfig::DEFAULT_HOLD_OUTCOME_TIMEOUT,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TlsTrust {
    SystemRoots,
    CaFiles(Vec<PathBuf>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum TlsPolicy {
    #[default]
    VerifyServer,
    AllowInsecureTls,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum AudioConfig {
    #[default]
    Platform,
    Files {
        source: PathBuf,
        sink: PathBuf,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Transport {
    Udp,
    Tcp,
    #[default]
    Tls,
}

impl Transport {
    fn param(self) -> &'static str {
        match self {
            Transport::Udp => "udp",
            Transport::Tcp => "tcp",
            Transport::Tls => "tls",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum SrtpMode {
    Off,
    #[default]
    Optional,
    Required,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum DtmfMode {
    Rfc4733,
    SipInfo,
    #[default]
    Auto,
}

impl DtmfMode {
    fn param(self) -> &'static str {
        match self {
            DtmfMode::Rfc4733 => "rtpevent",
            DtmfMode::SipInfo => "info",
            DtmfMode::Auto => "auto",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Codec {
    Opus,
    G722,
    Pcmu,
    Pcma,
}

impl Codec {
    pub const DEFAULT_ORDER: [Codec; 4] = [Codec::Opus, Codec::G722, Codec::Pcmu, Codec::Pcma];

    fn baresip_name(self) -> &'static str {
        match self {
            Codec::Opus => "opus/48000/2",
            Codec::G722 => "G722/16000/1",
            Codec::Pcmu => "PCMU/8000/1",
            Codec::Pcma => "PCMA/8000/1",
        }
    }
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct AccountConfig {
    pub aor: String,
    pub auth_user: Option<String>,
    pub password: Secret,
    pub port: Option<u16>,
    pub transport: Transport,
    pub srtp: SrtpMode,
    pub outbound_proxy: Option<String>,
    pub register_expires: u32,
    pub stun_server: Option<String>,
    pub codecs: Vec<Codec>,
    pub outbound: bool,
    pub dtmf_mode: DtmfMode,
}

impl AccountConfig {
    pub const DEFAULT_REGISTER_EXPIRES: u32 = 600;

    pub fn new(aor: impl Into<String>, password: Secret) -> AccountConfig {
        AccountConfig {
            aor: aor.into(),
            auth_user: None,
            password,
            port: None,
            transport: Transport::Tls,
            srtp: SrtpMode::Optional,
            outbound_proxy: None,
            register_expires: AccountConfig::DEFAULT_REGISTER_EXPIRES,
            stun_server: None,
            codecs: Codec::DEFAULT_ORDER.to_vec(),
            outbound: false,
            dtmf_mode: DtmfMode::Auto,
        }
    }
}

pub(crate) struct PreparedEngine {
    pub(crate) conf: Vec<u8>,
    pub(crate) user_agent: CString,
    pub(crate) trust: Option<TlsTrust>,
    pub(crate) event_buffer: usize,
    pub(crate) command_queue: usize,
    pub(crate) instance: Option<Instance>,
    pub(crate) policy: AccountPolicy,
    pub(crate) transfer_request_timeout: Duration,
    pub(crate) transfer_outcome_timeout: Duration,
    pub(crate) hold_outcome_timeout: Duration,
    pub(crate) audio: PreparedAudio,
}

pub(crate) struct Instance {
    pub(crate) dir: PathBuf,
    pub(crate) dir_text: CString,
    pub(crate) uuid: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AccountPolicy {
    pub(crate) tls_policy: TlsPolicy,
    pub(crate) has_instance: bool,
}

pub(crate) struct PreparedAccount {
    pub(crate) line: CString,
    pub(crate) auth_user: CString,
    pub(crate) password: Zeroizing<Vec<u8>>,
    pub(crate) aor: String,
    pub(crate) tls: bool,
    pub(crate) srtp: bool,
    pub(crate) outbound: bool,
    pub(crate) dtmf_mode: DtmfMode,
}

impl std::fmt::Debug for PreparedAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedAccount")
            .field("line", &self.line)
            .field("auth_user", &self.auth_user)
            .finish_non_exhaustive()
    }
}

impl PreparedAccount {
    pub(crate) fn password_ptr(&self) -> *const core::ffi::c_char {
        self.password.as_ptr().cast()
    }
}

pub(crate) fn check_policy(
    account: &PreparedAccount,
    policy: AccountPolicy,
) -> Result<(), EngineError> {
    if account.srtp && policy.tls_policy == TlsPolicy::AllowInsecureTls {
        return Err(EngineError::InsecureTlsWithSrtp);
    }
    if account.outbound && !policy.has_instance {
        return Err(EngineError::InvalidConfig(
            "outbound needs an engine instance_uuid",
        ));
    }
    Ok(())
}

pub(crate) fn prepare_engine(config: &EngineConfig) -> Result<PreparedEngine, EngineError> {
    let user_agent = &config.user_agent;
    if user_agent.is_empty() || !user_agent.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return Err(EngineError::InvalidConfig(
            "user_agent must be printable ASCII and not empty",
        ));
    }
    if user_agent.len() > MAX_USER_AGENT_LEN {
        return Err(EngineError::LimitExceeded(Limit::FieldLength));
    }
    if config.event_buffer == 0 || config.event_buffer > MAX_EVENT_BUFFER {
        return Err(EngineError::InvalidConfig(
            "event_buffer must be between 1 and 65536",
        ));
    }
    if config.command_queue == 0 || config.command_queue > MAX_COMMAND_QUEUE {
        return Err(EngineError::InvalidConfig(
            "command_queue must be between 1 and 1024",
        ));
    }
    if !(MIN_TIMEOUT..=MAX_TIMEOUT).contains(&config.transfer_request_timeout) {
        return Err(EngineError::InvalidConfig(
            "transfer_request_timeout must be between 1 and 300 seconds",
        ));
    }
    if !(MIN_TIMEOUT..=MAX_TIMEOUT).contains(&config.transfer_outcome_timeout) {
        return Err(EngineError::InvalidConfig(
            "transfer_outcome_timeout must be between 1 and 300 seconds",
        ));
    }
    if !(MIN_TIMEOUT..=MAX_TIMEOUT).contains(&config.hold_outcome_timeout) {
        return Err(EngineError::InvalidConfig(
            "hold_outcome_timeout must be between 1 and 300 seconds",
        ));
    }
    let trust = match config.tls_policy {
        TlsPolicy::VerifyServer => Some(check_trust(&config.tls_trust)?),
        TlsPolicy::AllowInsecureTls => None,
    };
    let conf = render_engine_conf(config.tls_policy, &config.audio)?;
    #[cfg(target_os = "android")]
    let conf = {
        let mut rendered = conf;
        for ip in config.dns_servers.iter().take(4) {
            let server = std::net::SocketAddr::new(*ip, 53);
            writeln!(rendered, "dns_server\t{server}").map_err(|_| EngineError::Internal)?;
        }
        rendered
    };
    let audio = PreparedAudio::new(&config.audio)?;
    let user_agent = CString::new(user_agent.as_str())
        .map_err(|_| EngineError::InvalidConfig("user_agent contains NUL"))?;
    let instance = match config.instance_uuid {
        Some(uuid) => Some(prepare_instance(&config.data_dir, uuid)?),
        None => None,
    };
    Ok(PreparedEngine {
        conf: conf.into_bytes(),
        user_agent,
        trust,
        event_buffer: config.event_buffer,
        command_queue: config.command_queue,
        policy: AccountPolicy {
            tls_policy: config.tls_policy,
            has_instance: instance.is_some(),
        },
        instance,
        transfer_request_timeout: config.transfer_request_timeout,
        transfer_outcome_timeout: config.transfer_outcome_timeout,
        hold_outcome_timeout: config.hold_outcome_timeout,
        audio,
    })
}

fn prepare_instance(dir: &Path, uuid: Uuid) -> Result<Instance, EngineError> {
    let text = dir
        .to_str()
        .ok_or(EngineError::InvalidConfig("data_dir must be UTF-8"))?;
    if !dir.is_absolute() {
        return Err(EngineError::InvalidConfig(
            "data_dir must be an absolute path when instance_uuid is set",
        ));
    }
    if text.len() > MAX_DATA_DIR_LEN {
        return Err(EngineError::LimitExceeded(Limit::FieldLength));
    }
    if dir.exists() && !dir.is_dir() {
        return Err(EngineError::InvalidConfig("data_dir is not a directory"));
    }
    let dir_text =
        CString::new(text).map_err(|_| EngineError::InvalidConfig("data_dir contains NUL"))?;
    Ok(Instance {
        dir: dir.to_path_buf(),
        dir_text,
        uuid: uuid.hyphenated().to_string(),
    })
}

fn check_trust(trust: &TlsTrust) -> Result<TlsTrust, EngineError> {
    if let TlsTrust::CaFiles(files) = trust {
        if files.is_empty() {
            return Err(EngineError::InvalidConfig(
                "CaFiles must name at least one file",
            ));
        }
        for file in files {
            if file.to_str().is_none_or(|text| text.contains('\0')) {
                return Err(EngineError::InvalidConfig("CA file path must be UTF-8"));
            }
            if !file.is_file() {
                return Err(EngineError::InvalidConfig("CA file does not exist"));
            }
        }
    }
    Ok(trust.clone())
}

pub(crate) fn render_engine_conf(
    policy: TlsPolicy,
    audio: &AudioConfig,
) -> Result<String, EngineError> {
    let verify = match policy {
        TlsPolicy::VerifyServer => "yes",
        TlsPolicy::AllowInsecureTls => "no",
    };
    let (player, source) = audio_devices(audio)?;
    let mut conf = String::new();
    let lines = [
        ("sip_listen", "0.0.0.0:0".to_owned()),
        ("sip_transports", "udp,tcp,tls".to_owned()),
        ("sip_verify_server", verify.to_owned()),
        ("call_accept", "yes".to_owned()),
        ("call_max_calls", MAX_CALLS.to_string()),
        ("call_local_timeout", INCOMING_CALL_TIMEOUT_SECS.to_string()),
        ("call_hold_other_calls", "no".to_owned()),
        ("audio_player", player.clone()),
        ("audio_alert", player),
        ("audio_source", source),
    ];
    for (key, value) in lines {
        writeln!(conf, "{key}\t{value}").map_err(|_| EngineError::Internal)?;
    }
    Ok(conf)
}

fn audio_devices(audio: &AudioConfig) -> Result<(String, String), EngineError> {
    match audio {
        AudioConfig::Platform => platform_audio(),
        AudioConfig::Files { source, sink } => {
            let source_text = audio_path(source)?;
            let sink_text = audio_path(sink)?;
            if !source.is_file() {
                return Err(EngineError::InvalidConfig(
                    "audio source file does not exist",
                ));
            }
            if !sink.parent().is_some_and(Path::is_dir) {
                return Err(EngineError::InvalidConfig(
                    "audio sink directory does not exist",
                ));
            }
            Ok((
                format!("aufile,{sink_text}"),
                format!("aufile,{source_text}"),
            ))
        }
    }
}

#[cfg(target_os = "macos")]
fn platform_audio() -> Result<(String, String), EngineError> {
    Ok((
        "coreaudio,default".to_owned(),
        "coreaudio,default".to_owned(),
    ))
}

#[cfg(target_os = "ios")]
fn platform_audio() -> Result<(String, String), EngineError> {
    Ok((
        "audiounit,default".to_owned(),
        "audiounit,default".to_owned(),
    ))
}

#[cfg(target_os = "android")]
fn platform_audio() -> Result<(String, String), EngineError> {
    Ok(("aaudio,default".to_owned(), "aaudio,default".to_owned()))
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
fn platform_audio() -> Result<(String, String), EngineError> {
    Err(EngineError::Unsupported(
        "no platform audio driver is built for this OS; use file audio",
    ))
}

pub(crate) fn audio_path(path: &Path) -> Result<&str, EngineError> {
    let text = path
        .to_str()
        .ok_or(EngineError::InvalidConfig("audio file path must be UTF-8"))?;
    if text.len() > MAX_AUDIO_PATH_LEN {
        return Err(EngineError::LimitExceeded(Limit::FieldLength));
    }
    let clean = path.is_absolute()
        && text
            .chars()
            .all(|c| !c.is_control() && !c.is_whitespace() && c != ',' && c != ';');
    if !clean {
        return Err(EngineError::InvalidConfig(
            "audio file path must be absolute without whitespace, commas or semicolons",
        ));
    }
    Ok(text)
}

pub(crate) fn prepare_account(config: &AccountConfig) -> Result<PreparedAccount, EngineError> {
    let aor = SipUri::parse(&config.aor, "aor must be sip:user@host")?;
    let user = aor
        .user
        .clone()
        .ok_or(EngineError::InvalidArgument("aor must contain a user part"))?;
    if aor.scheme == Scheme::Sips && config.transport != Transport::Tls {
        return Err(EngineError::InvalidConfig("a sips: aor requires TLS"));
    }
    if config.srtp != SrtpMode::Off && config.transport != Transport::Tls {
        return Err(EngineError::InvalidConfig(
            "SRTP keys are only offered over TLS",
        ));
    }
    if config.port == Some(0) {
        return Err(EngineError::InvalidConfig("port must not be zero"));
    }
    if !(MIN_REGISTER_EXPIRES..=MAX_REGISTER_EXPIRES).contains(&config.register_expires) {
        return Err(EngineError::InvalidConfig(
            "register_expires must be between 30 and 86400 seconds",
        ));
    }
    let auth_user = match &config.auth_user {
        Some(name) if name.len() > MAX_USER_LEN => {
            return Err(EngineError::LimitExceeded(Limit::FieldLength));
        }
        Some(name) => parse_auth_user(name).ok_or(EngineError::InvalidArgument(
            "auth_user has invalid characters",
        ))?,
        None => user.clone(),
    };
    let codecs = codec_list(&config.codecs)?;
    let transport = config.transport.param();
    let registrar = aor.endpoint.clone().with_default_port(config.port);
    let scheme = match aor.scheme {
        Scheme::Sip => "sip",
        Scheme::Sips => "sips",
    };

    let mut line = format!(
        "<{scheme}:{user}@{registrar};transport={transport}>;regint={};answermode=manual;mwi=no;call_transfer=yes;dtmfmode={};audio_codecs={codecs}",
        config.register_expires,
        config.dtmf_mode.param()
    );
    let proxy = match &config.outbound_proxy {
        Some(proxy) => Some(Endpoint::parse(
            proxy,
            "outbound_proxy must be host[:port]",
        )?),
        None if config.outbound => Some(registrar.clone()),
        None => None,
    };
    if let Some(proxy) = proxy {
        line.push_str(&format!(";outbound=\"sip:{proxy};transport={transport}\""));
    }
    if config.outbound {
        line.push_str(";sipnat=outbound");
    }
    match config.srtp {
        SrtpMode::Off => {}
        SrtpMode::Optional => line.push_str(";mediaenc=srtp"),
        SrtpMode::Required => line.push_str(";mediaenc=srtp-mand"),
    }
    if let Some(stun) = &config.stun_server {
        let stun = Endpoint::parse(stun, "stun_server must be host[:port]")?;
        line.push_str(&format!(";medianat=stun;stunserver=\"stun:{stun}\""));
    }

    let password = prepare_password(&config.password)?;
    let line =
        CString::new(line).map_err(|_| EngineError::InvalidArgument("account contains NUL"))?;
    let auth_user = CString::new(auth_user)
        .map_err(|_| EngineError::InvalidArgument("auth_user has invalid characters"))?;
    Ok(PreparedAccount {
        line,
        auth_user,
        password,
        aor: format!("{scheme}:{user}@{registrar}"),
        tls: config.transport == Transport::Tls,
        srtp: config.srtp != SrtpMode::Off,
        outbound: config.outbound,
        dtmf_mode: config.dtmf_mode,
    })
}

fn codec_list(codecs: &[Codec]) -> Result<String, EngineError> {
    if codecs.is_empty() || codecs.len() > Codec::DEFAULT_ORDER.len() {
        return Err(EngineError::InvalidConfig(
            "codecs must list one to four codecs",
        ));
    }
    for (i, codec) in codecs.iter().enumerate() {
        if codecs[..i].contains(codec) {
            return Err(EngineError::InvalidConfig("codecs must not repeat"));
        }
    }
    Ok(codecs
        .iter()
        .map(|codec| codec.baresip_name())
        .collect::<Vec<_>>()
        .join(","))
}

fn prepare_password(password: &Secret) -> Result<Zeroizing<Vec<u8>>, EngineError> {
    let bytes = password.expose().as_bytes();
    if bytes.is_empty() {
        return Err(EngineError::InvalidArgument("password must not be empty"));
    }
    if bytes.len() > MAX_PASSWORD_LEN {
        return Err(EngineError::LimitExceeded(Limit::FieldLength));
    }
    if bytes.contains(&0) {
        return Err(EngineError::InvalidArgument("password contains NUL"));
    }
    let mut buffer = Zeroizing::new(Vec::with_capacity(bytes.len() + 1));
    buffer.extend_from_slice(bytes);
    buffer.push(0);
    Ok(buffer)
}

pub(crate) fn prepare_target(target: &str) -> Result<CString, EngineError> {
    let uri = SipUri::parse_target(target, "target must be sip:user@host")?;
    if uri.user.is_none() {
        return Err(EngineError::InvalidArgument(
            "target must contain a user part",
        ));
    }
    CString::new(uri.to_string()).map_err(|_| EngineError::InvalidArgument("target contains NUL"))
}

pub(crate) fn prepare_refer_target(text: &str) -> Result<CString, EngineError> {
    if text.len() >= MAX_URI_LEN - 1 {
        return Err(EngineError::LimitExceeded(Limit::UriLength));
    }
    let trimmed = text.trim_matches(|c| c == ' ' || c == '\t');
    let inner = match trimmed.strip_prefix('<') {
        Some(rest) => rest
            .strip_suffix('>')
            .ok_or(EngineError::InvalidArgument("target must be sip:user@host"))?,
        None => trimmed,
    };
    prepare_target(inner)
}

pub(crate) fn prepare_digits(digits: &str) -> Result<Vec<u8>, EngineError> {
    if digits.is_empty() {
        return Err(EngineError::InvalidArgument("digits must not be empty"));
    }
    if digits.len() > MAX_DTMF_DIGITS {
        return Err(EngineError::LimitExceeded(Limit::DtmfDigits));
    }
    if !digits.bytes().all(dtmf_digit) {
        return Err(EngineError::InvalidArgument(
            "digits may only contain 0-9, *, # and A-D",
        ));
    }
    Ok(digits.as_bytes().to_vec())
}

pub(crate) fn dtmf_digit(digit: u8) -> bool {
    matches!(digit, b'0'..=b'9' | b'*' | b'#' | b'A'..=b'D')
}

pub(crate) fn reject_status(status: u16) -> Result<&'static core::ffi::CStr, EngineError> {
    if !(400..=699).contains(&status) {
        return Err(EngineError::InvalidArgument(
            "reject status must be between 400 and 699",
        ));
    }
    Ok(status_phrase(status))
}

pub(crate) fn status_phrase(status: u16) -> &'static core::ffi::CStr {
    match status {
        100 => c"Trying",
        180 => c"Ringing",
        200 => c"OK",
        400 => c"Bad Request",
        403 => c"Forbidden",
        404 => c"Not Found",
        480 => c"Temporarily Unavailable",
        481 => c"Call/Transaction Does Not Exist",
        486 => c"Busy Here",
        488 => c"Not Acceptable Here",
        503 => c"Service Unavailable",
        600 => c"Busy Everywhere",
        603 => c"Decline",
        _ => c"Rejected",
    }
}
