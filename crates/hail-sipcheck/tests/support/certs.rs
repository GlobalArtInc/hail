use std::sync::Arc;

use hail_sipcheck::RootCertStore;
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, PublicKeyData, date_time_ymd,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validity {
    Current,
    Expired,
    NotYetValid,
}

pub struct Identity {
    pub chain: Vec<CertificateDer<'static>>,
    pub spki: Vec<u8>,
    key: Vec<u8>,
}

impl Identity {
    pub fn key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(self.key.clone().into())
    }

    pub fn pin(&self) -> [u8; 32] {
        digest(&self.spki)
    }

    pub fn with_extra(mut self, certificate: CertificateDer<'static>) -> Identity {
        self.chain.push(certificate);
        self
    }
}

fn digest(spki: &[u8]) -> [u8; 32] {
    ring::digest::digest(&ring::digest::SHA256, spki)
        .as_ref()
        .try_into()
        .unwrap()
}

fn params(common_name: &str, names: &[&str], validity: Validity) -> CertificateParams {
    let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    let mut params = CertificateParams::new(names).unwrap();
    let mut distinguished = DistinguishedName::new();
    distinguished.push(DnType::CommonName, common_name);
    params.distinguished_name = distinguished;
    match validity {
        Validity::Current => {}
        Validity::Expired => {
            params.not_before = date_time_ymd(2000, 1, 1);
            params.not_after = date_time_ymd(2001, 1, 1);
        }
        Validity::NotYetValid => {
            params.not_before = date_time_ymd(2090, 1, 1);
            params.not_after = date_time_ymd(2091, 1, 1);
        }
    }
    params
}

pub struct Authority {
    params: CertificateParams,
    key: KeyPair,
    pub der: CertificateDer<'static>,
}

impl Authority {
    pub fn new(common_name: &str) -> Authority {
        let mut params = params(common_name, &[], Validity::Current);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        let key = KeyPair::generate().unwrap();
        let der = params.self_signed(&key).unwrap().der().clone();
        Authority { params, key, der }
    }

    pub fn roots(&self) -> Arc<RootCertStore> {
        let mut roots = RootCertStore::empty();
        roots.add(self.der.clone()).unwrap();
        Arc::new(roots)
    }

    pub fn issue(&self, names: &[&str], validity: Validity) -> Identity {
        let key = KeyPair::generate().unwrap();
        let issuer = Issuer::from_params(&self.params, &self.key);
        let leaf = params("Hail check leaf", names, validity)
            .signed_by(&key, &issuer)
            .unwrap();
        Identity {
            chain: vec![leaf.der().clone()],
            spki: key.subject_public_key_info(),
            key: key.serialize_der(),
        }
    }

    pub fn pin(&self) -> [u8; 32] {
        digest(&self.key.subject_public_key_info())
    }
}

pub fn self_signed(names: &[&str]) -> Identity {
    let key = KeyPair::generate().unwrap();
    let certificate = params("Hail check self-signed", names, Validity::Current)
        .self_signed(&key)
        .unwrap();
    Identity {
        chain: vec![certificate.der().clone()],
        spki: key.subject_public_key_info(),
        key: key.serialize_der(),
    }
}
