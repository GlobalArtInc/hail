use hail_proto::Timestamp;
use hail_proto::admin::{
    AdminNat, AdminNatMode, AdminSipServer, SipServerFields, SipServerSummary,
};
use hail_proto::keys::CaPin;
use hail_proto::problem::FieldErrorCode;
use hail_proto::profile::{CredentialMode, Nat, NatMode, SipServer};
use serde_json::{Map, Value};
use uuid::Uuid;

use super::fields::{Fields, Item};
use super::problem::Problem;
use super::sip_rules::{
    MAX_CA_PINS, MAX_HOST_CHARS, MAX_NAME_CHARS, MAX_PIN_CHARS, MAX_STUN_URLS, MAX_URI_CHARS,
    MAX_VOICEMAIL_CHARS, is_host_name, is_sip_uri, is_stun_url, is_voicemail_number,
};
use super::wire::etag;
use crate::store::StoreError;
use crate::store::sip_admin_servers::AdminServerRow;

pub const KIND: &str = "sip_server";

pub fn host(fields: &mut Fields, name: &str, value: Option<String>) -> Option<String> {
    let value = value?;
    if is_host_name(&value) {
        Some(value)
    } else {
        fields.fail(name, FieldErrorCode::Invalid);
        None
    }
}

fn optional<T>(
    fields: &mut Fields,
    name: &str,
    value: Option<Option<String>>,
    check: impl Fn(&str) -> bool,
    wrap: impl Fn(String) -> T,
) -> Option<Option<T>> {
    match value? {
        None => Some(None),
        Some(text) if check(&text) => Some(Some(wrap(text))),
        Some(_) => {
            fields.fail(name, FieldErrorCode::Invalid);
            None
        }
    }
}

fn stun_urls(nat: &mut Fields, items: Vec<Item>) -> Option<Vec<String>> {
    let mut urls = Vec::with_capacity(items.len());
    let mut failure = None;
    for item in items {
        let checked = item.text.and_then(|url| {
            if is_stun_url(&url) {
                Ok(url)
            } else {
                Err(FieldErrorCode::Invalid)
            }
        });
        match checked {
            Ok(url) => urls.push(url),
            Err(code) => {
                failure.get_or_insert(code);
            }
        }
    }
    match failure {
        Some(code) => {
            nat.fail("urls", code);
            None
        }
        None => Some(urls),
    }
}

fn nat(fields: &mut Fields) -> Option<AdminNat> {
    let mut nat = fields.object("nat")?;
    let mode = nat.choice::<AdminNatMode>("mode");
    let urls = nat
        .texts("urls", MAX_STUN_URLS, MAX_URI_CHARS)
        .and_then(|items| stun_urls(&mut nat, items));
    match (mode, urls.as_ref().map(Vec::is_empty)) {
        (Some(AdminNatMode::Stun), Some(true)) => nat.fail("urls", FieldErrorCode::Required),
        (Some(AdminNatMode::None), Some(false)) => nat.fail("urls", FieldErrorCode::Invalid),
        _ => {}
    }
    fields.absorb(nat);
    let mode = mode?;
    let urls = urls?;
    match (mode, urls.is_empty()) {
        (AdminNatMode::Stun, true) | (AdminNatMode::None, false) => None,
        _ => Some(AdminNat { mode, urls }),
    }
}

pub fn ca_pins(fields: &mut Fields) -> Option<Vec<CaPin>> {
    let items = fields.texts("ca_pins", MAX_CA_PINS, MAX_PIN_CHARS)?;
    let total = items.len();
    let mut pins = Vec::with_capacity(total);
    for item in items {
        let pin = item
            .text
            .and_then(|text| text.parse::<CaPin>().map_err(|_| FieldErrorCode::Invalid));
        match pin {
            Ok(pin) => pins.push(pin),
            Err(code) => fields.fail(&item.field, code),
        }
    }
    (pins.len() == total).then_some(pins)
}

pub fn stage_one_mode(fields: &mut Fields, mode: Option<CredentialMode>) -> Option<CredentialMode> {
    match mode? {
        CredentialMode::Static => Some(CredentialMode::Static),
        CredentialMode::Edge | CredentialMode::Ephemeral => {
            fields.fail("credential_mode", FieldErrorCode::Invalid);
            None
        }
    }
}

