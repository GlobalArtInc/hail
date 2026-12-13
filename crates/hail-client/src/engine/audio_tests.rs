use std::sync::{Arc, Mutex};

use hail_core::audio::{AudioRole, AudioRouteSink, RouteError, RouteTarget};
use hail_sip::{AccountConfig, AudioDevice, AudioRole as EngineRole, EngineError};

use super::EngineAudioSink;
use crate::engine::{
    CallFuture, CallOp, EngineAccount, EngineView, PortFuture, SipPort, StopFuture, refused,
};

struct RoutePort {
    routes: Mutex<Vec<(EngineRole, AudioDevice)>>,
    answer: Mutex<Option<EngineError>>,
}

impl SipPort for RoutePort {
    fn register(&self, _: AccountConfig) -> PortFuture<'_, EngineAccount> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn update(&self, _: EngineAccount, _: AccountConfig) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn unregister(&self, _: EngineAccount) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn route_audio(&self, role: EngineRole, device: &AudioDevice) -> Result<(), EngineError> {
        self.routes.lock().unwrap().push((role, device.clone()));
        match self.answer.lock().unwrap().take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn snapshot(&self) -> PortFuture<'_, EngineView> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn submit(&self, _: CallOp) -> CallFuture {
        refused(EngineError::Stopped)
    }

    fn network_changed(&self) -> PortFuture<'_, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn audio_session(&self, _: bool) -> PortFuture<'static, ()> {
        Box::pin(async { Err(EngineError::Stopped) })
    }

    fn shutdown(&self) -> StopFuture {
        Box::pin(async {})
    }
}

fn sink() -> (Arc<RoutePort>, EngineAudioSink) {
    let port = Arc::new(RoutePort {
        routes: Mutex::new(Vec::new()),
        answer: Mutex::new(None),
    });
    let sink = EngineAudioSink::new(Arc::clone(&port) as Arc<dyn SipPort>);
    (port, sink)
}

fn named(name: &str) -> RouteTarget {
    RouteTarget::Device {
        name: name.to_owned(),
    }
}

#[test]
fn every_role_reaches_the_same_engine_role_with_its_device() {
    let (port, sink) = sink();
    let cases = [
        (AudioRole::Capture, named("Headset")),
        (AudioRole::Playback, named("Desk Speakers")),
        (AudioRole::Ring, RouteTarget::SystemDefault),
        (AudioRole::Capture, RouteTarget::SystemDefault),
        (AudioRole::Ring, named("Headset")),
    ];
    for (role, target) in &cases {
        assert_eq!(sink.route(*role, target), Ok(()));
    }
    assert_eq!(
        *port.routes.lock().unwrap(),
        vec![
            (
                EngineRole::Capture,
                AudioDevice::Named("Headset".to_owned())
            ),
            (
                EngineRole::Playback,
                AudioDevice::Named("Desk Speakers".to_owned())
            ),
            (EngineRole::Ring, AudioDevice::Default),
            (EngineRole::Capture, AudioDevice::Default),
            (EngineRole::Ring, AudioDevice::Named("Headset".to_owned())),
        ]
    );
}

#[test]
fn engine_refusals_keep_their_meaning_for_the_audio_manager() {
    let (port, sink) = sink();
    let cases = [
        (EngineError::Busy, RouteError::Busy),
        (EngineError::Stopped, RouteError::Stopped),
        (EngineError::UnknownAccount, RouteError::Rejected),
    ];
    for (engine, expected) in cases {
        *port.answer.lock().unwrap() = Some(engine);
        assert_eq!(
            sink.route(AudioRole::Playback, &RouteTarget::SystemDefault),
            Err(expected)
        );
    }
}
