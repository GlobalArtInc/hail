use std::ffi::{CStr, c_char, c_int, c_void};
use std::net::IpAddr;
use std::panic::{self, AssertUnwindSafe};
use std::ptr;

use core_foundation::array::CFArray;
use core_foundation::base::{CFIndex, CFType, TCFType};
use core_foundation::data::CFData;
use core_foundation::error::CFError;
use core_foundation::string::CFString;
use core_foundation_sys::base::kCFAllocatorDefault;
use core_foundation_sys::error::CFErrorRef;
use hail_sip_sys::ffi;
use openssl_sys::{
    OPENSSL_STACK, OPENSSL_free, OPENSSL_sk_num, OPENSSL_sk_value, X509, X509_STORE_CTX,
    X509_STORE_CTX_set_error, X509_V_ERR_APPLICATION_VERIFICATION, X509_V_ERR_CERT_HAS_EXPIRED,
    X509_V_ERR_HOSTNAME_MISMATCH, X509_VERIFY_PARAM, i2d_X509,
};
use security_framework_sys::certificate::SecCertificateCreateWithData;
use security_framework_sys::policy::SecPolicyCreateSSL;
use security_framework_sys::trust::{
    SecTrustCreateWithCertificates, SecTrustEvaluateWithError, SecTrustRef,
    SecTrustSetNetworkFetchAllowed,
};

#[cfg(target_os = "ios")]
use crate::error::EngineError;

const MAX_CHAIN: usize = 16;
const MAX_CERTIFICATE_LEN: usize = 65_536;
const MAX_NAME_LEN: usize = 253;
const ERR_SUCCESS: i32 = 0;
const ERR_HOST_NAME_MISMATCH: CFIndex = -67_602;
const ERR_CERTIFICATE_EXPIRED: CFIndex = -67_818;

