use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use ring::digest::{SHA256, digest};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{verify_server_cert_signed_by_trust_anchor, verify_server_name};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
};
use tokio_rustls::TlsConnector;

use crate::model::TlsVerdict;

pub(crate) struct Recording {
    roots: Arc<RootCertStore>,
    pins: Vec<[u8; 32]>,
    algorithms: WebPkiSupportedAlgorithms,
    verdict: Mutex<Option<TlsVerdict>>,
}

impl fmt::Debug for Recording {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Recording")
            .field("pins", &self.pins.len())
            .finish_non_exhaustive()
    }
}

impl Recording {
    pub(crate) fn verdict(&self) -> Option<TlsVerdict> {
        *self.verdict.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn classify(error: &Error) -> TlsVerdict {
    match error {
        Error::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
        ) => TlsVerdict::NameMismatch,
        Error::InvalidCertificate(
            CertificateError::Expired | CertificateError::ExpiredContext { .. },
        ) => TlsVerdict::Expired,
        Error::InvalidCertificate(
            CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. },
        ) => TlsVerdict::NotYetValid,
        _ => TlsVerdict::UntrustedIssuer,
    }
}

fn is_time(error: &Error) -> bool {
    matches!(
        classify(error),
        TlsVerdict::Expired | TlsVerdict::NotYetValid
    )
}

fn named(
    certificate: &ParsedCertificate<'_>,
    name: &ServerName<'_>,
    chained: TlsVerdict,
) -> TlsVerdict {
    match verify_server_name(certificate, name) {
        Ok(()) => chained,
        Err(error) => classify(&error),
    }
}

pub(crate) fn spki_digest(certificate: &CertificateDer<'_>) -> Option<[u8; 32]> {
    let parsed = ParsedCertificate::try_from(certificate).ok()?;
    let spki = parsed.subject_public_key_info();
    digest(&SHA256, spki.as_ref()).as_ref().try_into().ok()
}

impl Recording {
    fn chain(
        &self,
        certificate: &ParsedCertificate<'_>,
        roots: &RootCertStore,
        intermediates: &[CertificateDer<'_>],
        now: UnixTime,
    ) -> Result<(), Error> {
        verify_server_cert_signed_by_trust_anchor(
            certificate,
            roots,
            intermediates,
            now,
            self.algorithms.all,
        )
    }

    fn pinned(
        &self,
        certificate: &ParsedCertificate<'_>,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        now: UnixTime,
    ) -> TlsVerdict {
        let is_pinned = |presented: &CertificateDer<'_>| {
            spki_digest(presented).is_some_and(|pin| self.pins.contains(&pin))
        };
        let mut anchors = RootCertStore::empty();
        for presented in std::iter::once(end_entity).chain(intermediates) {
            if is_pinned(presented) && anchors.add(presented.clone().into_owned()).is_err() {
                return TlsVerdict::UntrustedIssuer;
            }
        }
        if anchors.is_empty() {
            return TlsVerdict::PinMismatch;
        }
        match self.chain(certificate, &anchors, intermediates, now) {
            Ok(()) => named(certificate, name, TlsVerdict::Valid),
            Err(error) if is_time(&error) => classify(&error),
            Err(_) if is_pinned(end_entity) => named(certificate, name, TlsVerdict::Valid),
            Err(error) => classify(&error),
        }
    }

    fn judge(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        now: UnixTime,
    ) -> TlsVerdict {
        let Ok(certificate) = ParsedCertificate::try_from(end_entity) else {
            return TlsVerdict::UntrustedIssuer;
        };
        if !self.pins.is_empty() {
            return self.pinned(&certificate, end_entity, intermediates, name, now);
        }
        match self.chain(&certificate, &self.roots, intermediates, now) {
            Ok(()) => named(&certificate, name, TlsVerdict::Valid),
            Err(Error::InvalidCertificate(CertificateError::UnknownIssuer)) => {
                let mut itself = RootCertStore::empty();
                if itself.add(end_entity.clone().into_owned()).is_err() {
                    return TlsVerdict::UntrustedIssuer;
                }
                match self.chain(&certificate, &itself, &[], now) {
                    Ok(()) => named(&certificate, name, TlsVerdict::SelfSigned),
                    Err(_) => TlsVerdict::UntrustedIssuer,
                }
            }
            Err(error) => classify(&error),
        }
    }
}

impl ServerCertVerifier for Recording {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let verdict = self.judge(end_entity, intermediates, server_name, now);
        *self.verdict.lock().unwrap_or_else(PoisonError::into_inner) = Some(verdict);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

pub(crate) fn accepted(verdict: TlsVerdict, allow_self_signed: bool) -> bool {
    match verdict {
        TlsVerdict::Valid => true,
        TlsVerdict::SelfSigned => allow_self_signed,
        TlsVerdict::NameMismatch
        | TlsVerdict::Expired
        | TlsVerdict::NotYetValid
        | TlsVerdict::UntrustedIssuer
        | TlsVerdict::PinMismatch
        | TlsVerdict::HandshakeFailed => false,
    }
}

pub(crate) fn connector(
    roots: Arc<RootCertStore>,
    pins: Vec<[u8; 32]>,
) -> Result<(TlsConnector, Arc<Recording>), Error> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let recording = Arc::new(Recording {
        roots,
        pins,
        algorithms: provider.signature_verification_algorithms,
        verdict: Mutex::new(None),
    });
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(recording.clone())
        .with_no_client_auth();
    Ok((TlsConnector::from(Arc::new(config)), recording))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_valid_or_an_allowed_self_signed_certificate_is_accepted() {
        assert!(accepted(TlsVerdict::Valid, false));
        assert!(accepted(TlsVerdict::SelfSigned, true));
        assert!(!accepted(TlsVerdict::SelfSigned, false));
        for refused in [
            TlsVerdict::NameMismatch,
            TlsVerdict::Expired,
            TlsVerdict::NotYetValid,
            TlsVerdict::UntrustedIssuer,
            TlsVerdict::PinMismatch,
            TlsVerdict::HandshakeFailed,
        ] {
            assert!(!accepted(refused, true), "{refused:?}");
        }
    }
}
