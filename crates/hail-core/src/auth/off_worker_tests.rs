use std::sync::{Mutex, mpsc};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error, SignatureScheme};
use tokio::runtime::Builder;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use super::OffWorkerVerifier;

const GUARD: Duration = Duration::from_secs(5);

#[derive(Debug)]
struct Stalled {
    entered: UnboundedSender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl ServerCertVerifier for Stalled {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        self.entered
            .send(())
            .map_err(|_| Error::General("nobody waits for the check".to_owned()))?;
        self.release
            .lock()
            .unwrap()
            .recv_timeout(GUARD)
            .map_err(|_| Error::General("the check was never released".to_owned()))?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("not used".to_owned()))
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("not used".to_owned()))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        Vec::new()
    }
}

#[test]
fn a_stalled_certificate_check_leaves_the_runtime_worker_free() {
    let runtime = Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .unwrap();
    let (entered, mut inside) = unbounded_channel();
    let (release, stalled) = mpsc::channel();
    let verifier = OffWorkerVerifier(Stalled {
        entered,
        release: Mutex::new(stalled),
    });
    let outcome = runtime.block_on(async move {
        let check = tokio::spawn(async move {
            let name = ServerName::try_from("localhost").unwrap();
            let leaf = CertificateDer::from(Vec::new());
            verifier
                .verify_server_cert(&leaf, &[], &name, &[], UnixTime::now())
                .is_ok()
        });
        inside.recv().await.unwrap();
        let released = tokio::spawn(async move { release.send(()).is_ok() })
            .await
            .unwrap();
        (released, check.await.unwrap())
    });
    assert_eq!(outcome, (true, true));
}