#[derive(Debug, Clone, PartialEq, Eq)]
struct PeerChain {
    certificates: Vec<Vec<u8>>,
    name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rejection {
    NoChain,
    LongChain,
    Encoding,
    NoName,
    BadName,
    Platform,
    Untrusted(CFIndex),
}

impl Rejection {
    fn x509_error(self) -> c_int {
        match self {
            Rejection::Untrusted(ERR_HOST_NAME_MISMATCH) => X509_V_ERR_HOSTNAME_MISMATCH,
            Rejection::Untrusted(ERR_CERTIFICATE_EXPIRED) => X509_V_ERR_CERT_HAS_EXPIRED,
            _ => X509_V_ERR_APPLICATION_VERIFICATION,
        }
    }
}

struct Trust(CFType);

impl Trust {
    fn as_ptr(&self) -> SecTrustRef {
        self.0.as_CFTypeRef().cast_mut().cast()
    }
}

#[cfg(target_os = "ios")]
pub(crate) unsafe fn install(tls: *mut ffi::Tls) -> Result<(), EngineError> {
    let context = unsafe { ffi::tls_ssl_ctx(tls) };
    if context.is_null() {
        return Err(EngineError::TlsTrust("the TLS context is not available"));
    }
    unsafe { ffi::SSL_CTX_set_cert_verify_callback(context, Some(verify), ptr::null_mut()) };
    Ok(())
}

unsafe extern "C" fn verify(store: *mut X509_STORE_CTX, _arg: *mut c_void) -> c_int {
    let decision = panic::catch_unwind(AssertUnwindSafe(|| {
        let peer = unsafe { peer_chain(store) }?;
        evaluate(&peer.certificates, &peer.name)
    }));
    let error = match decision {
        Ok(Ok(())) => return 1,
        Ok(Err(rejection)) => rejection.x509_error(),
        Err(_) => X509_V_ERR_APPLICATION_VERIFICATION,
    };
    if !store.is_null() {
        unsafe { X509_STORE_CTX_set_error(store, error) };
    }
    0
}

unsafe fn peer_chain(store: *mut X509_STORE_CTX) -> Result<PeerChain, Rejection> {
    if store.is_null() {
        return Err(Rejection::NoChain);
    }
    let leaf = unsafe { ffi::X509_STORE_CTX_get0_cert(store) };
    if leaf.is_null() {
        return Err(Rejection::NoChain);
    }
    let mut certificates = vec![unsafe { der(leaf) }?];
    let untrusted = unsafe { ffi::X509_STORE_CTX_get0_untrusted(store) };
    if !untrusted.is_null() {
        let stack = untrusted.cast::<OPENSSL_STACK>().cast_const();
        let count = unsafe { OPENSSL_sk_num(stack) };
        if usize::try_from(count).map_err(|_| Rejection::NoChain)? > MAX_CHAIN {
            return Err(Rejection::LongChain);
        }
        for index in 0..count {
            let certificate = unsafe { OPENSSL_sk_value(stack, index) }.cast::<X509>();
            if certificate.is_null() {
                return Err(Rejection::Encoding);
            }
            if certificate != leaf {
                certificates.push(unsafe { der(certificate) }?);
            }
        }
    }
    if certificates.len() > MAX_CHAIN {
        return Err(Rejection::LongChain);
    }
    let name = unsafe { peer_name(ffi::X509_STORE_CTX_get0_param(store)) }?;
    Ok(PeerChain { certificates, name })
}

fn evaluate(chain: &[Vec<u8>], name: &str) -> Result<(), Rejection> {
    decide(&trust(chain, name)?)
}

fn trust(chain: &[Vec<u8>], name: &str) -> Result<Trust, Rejection> {
    if chain.is_empty() {
        return Err(Rejection::NoChain);
    }
    if chain.len() > MAX_CHAIN {
        return Err(Rejection::LongChain);
    }
    let name = server_name(name)?;
    let certificates = chain
        .iter()
        .map(|der| certificate(der))
        .collect::<Result<Vec<_>, _>>()?;
    let certificates = CFArray::from_CFTypes(&certificates);
    let hostname = CFString::new(&name);
    let policy = unsafe { owned(SecPolicyCreateSSL(1, hostname.as_concrete_TypeRef())) }
        .ok_or(Rejection::Platform)?;
    let mut created: SecTrustRef = ptr::null_mut();
    let status = unsafe {
        SecTrustCreateWithCertificates(
            certificates.as_CFTypeRef(),
            policy.as_CFTypeRef(),
            &mut created,
        )
    };
    let trust = unsafe { owned(created) }
        .map(Trust)
        .ok_or(Rejection::Platform)?;
    if status != ERR_SUCCESS {
        return Err(Rejection::Platform);
    }
    if unsafe { SecTrustSetNetworkFetchAllowed(trust.as_ptr(), 0) } != ERR_SUCCESS {
        return Err(Rejection::Platform);
    }
    Ok(trust)
}

fn decide(trust: &Trust) -> Result<(), Rejection> {
    let mut error: CFErrorRef = ptr::null_mut();
    let trusted = unsafe { SecTrustEvaluateWithError(trust.as_ptr(), &mut error) };
    let failure = (!error.is_null()).then(|| unsafe { CFError::wrap_under_create_rule(error) });
    match (trusted, failure) {
        (true, _) => Ok(()),
        (false, Some(failure)) => Err(Rejection::Untrusted(failure.code())),
        (false, None) => Err(Rejection::Platform),
    }
}

fn certificate(der: &[u8]) -> Result<CFType, Rejection> {
    if der.is_empty() || der.len() > MAX_CERTIFICATE_LEN {
        return Err(Rejection::Encoding);
    }
    let data = CFData::from_buffer(der);
    unsafe {
        owned(SecCertificateCreateWithData(
            kCFAllocatorDefault,
            data.as_concrete_TypeRef(),
        ))
    }
    .ok_or(Rejection::Encoding)
}

unsafe fn owned<T>(created: *mut T) -> Option<CFType> {
    (!created.is_null())
        .then(|| unsafe { CFType::wrap_under_create_rule(created.cast_const().cast()) })
}

fn server_name(raw: &str) -> Result<String, Rejection> {
    let name = raw.strip_suffix('.').unwrap_or(raw);
    if let Ok(address) = name.parse::<IpAddr>() {
        return Ok(address.to_string());
    }
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_');
    if name.is_empty() || name.len() > MAX_NAME_LEN || !name.bytes().all(allowed) {
        return Err(Rejection::BadName);
    }
    Ok(name.to_owned())
}

unsafe fn der(certificate: *mut X509) -> Result<Vec<u8>, Rejection> {
    let len = unsafe { i2d_X509(certificate, ptr::null_mut()) };
    let size = usize::try_from(len)
        .ok()
        .filter(|size| (1..=MAX_CERTIFICATE_LEN).contains(size))
        .ok_or(Rejection::Encoding)?;
    let mut buffer = vec![0u8; size];
    let mut cursor = buffer.as_mut_ptr();
    if unsafe { i2d_X509(certificate, &mut cursor) } != len {
        return Err(Rejection::Encoding);
    }
    Ok(buffer)
}

struct OpenSslText(*mut c_char);

impl Drop for OpenSslText {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { OPENSSL_free(self.0.cast()) };
        }
    }
}

unsafe fn verified_address(param: *mut X509_VERIFY_PARAM) -> OpenSslText {
    unsafe { ffi::ERR_set_mark() };
    let address = OpenSslText(unsafe { ffi::X509_VERIFY_PARAM_get1_ip_asc(param) });
    unsafe { ffi::ERR_pop_to_mark() };
    address
}

unsafe fn peer_name(param: *mut X509_VERIFY_PARAM) -> Result<String, Rejection> {
    if param.is_null() {
        return Err(Rejection::NoName);
    }
    let host = unsafe { ffi::X509_VERIFY_PARAM_get0_host(param, 0) };
    let second = unsafe { ffi::X509_VERIFY_PARAM_get0_host(param, 1) };
    let address = unsafe { verified_address(param) };
    let text = match (host.is_null(), second.is_null(), address.0.is_null()) {
        (false, true, true) => host,
        (true, true, false) => address.0,
        _ => return Err(Rejection::NoName),
    };
    unsafe { CStr::from_ptr(text) }
        .to_str()
        .map(str::to_owned)
        .map_err(|_| Rejection::BadName)
}

#[cfg(test)]
#[path = "apple_trust_tests.rs"]
mod tests;
