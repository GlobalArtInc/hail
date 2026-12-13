use tokio::sync::mpsc;

use crate::wire::{Message, Notice, Slice, WireState};

pub(crate) const SUBSCRIBER_QUEUE: usize = 256;

#[derive(Debug)]
pub struct Subscription {
    receiver: mpsc::Receiver<Message>,
}

impl Subscription {
    pub async fn recv(&mut self) -> Option<Message> {
        self.receiver.recv().await
    }
}

pub(crate) struct Publisher {
    rev: u64,
    sent: Option<WireState>,
    subscriber: Option<mpsc::Sender<Message>>,
}

impl Publisher {
    pub(crate) fn new() -> Publisher {
        Publisher {
            rev: 0,
            sent: None,
            subscriber: None,
        }
    }

    pub(crate) fn subscribe(&mut self, state: WireState) -> Subscription {
        let (sender, receiver) = mpsc::channel(SUBSCRIBER_QUEUE);
        self.rev += 1;
        let first = Message::Snapshot {
            rev: self.rev,
            state: Box::new(state.clone()),
        };
        if sender.try_send(first).is_ok() {
            self.subscriber = Some(sender);
        } else {
            self.subscriber = None;
        }
        self.sent = Some(state);
        Subscription { receiver }
    }

    pub(crate) fn update(&mut self, state: WireState) {
        let slices = match &self.sent {
            Some(sent) => Slice::changed(sent, &state),
            None => Vec::new(),
        };
        self.sent = Some(state);
        for slice in slices {
            self.send(|rev| Message::Slice {
                rev,
                slice: Box::new(slice),
            });
        }
    }

    pub(crate) fn notice(&mut self, notice: Notice) {
        self.send(|rev| Message::Notice { rev, notice });
    }

    pub(crate) fn resync(&mut self, state: WireState) {
        self.sent = Some(state.clone());
        self.send(|rev| Message::Snapshot {
            rev,
            state: Box::new(state),
        });
    }

    pub(crate) fn close(&mut self) {
        self.subscriber = None;
    }

    fn send(&mut self, message: impl FnOnce(u64) -> Message) {
        let Some(subscriber) = &self.subscriber else {
            return;
        };
        self.rev += 1;
        if subscriber.try_send(message(self.rev)).is_err() {
            self.subscriber = None;
        }
    }
}
