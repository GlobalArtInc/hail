use std::sync::Arc;

use hail_client::wire::{Applied, Message, Mirror};
use hail_client::{Client, Subscription};
use serde::Serialize;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout_at};

use crate::error::{ErrorCode, report};
use crate::incoming::{Change, Derive, IncomingMessage, Panel, Ringing, drive_panel};

const CONTROLS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutletClosed;

pub trait Outlet: Send + 'static {
    fn send(&self, json: String) -> Result<(), OutletClosed>;
}

type Attached = oneshot::Sender<Result<(), ErrorCode>>;

enum Control {
    State(Box<dyn Outlet>, Attached),
    Incoming(Box<dyn Outlet>, Attached),
    Flush(oneshot::Sender<()>),
}

#[derive(Clone)]
pub struct FeedHandle {
    controls: mpsc::Sender<Control>,
    ringing: watch::Receiver<Vec<String>>,
}

pub struct Feed {
    handle: FeedHandle,
    pump: JoinHandle<()>,
    panel: JoinHandle<()>,
}

impl Feed {
    pub fn start(
        client: Arc<Client>,
        subscription: Subscription,
        derive: Derive,
        panel: Arc<dyn Panel>,
    ) -> Feed {
        let (controls, receiver) = mpsc::channel(CONTROLS);
        let (ringing_ids, ringing) = watch::channel(Vec::new());
        let (wanted, panel_wanted) = watch::channel(false);
        let pump = Pump {
            client,
            subscription,
            mirror: Mirror::new(),
            main: None,
            incoming: None,
            derive,
            ringing: Ringing::default(),
            ringing_ids,
            panel: wanted,
            controls: receiver,
        };
        Feed {
            handle: FeedHandle { controls, ringing },
            pump: tokio::spawn(pump.run()),
            panel: tokio::spawn(drive_panel(panel_wanted, panel)),
        }
    }

    pub fn handle(&self) -> FeedHandle {
        self.handle.clone()
    }

    pub fn abort(&self) {
        self.pump.abort();
        self.panel.abort();
    }

    pub async fn join(self, deadline: Instant) -> bool {
        let pump = timeout_at(deadline, self.pump).await.is_ok();
        let panel = timeout_at(deadline, self.panel).await.is_ok();
        pump && panel
    }
}

impl FeedHandle {
    pub async fn attach_state(&self, outlet: Box<dyn Outlet>) -> Result<(), ErrorCode> {
        let (reply, answer) = oneshot::channel();
        self.send(Control::State(outlet, reply)).await?;
        answer.await.unwrap_or(Err(ErrorCode::Stopping))
    }

    pub async fn attach_incoming(&self, outlet: Box<dyn Outlet>) -> Result<(), ErrorCode> {
        let (reply, answer) = oneshot::channel();
        self.send(Control::Incoming(outlet, reply)).await?;
        answer.await.unwrap_or(Err(ErrorCode::Stopping))
    }

    pub async fn flush(&self) -> Result<(), ErrorCode> {
        let (done, finished) = oneshot::channel();
        self.send(Control::Flush(done)).await?;
        finished.await.map_err(|_| ErrorCode::Stopping)
    }

    pub fn is_ringing(&self, call_id: &str) -> bool {
        self.ringing
            .borrow()
            .iter()
            .any(|ringing| ringing == call_id)
    }

    async fn send(&self, control: Control) -> Result<(), ErrorCode> {
        self.controls
            .send(control)
            .await
            .map_err(|_| ErrorCode::Stopping)
    }
}

enum Ready {
    Message(Message),
    Ended,
    Empty,
}

async fn ready(subscription: &mut Subscription) -> Ready {
    tokio::task::unconstrained(async {
        tokio::select! {
            biased;
            message = subscription.recv() => message.map_or(Ready::Ended, Ready::Message),
            () = std::future::ready(()) => Ready::Empty,
        }
    })
    .await
}

fn encode<T: Serialize>(message: &T) -> Option<String> {
    match serde_json::to_string(message) {
        Ok(json) => Some(json),
        Err(error) => {
            report("state stream message", &error);
            None
        }
    }
}

struct Pump {
    client: Arc<Client>,
    subscription: Subscription,
    mirror: Mirror,
    main: Option<Box<dyn Outlet>>,
    incoming: Option<Box<dyn Outlet>>,
    derive: Derive,
    ringing: Ringing,
    ringing_ids: watch::Sender<Vec<String>>,
    panel: watch::Sender<bool>,
    controls: mpsc::Receiver<Control>,
}