pub fn parse_fields(map: Map<String, Value>) -> Result<SipServerFields, Problem<'static>> {
    let mut f = Fields::new(map);
    let label = f.text("label", MAX_NAME_CHARS);
    let domain = f.text("domain", MAX_HOST_CHARS);
    let domain = host(&mut f, "domain", domain);
    let port = f.nullable_integer("port", 1, 65535);
    let registrar = f.nullable_text("registrar", MAX_HOST_CHARS);
    let registrar = optional(&mut f, "registrar", registrar, is_host_name, |text| text);
    let outbound_proxy = f.nullable_text("outbound_proxy", MAX_URI_CHARS);
    let outbound_proxy = optional(
        &mut f,
        "outbound_proxy",
        outbound_proxy,
        is_sip_uri,
        |text| text,
    );
    let register = f.boolean("register");
    let register_expires = f.integer("register_expires", 60, 86_400);
    let transport = f.choice("transport");
    let srtp = f.choice("srtp");
    let allow_self_signed = f.boolean("allow_self_signed");
    let ca_pins = ca_pins(&mut f);
    let rport = f.boolean("rport");
    let keepalive = f.nullable_integer("keepalive", 5, 300);
    let nat = nat(&mut f);
    let dtmf = f.choice("dtmf");
    let voicemail = f.nullable_text("voicemail_number", MAX_VOICEMAIL_CHARS);
    let voicemail_number = optional(
        &mut f,
        "voicemail_number",
        voicemail,
        is_voicemail_number,
        |text| text,
    );
    let mode = f.choice("credential_mode");
    let credential_mode = stage_one_mode(&mut f, mode);
    let value = (|| {
        Some(SipServerFields {
            label: label?,
            domain: domain?,
            port: port?.and_then(|port| u16::try_from(port).ok()),
            registrar: registrar?,
            outbound_proxy: outbound_proxy?,
            register: register?,
            register_expires: u32::try_from(register_expires?).ok()?,
            transport: transport?,
            srtp: srtp?,
            allow_self_signed: allow_self_signed?,
            ca_pins: ca_pins?,
            rport: rport?,
            keepalive: keepalive?.and_then(|value| u32::try_from(value).ok()),
            nat: nat?,
            dtmf: dtmf?,
            voicemail_number: voicemail_number?,
            credential_mode: credential_mode?,
        })
    })();
    f.finish(value)
}

pub fn to_profile(fields: &SipServerFields) -> SipServer {
    SipServer {
        id: String::new(),
        domain: fields.domain.clone(),
        label: Some(fields.label.clone()),
        port: fields.port,
        registrar: fields.registrar.clone(),
        outbound_proxy: fields.outbound_proxy.clone(),
        force_outbound_proxy: false,
        register: fields.register,
        register_expires: fields.register_expires,
        transport: fields.transport,
        srtp: fields.srtp,
        allow_self_signed: fields.allow_self_signed,
        ca_pins: fields.ca_pins.clone(),
        rport: fields.rport,
        keepalive: fields.keepalive,
        nat: Nat {
            mode: match fields.nat.mode {
                AdminNatMode::None => NatMode::None,
                AdminNatMode::Stun => NatMode::Stun,
            },
            urls: fields.nat.urls.clone(),
        },
        custom_dns: Vec::new(),
        port_ranges: None,
        dial_plan: Vec::new(),
        voicemail_number: fields.voicemail_number.clone(),
        pai: false,
        dtmf: fields.dtmf,
    }
}

pub fn fields_of(row: &AdminServerRow) -> Result<SipServerFields, StoreError> {
    let server = &row.row.server;
    let mode = match server.nat.mode {
        NatMode::None => AdminNatMode::None,
        NatMode::Stun => AdminNatMode::Stun,
        NatMode::Ice | NatMode::Turn => return Err(StoreError::Malformed("settings")),
    };
    Ok(SipServerFields {
        label: server.label().to_owned(),
        domain: server.domain.clone(),
        port: server.port,
        registrar: server.registrar.clone(),
        outbound_proxy: server.outbound_proxy.clone(),
        register: server.register,
        register_expires: server.register_expires,
        transport: server.transport,
        srtp: server.srtp,
        allow_self_signed: server.allow_self_signed,
        ca_pins: server.ca_pins.clone(),
        rport: server.rport,
        keepalive: server.keepalive,
        nat: AdminNat {
            mode,
            urls: server.nat.urls.clone(),
        },
        dtmf: server.dtmf,
        voicemail_number: server.voicemail_number.clone(),
        credential_mode: row.default_credential_mode,
    })
}

pub fn count(value: i64) -> u64 {
    u64::try_from(value).unwrap_or_default()
}

pub fn server_etag(id: Uuid, version: i64) -> String {
    etag(KIND, id, version)
}

pub fn detail(row: &AdminServerRow) -> Result<AdminSipServer, StoreError> {
    Ok(AdminSipServer {
        fields: fields_of(row)?,
        id: row.row.id.to_string(),
        account_count: count(row.account_count),
        created_at: Timestamp::new(row.row.created_at),
        updated_at: Timestamp::new(row.row.updated_at),
        etag: server_etag(row.row.id, row.version),
    })
}

pub fn summary(row: &AdminServerRow) -> SipServerSummary {
    let server = &row.row.server;
    SipServerSummary {
        id: row.row.id.to_string(),
        label: server.label().to_owned(),
        domain: server.domain.clone(),
        port: server.port,
        transport: server.transport,
        srtp: server.srtp,
        register_expires: server.register_expires,
        credential_mode: row.default_credential_mode,
        account_count: count(row.account_count),
        etag: server_etag(row.row.id, row.version),
    }
}

pub fn audit_view(fields: &SipServerFields) -> Map<String, Value> {
    match serde_json::to_value(fields) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}
