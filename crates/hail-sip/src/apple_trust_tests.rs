use std::ffi::c_long;
use std::sync::OnceLock;

use core_foundation::date::CFDate;
use core_foundation_sys::date::kCFAbsoluteTimeIntervalSince1970;
use openssl_sys::{
    ERR_clear_error, ERR_peek_last_error, OPENSSL_sk_free, OPENSSL_sk_new_null, OPENSSL_sk_push,
    X509_STORE, X509_STORE_CTX_free, X509_STORE_CTX_get_error, X509_STORE_CTX_init,
    X509_STORE_CTX_new, X509_STORE_free, X509_STORE_new, X509_VERIFY_PARAM_set1_host,
    X509_VERIFY_PARAM_set1_ip, X509_free, d2i_X509,
};
use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, date_time_ymd,
};
use security_framework_sys::base::errSecCreateChainFailed;
use security_framework_sys::trust::{
    SecTrustGetNetworkFetchAllowed, SecTrustSetAnchorCertificates,
    SecTrustSetAnchorCertificatesOnly, SecTrustSetVerifyDate,
};

use super::*;

const NAME: &str = "sip.example.test";
const ADDRESS: [u8; 4] = [192, 0, 2, 10];

struct Pki {
    root: Vec<u8>,
    other_root: Vec<u8>,
    intermediate: Vec<u8>,
    leaf: Vec<u8>,
    address_leaf: Vec<u8>,
}

impl Pki {
    fn chain(&self) -> Vec<Vec<u8>> {
        vec![self.leaf.clone(), self.intermediate.clone()]
    }
}

fn pki() -> &'static Pki {
    static PKI: OnceLock<Pki> = OnceLock::new();
    PKI.get_or_init(|| {
        let key = || KeyPair::generate().expect("key pair");
        let root = CertifiedIssuer::self_signed(authority("Hail test root"), key()).expect("root");
        let other =
            CertifiedIssuer::self_signed(authority("Hail other root"), key()).expect("other");
        let intermediate =
            CertifiedIssuer::signed_by(authority("Hail test intermediate"), key(), &root)
                .expect("intermediate");
        let leaf_key = key();
        let leaf = server(NAME)
            .signed_by(&leaf_key, &intermediate)
            .expect("leaf");
        let address = std::net::Ipv4Addr::from(ADDRESS).to_string();
        let address_leaf = server(&address)
            .signed_by(&leaf_key, &intermediate)
            .expect("address leaf");
        Pki {
            root: root.der().to_vec(),
            other_root: other.der().to_vec(),
            intermediate: intermediate.der().to_vec(),
            leaf: leaf.der().to_vec(),
            address_leaf: address_leaf.der().to_vec(),
        }
    })
}

fn authority(name: &str) -> CertificateParams {
    let mut params = CertificateParams::default();
    params.distinguished_name.push(DnType::CommonName, name);
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params.not_before = date_time_ymd(2026, 1, 1);
    params.not_after = date_time_ymd(2036, 1, 1);
    params
}

fn server(name: &str) -> CertificateParams {
    let mut params = CertificateParams::new(vec![name.to_owned()]).expect("server name");
    params
        .distinguished_name
        .push(DnType::CommonName, "Hail test server");
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.not_before = date_time_ymd(2026, 1, 1);
    params.not_after = date_time_ymd(2027, 1, 1);
    params
}

fn valid_time() -> i64 {
    date_time_ymd(2026, 6, 1).unix_timestamp()
}

fn expired_time() -> i64 {
    date_time_ymd(2027, 6, 1).unix_timestamp()
}

fn evaluated(chain: &[Vec<u8>], name: &str, root: &[u8], unix_time: i64) -> Result<(), Rejection> {
    let trust = trust(chain, name)?;
    let roots = CFArray::from_CFTypes(&[certificate(root)?]);
    let date = CFDate::new(unix_time as f64 - unsafe { kCFAbsoluteTimeIntervalSince1970 });
    let statuses = unsafe {
        [
            SecTrustSetAnchorCertificates(trust.as_ptr(), roots.as_concrete_TypeRef()),
            SecTrustSetAnchorCertificatesOnly(trust.as_ptr(), 1),
            SecTrustSetVerifyDate(trust.as_ptr(), date.as_concrete_TypeRef()),
        ]
    };
    assert_eq!(statuses, [ERR_SUCCESS; 3], "test anchors");
    decide(&trust)
}