impl Pump {
    async fn run(mut self) {
        loop {
            let step = tokio::select! {
                biased;
                control = self.controls.recv() => match control {
                    Some(control) => self.control(control).await,
                    None => return,
                },
                message = self.subscription.recv() => match message {
                    Some(message) => self.forward(message).await,
                    None => self.renew().await,
                },
            };
            if let Err(code) = step {
                if code != ErrorCode::Stopping {
                    report("state stream", &code.as_str());
                }
                return;
            }
        }
    }

    async fn control(&mut self, control: Control) -> Result<(), ErrorCode> {
        match control {
            Control::Flush(done) => {
                self.drain().await?;
                let _ = done.send(());
                Ok(())
            }
            Control::State(outlet, reply) => match self.fresh().await {
                Ok(snapshot) => {
                    let sent = snapshot
                        .ok_or(OutletClosed)
                        .and_then(|json| outlet.send(json));
                    self.main = sent.is_ok().then_some(outlet);
                    self.ring();
                    let _ = reply.send(sent.map_err(|_| ErrorCode::Failed));
                    Ok(())
                }
                Err(code) => {
                    let _ = reply.send(Err(code));
                    Err(code)
                }
            },
            Control::Incoming(outlet, reply) => {
                self.drain().await?;
                let sent = self
                    .announcement()
                    .ok_or(OutletClosed)
                    .and_then(|json| outlet.send(json));
                self.incoming = sent.is_ok().then_some(outlet);
                let _ = reply.send(sent.map_err(|_| ErrorCode::Failed));
                Ok(())
            }
        }
    }

    async fn drain(&mut self) -> Result<(), ErrorCode> {
        loop {
            match ready(&mut self.subscription).await {
                Ready::Message(message) => self.forward(message).await?,
                Ready::Ended => self.renew().await?,
                Ready::Empty => return Ok(()),
            }
        }
    }

    async fn forward(&mut self, message: Message) -> Result<(), ErrorCode> {
        let json = encode(&message);
        match self.mirror.apply(message) {
            Applied::Updated => {
                self.deliver(json);
                self.ring();
                Ok(())
            }
            Applied::Stale => Ok(()),
            Applied::Resubscribe => self.renew().await,
        }
    }

    async fn renew(&mut self) -> Result<(), ErrorCode> {
        let snapshot = self.fresh().await?;
        self.deliver(snapshot);
        self.ring();
        Ok(())
    }

    async fn fresh(&mut self) -> Result<Option<String>, ErrorCode> {
        let mut subscription = self.client.subscribe().await?;
        let first = subscription.recv().await.ok_or(ErrorCode::Stopping)?;
        self.subscription = subscription;
        let json = encode(&first);
        self.mirror = Mirror::new();
        match self.mirror.apply(first) {
            Applied::Updated => Ok(json),
            Applied::Stale | Applied::Resubscribe => Err(ErrorCode::Failed),
        }
    }

    fn deliver(&mut self, json: Option<String>) {
        let (Some(outlet), Some(json)) = (&self.main, json) else {
            return;
        };
        if outlet.send(json).is_err() {
            report("state stream", &"the main window stopped listening");
            self.main = None;
        }
    }

    fn ring(&mut self) {
        let Some(state) = self.mirror.state() else {
            return;
        };
        let Some(change) = self.ringing.update((self.derive)(state)) else {
            return;
        };
        self.ringing_ids.send_replace(self.ringing.ids());
        if let Some(outlet) = &self.incoming
            && self
                .announcement()
                .ok_or(OutletClosed)
                .and_then(|json| outlet.send(json))
                .is_err()
        {
            report("incoming stream", &"the incoming window stopped listening");
            self.incoming = None;
        }
        match change {
            Change::Show => {
                self.panel.send_replace(true);
            }
            Change::Hide => {
                self.panel.send_replace(false);
            }
            Change::Listed => {}
        }
    }

    fn announcement(&self) -> Option<String> {
        encode(&IncomingMessage::Incoming {
            rev: self.mirror.last_rev().unwrap_or(0),
            calls: self.ringing.calls().to_vec(),
        })
    }
}

#[cfg(test)]
mod tests;
