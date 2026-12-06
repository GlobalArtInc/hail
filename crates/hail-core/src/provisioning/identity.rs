use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hail_proto::keys::CaPin;
use hail_proto::profile::{Account, CredentialMode, Edge, Transport};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Serialize)]
struct Registrar<'a> {
    aor: &'a str,
    credential_mode: &'a CredentialMode,
    edge: Option<&'a Edge>,
    server: &'a str,
    domain: &'a str,
    port: Option<u16>,
    registrar: Option<&'a str>,
    outbound_proxy: Option<&'a str>,
    force_outbound_proxy: bool,
    transport: &'a Transport,
    custom_dns: &'a [String],
    allow_self_signed: bool,
    ca_pins: &'a [CaPin],
}

pub(crate) fn registrar_digest(account: &Account) -> Option<String> {
    let server = &account.sip_server;
    let registrar = Registrar {
        aor: &account.aor,
        credential_mode: &account.credential_mode,
        edge: account.edge.as_ref(),
        server: &server.id,
        domain: &server.domain,
        port: server.port,
        registrar: server.registrar.as_deref(),
        outbound_proxy: server.outbound_proxy.as_deref(),
        force_outbound_proxy: server.force_outbound_proxy,
        transport: &server.transport,
        custom_dns: &server.custom_dns,
        allow_self_signed: server.allow_self_signed,
        ca_pins: &server.ca_pins,
    };
    let encoded = serde_json::to_vec(&registrar).ok()?;
    Some(URL_SAFE_NO_PAD.encode(Sha256::digest(&encoded)))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const PIN: &str = "sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

    fn base() -> Value {
        json!({
            "id": "first",
            "aor": "sip:first@pbx.example",
            "credential_mode": "static",
            "sip_server": { "id": "pbx", "domain": "pbx.example" }
        })
    }

    fn digest(account: Value) -> String {
        registrar_digest(&serde_json::from_value(account).unwrap()).unwrap()
    }

    fn changed(path: &[&str], value: Value) -> Value {
        let mut account = base();
        let (last, parents) = path.split_last().unwrap();
        let mut node = &mut account;
        for key in parents {
            node = node.get_mut(*key).unwrap();
        }
        node[*last] = value;
        account
    }

    #[test]
    fn a_new_place_to_send_the_digest_to_changes_the_registrar() {
        let before = digest(base());
        for (path, value) in [
            (&["sip_server", "domain"][..], json!("other.example")),
            (&["sip_server", "port"][..], json!(5070)),
            (&["sip_server", "registrar"][..], json!("sip:reg.example")),
            (
                &["sip_server", "outbound_proxy"][..],
                json!("sip:proxy.example"),
            ),
            (&["sip_server", "force_outbound_proxy"][..], json!(true)),
            (&["sip_server", "transport"][..], json!("tls")),
            (&["sip_server", "custom_dns"][..], json!(["192.0.2.53"])),
            (&["sip_server", "allow_self_signed"][..], json!(true)),
            (&["sip_server", "id"][..], json!("pbx-2")),
            (&["sip_server", "ca_pins"][..], json!([PIN])),
            (&["aor"][..], json!("sip:first@other.example")),
            (&["credential_mode"][..], json!("ephemeral")),
        ] {
            assert_ne!(digest(changed(path, value)), before, "{path:?}");
        }
    }

    fn edge(uri: &str) -> Value {
        let mut edge = base();
        edge["credential_mode"] = json!("edge");
        edge["edge"] = json!({ "uri": uri });
        edge["requires"] = json!(["edge"]);
        edge
    }

    #[test]
    fn an_edge_account_has_a_registrar_of_its_own() {
        assert_ne!(digest(edge("sips:edge.example")), digest(base()));
    }

    #[test]
    fn another_edge_is_another_registrar() {
        assert_ne!(
            digest(edge("sips:edge.example")),
            digest(edge("sips:edge-2.example"))
        );
    }

    #[test]
    fn labels_and_line_settings_keep_the_registrar() {
        let before = digest(base());
        for (path, value) in [
            (&["display_name"][..], json!("Front desk")),
            (&["call_display"][..], json!("+1 555 0100")),
            (&["sip_server", "label"][..], json!("Office PBX")),
            (&["sip_server", "register_expires"][..], json!(600)),
            (&["sip_server", "voicemail_number"][..], json!("*97")),
        ] {
            assert_eq!(digest(changed(path, value)), before, "{path:?}");
        }
    }
}
