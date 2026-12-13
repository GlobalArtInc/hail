use std::future::Future;
use std::sync::Arc;

use hail_core::CoreError;
use hail_core::audio::{AudioDeviceId, AudioRole, DeviceChoice};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{Actor, Reply, SessionState, Work};
use crate::error::{ErrorCode, manual_error};
use crate::request::{AudioRoleArg, AudioSelect, Request};
use crate::wire::DEFAULT_ROLE;

impl Actor {
    pub(super) fn execute(&mut self, request: Request, reply: Reply) {
        match request {
            Request::CoreStatus => {
                let core = self.compute().core;
                let outcome = serde_json::to_value(core).map_err(|_| ErrorCode::Failed);
                self.answer(reply, outcome);
            }
            Request::AudioSelect(args) => {
                let outcome = self.select_audio(args);
                self.answer(reply, outcome);
            }
            Request::AudioSession(args) => self.audio_session(&args, reply),
            Request::AccountsRetry
                if matches!(
                    self.session,
                    SessionState::Restoring | SessionState::Unrestored
                ) =>
            {
                self.retry_restore(reply);
            }
            Request::AccountsRetry => {
                let manual = Arc::clone(&self.manual);
                let provisioning = self.provisioning.clone();
                self.spawn_bound(reply, async move {
                    manual.sync_now().await.map_err(manual_error)?;
                    if let Some(provisioning) = provisioning {
                        provisioning
                            .sync_now()
                            .await
                            .map_err(|_| ErrorCode::Failed)?;
                    }
                    Ok(Value::Null)
                });
            }
            Request::ManualCreate(input) => {
                let manual = Arc::clone(&self.manual);
                self.spawn_bound(reply, async move {
                    let id = manual
                        .create(input.into_core())
                        .await
                        .map_err(manual_error)?;
                    Ok(json!({ "id": id }))
                });
            }
            Request::ManualUpdate(args) => {
                let manual = Arc::clone(&self.manual);
                self.spawn_bound(reply, async move {
                    manual
                        .update(&args.id, args.input.into_core())
                        .await
                        .map_err(manual_error)?;
                    Ok(Value::Null)
                });
            }
            Request::ManualDelete(args) => {
                let manual = Arc::clone(&self.manual);
                self.spawn_bound(reply, async move {
                    manual.delete(&args.id).await.map_err(manual_error)?;
                    Ok(Value::Null)
                });
            }
            Request::SigninDiscover(args) => self.discover(args, reply),
            Request::SigninChooseMethod(args) => self.choose_method(args, reply),
            Request::SigninAnswer(args) => self.answer_step(args, reply),
            Request::SigninBack => self.back(reply),
            Request::SigninCancel => self.cancel(reply),
            Request::SigninRestart => self.restart(reply),
            Request::SigninSkip => self.skip(reply),
            Request::SigninBrowserCallback(url) => self.browser_callback(url, reply),
            Request::SigninBrowserFailed => self.browser_sheet_failed(reply),
            Request::SessionSignOut => self.sign_out(reply),
            Request::SessionAckRevoked => self.ack_revoked(reply),
            Request::DiagnosticsExportTo(target) => self.export_diagnostics(target, reply),
            request @ (Request::CallDial(_)
            | Request::CallAnswer(_)
            | Request::CallDecline(_)
            | Request::CallHangup(_)
            | Request::CallHold(_)
            | Request::CallResume(_)
            | Request::CallSetMute(_)
            | Request::CallDtmf(_)
            | Request::CallTransferBlind(_)
            | Request::CallConsultStart(_)
            | Request::CallTransferComplete(_)
            | Request::CallConsultCancel(_)
            | Request::CallTransferRequestAccept(_)
            | Request::CallTransferRequestReject(_)
            | Request::CallSetDnd(_)) => self.call_request(request, reply),
            Request::DiagnosticsSetTrace(_) | Request::DiagnosticsExport => {
                self.answer(reply, Err(ErrorCode::Unavailable))
            }
            Request::HistoryPage(args) => self.history_page(args, reply),
            Request::HistoryDelete(args) => self.history_delete(args, reply),
            Request::HistoryClear => self.history_clear(reply),
            Request::HistoryMarkSeen => self.history_mark_seen(reply),
            Request::DirectorySearch(args) => self.directory_search(args, reply),
            Request::AppLifecycle(args) => self.app_lifecycle(args.phase, reply),
            Request::PushWake(args) => self.push_wake(args, reply),
            Request::PushRegister(args) => self.push_register(args, reply),
        }
    }

    pub(super) fn answer(&mut self, reply: Reply, outcome: Result<Value, ErrorCode>) {
        self.refresh();
        let _ = reply.send(outcome);
    }

    pub(super) fn spawn_bound(
        &mut self,
        reply: Reply,
        work: impl Future<Output = Result<Value, ErrorCode>> + Send + 'static,
    ) {
        self.queue(Some(reply), async move { Work::Answer(work.await) });
    }

    pub(super) fn queue(
        &mut self,
        reply: Option<Reply>,
        work: impl Future<Output = Work> + Send + 'static,
    ) {
        let mut bindings = self.bindings.subscribe();
        let (done, finished) = oneshot::channel();
        let previous = self.queue_tail.replace(finished);
        let handle = self.work.spawn(async move {
            if let Some(previous) = previous {
                let _ = previous.await;
            }
            let _ = bindings.wait_for(|running| *running == 0).await;
            let outcome = work.await;
            let _ = done.send(());
            outcome
        });
        if let Some(reply) = reply {
            self.pending.insert(handle.id(), reply);
        }
    }

    fn select_audio(&self, args: AudioSelect) -> Result<Value, ErrorCode> {
        let devices = self.audio.as_ref().ok_or(ErrorCode::Unavailable)?;
        let role = match args.role {
            AudioRoleArg::Capture => AudioRole::Capture,
            AudioRoleArg::Playback => AudioRole::Playback,
            AudioRoleArg::Ring => AudioRole::Ring,
        };
        let choice = if args.device == DEFAULT_ROLE {
            DeviceChoice::SystemDefault
        } else {
            DeviceChoice::Device(AudioDeviceId::new(args.device))
        };
        match devices.select(role, choice) {
            Ok(()) => Ok(Value::Null),
            Err(CoreError::UnknownAudioDevice) => Err(ErrorCode::NotFound),
            Err(_) => Err(ErrorCode::Failed),
        }
    }
}
