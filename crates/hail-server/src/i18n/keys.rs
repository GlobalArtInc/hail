macro_rules! keys {
    ($($variant:ident => $id:literal,)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Key {
            $($variant),+
        }

        impl Key {
            pub const ALL: &'static [Key] = &[$(Key::$variant),+];

            pub fn id(self) -> &'static str {
                match self {
                    $(Key::$variant => $id),+
                }
            }

            pub(super) fn index(self) -> usize {
                self as usize
            }
        }
    };
}

keys! {
    FieldUsername => "signin.field.username",
    FieldPassword => "signin.field.password",
    FieldNewPassword => "signin.field.new_password",
    FieldConfirmPassword => "signin.field.confirm_password",
    StepChangePassword => "signin.step.change_password",
    ErrorInvalidCredentials => "signin.error.invalid_credentials",
    ErrorPasswordMismatch => "signin.error.password_mismatch",
    PolicyTooLong => "signin.policy.too_long",
    PolicyBlank => "signin.policy.blank",
    PolicyTooShort => "signin.policy.too_short",
    PolicyMatchesUsername => "signin.policy.matches_username",
    PolicyReused => "signin.policy.reused",
    PageTitle => "page.title",
    PageContinueTo => "page.continue_to",
    PageSubmitSignIn => "page.submit.sign_in",
    PageSubmitContinue => "page.submit.continue",
    PageBusy => "page.busy",
    ClientDesktop => "page.client.desktop",
    ClientIos => "page.client.ios",
    ClientAndroid => "page.client.android",
    ClientCli => "page.client.cli",
    ClientConsole => "page.client.console",
    ClientUnknown => "page.client.unknown",
    NoticeInvalidLinkTitle => "page.notice.invalid_link.title",
    NoticeInvalidLinkMessage => "page.notice.invalid_link.message",
    NoticeUnknownAppTitle => "page.notice.unknown_app.title",
    NoticeUnknownAppMessage => "page.notice.unknown_app.message",
    NoticeExpiredTitle => "page.notice.expired.title",
    NoticeExpiredMessage => "page.notice.expired.message",
    NoticeResubmittedTitle => "page.notice.resubmitted.title",
    NoticeResubmittedMessage => "page.notice.resubmitted.message",
    NoticeTooManyTitle => "page.notice.too_many.title",
    NoticeTooManyMessage => "page.notice.too_many.message",
    NoticeBusyTitle => "page.notice.busy.title",
    NoticeBusyMessage => "page.notice.busy.message",
    NoticeTimeoutTitle => "page.notice.timeout.title",
    NoticeTimeoutMessage => "page.notice.timeout.message",
    NoticeFailedTitle => "page.notice.failed.title",
    NoticeFailedMessage => "page.notice.failed.message",
}
