use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Channel {
    Profile,
    Credentials,
    Stream,
}

impl Channel {
    fn bit(self) -> u8 {
        match self {
            Channel::Profile => 1,
            Channel::Credentials => 2,
            Channel::Stream => 4,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Rejections {
    rejected: AtomicU8,
}

impl Rejections {
    pub(crate) fn may_refresh(&self) -> bool {
        self.rejected.load(Ordering::SeqCst) == 0
    }

    pub(crate) fn rejected(&self, channel: Channel) {
        self.rejected.fetch_or(channel.bit(), Ordering::SeqCst);
    }

    pub(crate) fn accepted(&self, channel: Channel) {
        self.rejected.fetch_and(!channel.bit(), Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_series_ends_only_when_every_rejected_channel_answers() {
        let rejections = Rejections::default();
        assert!(rejections.may_refresh());
        rejections.rejected(Channel::Credentials);
        rejections.rejected(Channel::Stream);
        rejections.accepted(Channel::Profile);
        assert!(!rejections.may_refresh());
        rejections.accepted(Channel::Credentials);
        assert!(!rejections.may_refresh());
        rejections.accepted(Channel::Stream);
        assert!(rejections.may_refresh());
    }
}
