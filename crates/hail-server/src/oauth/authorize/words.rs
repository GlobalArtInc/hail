use hail_proto::auth::ClientId;

use super::page::Notice;
use crate::i18n::Key;

impl Notice {
    pub(super) fn keys(self) -> (Key, Key) {
        match self {
            Notice::InvalidLink => (Key::NoticeInvalidLinkTitle, Key::NoticeInvalidLinkMessage),
            Notice::UnknownApp => (Key::NoticeUnknownAppTitle, Key::NoticeUnknownAppMessage),
            Notice::Expired => (Key::NoticeExpiredTitle, Key::NoticeExpiredMessage),
            Notice::Resubmitted => (Key::NoticeResubmittedTitle, Key::NoticeResubmittedMessage),
            Notice::TooMany(_) => (Key::NoticeTooManyTitle, Key::NoticeTooManyMessage),
            Notice::Busy | Notice::Unavailable => (Key::NoticeBusyTitle, Key::NoticeBusyMessage),
            Notice::Timeout => (Key::NoticeTimeoutTitle, Key::NoticeTimeoutMessage),
            Notice::Failed => (Key::NoticeFailedTitle, Key::NoticeFailedMessage),
        }
    }
}

pub(super) fn client_key(client_id: &ClientId) -> Key {
    match client_id {
        ClientId::Desktop => Key::ClientDesktop,
        ClientId::Ios => Key::ClientIos,
        ClientId::Android => Key::ClientAndroid,
        ClientId::Cli => Key::ClientCli,
        ClientId::Console => Key::ClientConsole,
        ClientId::Unknown(_) => Key::ClientUnknown,
    }
}