struct Store {
    store: *mut X509_STORE,
    context: *mut X509_STORE_CTX,
    stack: *mut OPENSSL_STACK,
    certificates: Vec<*mut X509>,
}

impl Store {
    fn new(chain: &[&[u8]]) -> Store {
        let certificates: Vec<*mut X509> = chain
            .iter()
            .map(|der| {
                let mut cursor = der.as_ptr();
                let length = c_long::try_from(der.len()).expect("length");
                let parsed = unsafe { d2i_X509(ptr::null_mut(), &mut cursor, length) };
                assert!(!parsed.is_null(), "parse certificate");
                parsed
            })
            .collect();
        let store = unsafe { X509_STORE_new() };
        let context = unsafe { X509_STORE_CTX_new() };
        let stack = unsafe { OPENSSL_sk_new_null() };
        assert!(!store.is_null() && !context.is_null() && !stack.is_null());
        for certificate in &certificates {
            assert!(unsafe { OPENSSL_sk_push(stack, certificate.cast_const().cast()) } > 0);
        }
        let initialised =
            unsafe { X509_STORE_CTX_init(context, store, certificates[0], stack.cast()) };
        assert_eq!(initialised, 1, "store context");
        Store {
            store,
            context,
            stack,
            certificates,
        }
    }

    fn param(&self) -> *mut X509_VERIFY_PARAM {
        unsafe { ffi::X509_STORE_CTX_get0_param(self.context) }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        unsafe {
            X509_STORE_CTX_free(self.context);
            OPENSSL_sk_free(self.stack);
            for certificate in &self.certificates {
                X509_free(*certificate);
            }
            X509_STORE_free(self.store);
        }
    }
}

#[test]
fn the_peer_chain_is_read_leaf_first_with_the_verified_name() {
    let pki = pki();
    let store = Store::new(&[&pki.leaf, &pki.intermediate]);
    let set =
        unsafe { X509_VERIFY_PARAM_set1_host(store.param(), NAME.as_ptr().cast(), NAME.len()) };
    assert_eq!(set, 1);
    unsafe { ERR_clear_error() };
    let peer = unsafe { peer_chain(store.context) };
    let expected = PeerChain {
        certificates: pki.chain(),
        name: NAME.to_owned(),
    };
    assert_eq!(peer, Ok(expected));
    assert_eq!(unsafe { ERR_peek_last_error() }, 0, "OpenSSL error queue");
}

#[test]
fn an_ip_address_is_read_as_the_verified_name() {
    let store = Store::new(&[&pki().address_leaf]);
    let set = unsafe { X509_VERIFY_PARAM_set1_ip(store.param(), ADDRESS.as_ptr(), ADDRESS.len()) };
    assert_eq!(set, 1);
    let name = unsafe { peer_chain(store.context) }.map(|peer| peer.name);
    assert_eq!(name, Ok("192.0.2.10".to_owned()));
}

#[test]
fn the_callback_refuses_a_peer_without_a_verified_name() {
    let store = Store::new(&[&pki().leaf]);
    assert_eq!(unsafe { peer_chain(store.context) }, Err(Rejection::NoName));
    assert_eq!(unsafe { verify(store.context, ptr::null_mut()) }, 0);
    assert_eq!(
        unsafe { X509_STORE_CTX_get_error(store.context) },
        X509_V_ERR_APPLICATION_VERIFICATION
    );
}

#[test]
fn a_chain_to_a_trusted_root_with_the_matching_name_is_accepted() {
    let pki = pki();
    assert_eq!(
        evaluated(&pki.chain(), NAME, &pki.root, valid_time()),
        Ok(())
    );
}

#[test]
fn an_ip_address_is_accepted_when_the_certificate_names_it() {
    let pki = pki();
    let chain = [pki.address_leaf.clone(), pki.intermediate.clone()];
    assert_eq!(
        evaluated(&chain, "192.0.2.10", &pki.root, valid_time()),
        Ok(())
    );
}

#[test]
fn a_certificate_for_another_host_name_is_refused() {
    let pki = pki();
    let rejection = evaluated(&pki.chain(), "other.example.test", &pki.root, valid_time());
    assert_eq!(rejection, Err(Rejection::Untrusted(ERR_HOST_NAME_MISMATCH)));
    assert_eq!(
        rejection.map_err(Rejection::x509_error),
        Err(X509_V_ERR_HOSTNAME_MISMATCH)
    );
}

#[test]
fn a_chain_to_an_untrusted_root_is_refused() {
    let pki = pki();
    assert_eq!(
        evaluated(&pki.chain(), NAME, &pki.other_root, valid_time()),
        Err(Rejection::Untrusted(
            CFIndex::try_from(errSecCreateChainFailed).expect("status")
        ))
    );
}

#[test]
fn an_expired_certificate_is_refused() {
    let pki = pki();
    let rejection = evaluated(&pki.chain(), NAME, &pki.root, expired_time());
    assert_eq!(
        rejection,
        Err(Rejection::Untrusted(ERR_CERTIFICATE_EXPIRED))
    );
    assert_eq!(
        rejection.map_err(Rejection::x509_error),
        Err(X509_V_ERR_CERT_HAS_EXPIRED)
    );
}

#[test]
fn an_empty_chain_is_refused() {
    assert_eq!(evaluate(&[], NAME), Err(Rejection::NoChain));
}

#[test]
fn the_evaluation_never_fetches_from_the_network() {
    let trust = trust(&pki().chain(), NAME).expect("trust");
    let mut allowed = 1;
    let status = unsafe { SecTrustGetNetworkFetchAllowed(trust.as_ptr(), &mut allowed) };
    assert_eq!((status, allowed), (ERR_SUCCESS, 0));
}

#[cfg(target_os = "ios")]
mod device {
    use std::time::Duration;

    use crate::{
        AccountConfig, EngineConfig, EngineEvent, RegistrationFailure, RegistrationState, Secret,
        SipEngine, Transport,
    };

    const WAIT: Duration = Duration::from_secs(40);

    fn setting(name: &str) -> String {
        std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
    }

    #[test]
    #[ignore = "needs an iOS simulator, the lab Asterisk and the HAIL_SIP_TRUST_* settings; see apps/ios/README.md"]
    fn system_roots_follow_the_device_trust_store() {
        let expected = setting("HAIL_SIP_TRUST_EXPECT");
        let mut account = AccountConfig::new(
            setting("HAIL_SIP_TRUST_AOR"),
            Secret::new(setting("HAIL_SIP_TRUST_PASSWORD")),
        );
        account.transport = Transport::Tls;
        account.port = Some(setting("HAIL_SIP_TRUST_PORT").parse().expect("port"));
        account.register_expires = 120;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("tokio runtime");
        let (engine, mut events) = SipEngine::start(EngineConfig::default()).expect("engine start");
        let state = runtime.block_on(async {
            let id = engine
                .register_account(account)
                .expect("queued")
                .await
                .expect("account created");
            loop {
                let event = tokio::time::timeout(WAIT, events.recv())
                    .await
                    .expect("registration outcome in time")
                    .expect("event stream open");
                if let EngineEvent::Registration { account, state } = event
                    && account == id
                    && matches!(
                        state,
                        RegistrationState::Registered | RegistrationState::Failed { .. }
                    )
                {
                    break state;
                }
            }
        });
        runtime.block_on(engine.shutdown());
        match expected.as_str() {
            "registered" => assert_eq!(state, RegistrationState::Registered),
            "tls" => assert!(
                matches!(
                    &state,
                    RegistrationState::Failed {
                        reason: RegistrationFailure::TlsVerification,
                        ..
                    }
                ),
                "{state:?}"
            ),
            other => panic!("unknown expectation {other}"),
        }
    }
}
