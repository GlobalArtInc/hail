use std::collections::BTreeMap;

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::Secret;
use hail_proto::auth::ClientId;

use super::words::client_key;
use crate::discovery::AUTHORIZE_PATH;
use crate::i18n::{Key, Locale, mark_localized, render};
use crate::signin::{
    CREDENTIALS, FieldSpec, HostedForm, InputKind, MAX_USERNAME_BYTES, has_control,
};

const HTML: &str = "text/html; charset=utf-8";
const STYLE: &str = "body{margin:0;background:#f4f5f7;color:#1b1f24;font:16px/1.5 system-ui,-apple-system,\"Segoe UI\",sans-serif}main{box-sizing:border-box;max-width:24rem;margin:4rem auto;padding:2rem;background:#fff;border:1px solid #d5d9de;border-radius:8px}h1{margin:0;font-size:1.5rem}p{margin:.5rem 0 0}label{display:block;margin-top:1rem;font-size:.875rem;font-weight:600}input{box-sizing:border-box;width:100%;margin-top:.25rem;padding:.5rem;font:inherit;border:1px solid #6b737d;border-radius:4px}button{width:100%;margin-top:1.5rem;padding:.625rem;font:inherit;font-weight:600;color:#fff;background:#0a66c2;border:0;border-radius:4px}.error{color:#b3261e;font-weight:600}";
const STYLE_SOURCE: &str = "'sha256-2KRZQt9+g4BpihCThlUQSBGFcxu6jRNEmiSs7f2jSVc='";
const DEFAULT_POLICY: &str = "default-src 'none'; style-src 'sha256-2KRZQt9+g4BpihCThlUQSBGFcxu6jRNEmiSs7f2jSVc='; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    InvalidLink,
    UnknownApp,
    Expired,
    Resubmitted,
    TooMany(u64),
    Busy,
    Timeout,
    Unavailable,
    Failed,
}

impl Notice {
    fn status(self) -> StatusCode {
        match self {
            Notice::InvalidLink | Notice::UnknownApp | Notice::Expired => StatusCode::BAD_REQUEST,
            Notice::Resubmitted => StatusCode::FORBIDDEN,
            Notice::TooMany(_) => StatusCode::TOO_MANY_REQUESTS,
            Notice::Busy | Notice::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            Notice::Timeout => StatusCode::REQUEST_TIMEOUT,
            Notice::Failed => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn retry_after(self) -> Option<u64> {
        match self {
            Notice::TooMany(seconds) => Some(seconds),
            Notice::Busy => Some(1),
            Notice::Unavailable => Some(5),
            _ => None,
        }
    }
}

pub fn policy(form_action: Option<&str>) -> String {
    let extra = form_action
        .map(|source| format!(" {source}"))
        .unwrap_or_default();
    format!(
        "default-src 'none'; style-src {STYLE_SOURCE}; form-action 'self'{extra}; frame-ancestors 'none'; base-uri 'none'"
    )
}

fn policy_header(form_action: Option<&str>) -> HeaderValue {
    HeaderValue::try_from(policy(form_action))
        .unwrap_or_else(|_| HeaderValue::from_static(DEFAULT_POLICY))
}

pub async fn secure(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if !headers.contains_key(header::CONTENT_SECURITY_POLICY) {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(DEFAULT_POLICY),
        );
    }
    response
}

pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

fn text(locale: Locale, key: Key, params: &[(&str, &str)]) -> String {
    escape(&render(locale, key, params))
}

fn autocomplete(field: &FieldSpec) -> &'static str {
    match field.name {
        "username" => "username",
        "password" => "current-password",
        "new_password" | "confirm_password" => "new-password",
        _ => "off",
    }
}

fn document(locale: Locale, title: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{} - Hail</title>\n<style>{STYLE}</style>\n</head>\n<body>\n<main>\n{body}</main>\n</body>\n</html>\n",
        locale.tag(),
        escape(title)
    )
}

fn hidden(out: &mut String, name: &str, value: &str) {
    out.push_str(&format!(
        "<input type=\"hidden\" name=\"{}\" value=\"{}\">\n",
        escape(name),
        escape(value)
    ));
}

fn prefill<'a>(field: &FieldSpec, inputs: &'a BTreeMap<String, Secret>) -> Option<&'a str> {
    if field.kind != InputKind::Text {
        return None;
    }
    inputs
        .get(field.name)
        .map(Secret::expose)
        .filter(|value| value.len() <= MAX_USERNAME_BYTES && !has_control(value))
}

fn form_body(
    client_id: &ClientId,
    form: &HostedForm,
    inputs: &BTreeMap<String, Secret>,
    notice: Option<Key>,
    locale: Locale,
) -> String {
    let client = render(locale, client_key(client_id), &[]);
    let mut out = format!(
        "<h1>{}</h1>\n<p>{}</p>\n",
        text(locale, Key::PageTitle, &[]),
        text(locale, Key::PageContinueTo, &[("client", &client)])
    );
    if let Some(message) = form.step.message {
        out.push_str(&format!("<p>{}</p>\n", text(locale, message, &[])));
    }
    let error = match (&form.failure, notice) {
        (Some(failure), _) => Some(escape(&failure.message(locale))),
        (None, Some(key)) => Some(text(locale, key, &[])),
        (None, None) => None,
    };
    if let Some(error) = error {
        out.push_str(&format!("<p class=\"error\" role=\"alert\">{error}</p>\n"));
    }
    out.push_str(&format!(
        "<form method=\"post\" action=\"{}\">\n",
        escape(AUTHORIZE_PATH)
    ));
    hidden(&mut out, "client_id", client_id.as_str());
    hidden(&mut out, "auth_session", form.auth_session.expose());
    hidden(&mut out, "csrf_token", form.csrf_token.expose());
    let mut focused = false;
    for field in form.step.fields {
        let value = prefill(field, inputs);
        let kind = match field.kind {
            InputKind::Text => "type=\"text\" autocapitalize=\"none\" spellcheck=\"false\"",
            InputKind::Secret => "type=\"password\"",
        };
        let name = escape(field.name);
        out.push_str(&format!(
            "<label for=\"{name}\">{}</label>\n<input id=\"{name}\" name=\"{name}\" {kind} autocomplete=\"{}\" required",
            text(locale, field.label, &[]),
            autocomplete(field)
        ));
        if let Some(value) = value {
            out.push_str(&format!(" value=\"{}\"", escape(value)));
        } else if !focused {
            focused = true;
            out.push_str(" autofocus");
        }
        out.push_str(">\n");
    }
    let action = if form.step.id == CREDENTIALS.id {
        Key::PageSubmitSignIn
    } else {
        Key::PageSubmitContinue
    };
    out.push_str(&format!(
        "<button type=\"submit\">{}</button>\n</form>\n",
        text(locale, action, &[])
    ));
    out
}

fn html(
    status: StatusCode,
    locale: Option<Locale>,
    form_action: Option<&str>,
    body: String,
) -> Response {
    let mut response = (
        status,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(HTML)),
            (header::CONTENT_SECURITY_POLICY, policy_header(form_action)),
        ],
        body,
    )
        .into_response();
    if let Some(locale) = locale {
        mark_localized(response.headers_mut(), locale);
    }
    response
}

pub fn form(
    client_id: &ClientId,
    form: &HostedForm,
    inputs: &BTreeMap<String, Secret>,
    form_action: &str,
    locale: Locale,
) -> Response {
    let title = render(locale, Key::PageTitle, &[]);
    let body = document(
        locale,
        &title,
        &form_body(client_id, form, inputs, None, locale),
    );
    html(StatusCode::OK, Some(locale), Some(form_action), body)
}

pub fn busy(
    client_id: &ClientId,
    form: &HostedForm,
    inputs: &BTreeMap<String, Secret>,
    form_action: &str,
    locale: Locale,
) -> Response {
    let title = render(locale, Key::PageTitle, &[]);
    let body = document(
        locale,
        &title,
        &form_body(client_id, form, inputs, Some(Key::PageBusy), locale),
    );
    let mut response = html(
        StatusCode::SERVICE_UNAVAILABLE,
        Some(locale),
        Some(form_action),
        body,
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(1_u64));
    response
}

pub fn empty() -> Response {
    html(StatusCode::OK, None, None, String::new())
}

pub fn notice(notice: Notice, locale: Locale) -> Response {
    let (title_key, message_key) = notice.keys();
    let title = render(locale, title_key, &[]);
    let body = document(
        locale,
        &title,
        &format!(
            "<h1>{}</h1>\n<p>{}</p>\n",
            escape(&title),
            text(locale, message_key, &[])
        ),
    );
    let mut response = html(notice.status(), Some(locale), None, body);
    if let Some(seconds) = notice.retry_after() {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
    }
    response
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::signin::{CHANGE_PASSWORD, StepFailure};

    fn sample(step: &'static crate::signin::StepSpec) -> HostedForm {
        HostedForm {
            auth_session: Secret::new("session\"<"),
            csrf_token: Secret::new("csrf&"),
            step,
            failure: Some(StepFailure::invalid_credentials()),
        }
    }

    async fn text(response: Response) -> String {
        String::from_utf8(
            to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap()
    }

    #[test]
    fn markup_characters_are_escaped() {
        assert_eq!(
            escape("<a href=\"x\">&'</a>"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;&lt;/a&gt;"
        );
    }

    #[test]
    fn the_inline_style_is_allowed_by_its_hash_only() {
        let policy = policy(Some("http://127.0.0.1:5000"));
        let digest = STANDARD.encode(Sha256::digest(STYLE.as_bytes()));
        assert!(policy.contains(&format!("style-src 'sha256-{digest}'")));
        assert!(policy.starts_with("default-src 'none';"));
        assert!(policy.contains("form-action 'self' http://127.0.0.1:5000;"));
        assert!(policy.contains("frame-ancestors 'none'"));
        assert!(!policy.contains("unsafe"));
        assert_eq!(super::policy(None), DEFAULT_POLICY);
    }

    #[tokio::test]
    async fn submitted_names_are_escaped_and_secrets_never_echoed() {
        let inputs = BTreeMap::from([
            ("username".to_owned(), Secret::new("\"><script>x</script>")),
            ("password".to_owned(), Secret::new("hunter2-secret")),
        ]);
        let page = text(form(
            &ClientId::Desktop,
            &sample(&CREDENTIALS),
            &inputs,
            "http:",
            Locale::En,
        ))
        .await;
        assert!(!page.contains("<script>"));
        assert!(page.contains("value=\"&quot;&gt;&lt;script&gt;x&lt;/script&gt;\""));
        assert!(!page.contains("hunter2-secret"));
        assert!(page.contains("value=\"session&quot;&lt;\""));
        assert!(page.contains("autocomplete=\"username\""));
        assert!(
            page.contains(
                "type=\"password\" autocomplete=\"current-password\" required autofocus>"
            )
        );
        assert!(page.contains("<label for=\"username\">Email</label>"));
        assert!(page.contains("role=\"alert\">The email or password is incorrect.</p>"));
        assert!(!page.contains("<script"));
        let change = text(form(
            &ClientId::Console,
            &sample(&CHANGE_PASSWORD),
            &BTreeMap::new(),
            "x:",
            Locale::En,
        ))
        .await;
        assert_eq!(change.matches("autocomplete=\"new-password\"").count(), 2);
        assert_eq!(change.matches(" autofocus").count(), 1);
    }

    #[tokio::test]
    async fn the_page_answers_in_the_chosen_locale_and_says_so() {
        let reply = form(
            &ClientId::Desktop,
            &sample(&CREDENTIALS),
            &BTreeMap::new(),
            "http:",
            Locale::Ru,
        );
        assert_eq!(reply.headers()[header::CONTENT_LANGUAGE], "ru");
        assert_eq!(reply.headers()[header::VARY], "accept-language");
        let page = text(reply).await;
        assert!(page.contains("<html lang=\"ru\">"));
        assert!(page.contains("<label for=\"username\">Электронная почта</label>"));
        assert!(page.contains("Неверный адрес электронной почты или пароль."));
        assert!(page.contains("<button type=\"submit\">Войти</button>"));
        assert!(!page.contains("The email or password"));
        let notice = notice(Notice::Expired, Locale::En);
        assert_eq!(notice.headers()[header::CONTENT_LANGUAGE], "en");
        assert!(text(notice).await.contains("This sign-in page has expired"));
    }

    #[tokio::test]
    async fn every_locale_gets_a_page_in_its_own_language() {
        for locale in Locale::ALL {
            let reply = form(
                &ClientId::Desktop,
                &sample(&CREDENTIALS),
                &BTreeMap::new(),
                "http:",
                locale,
            );
            assert_eq!(reply.headers()[header::CONTENT_LANGUAGE], locale.tag());
            let page = text(reply).await;
            assert!(
                page.contains(&format!("<html lang=\"{}\">", locale.tag())),
                "{locale:?}"
            );
            let label = super::text(locale, Key::FieldPassword, &[]);
            assert!(
                page.contains(&format!("<label for=\"password\">{label}</label>")),
                "{locale:?}"
            );
        }
    }

    #[test]
    fn substituted_values_are_escaped() {
        let hostile = "<img src=x onerror=alert(1)>&\"'";
        let shown = super::text(Locale::En, Key::PageContinueTo, &[("client", hostile)]);
        assert_eq!(
            shown,
            "Continue to &lt;img src=x onerror=alert(1)&gt;&amp;&quot;&#39;"
        );
        let shown = super::text(Locale::Ru, Key::PolicyTooShort, &[("min", hostile)]);
        assert!(!shown.contains('<'));
        assert!(shown.contains("&lt;img"));
    }

    #[tokio::test]
    async fn a_failure_message_with_markup_in_it_is_escaped() {
        let hostile = HostedForm {
            failure: Some(StepFailure::with_params(
                Key::PolicyTooShort,
                vec![("min", "<b>9</b>".to_owned())],
            )),
            ..sample(&CREDENTIALS)
        };
        let page = text(form(
            &ClientId::Desktop,
            &hostile,
            &BTreeMap::new(),
            "http:",
            Locale::En,
        ))
        .await;
        assert!(page.contains("at least &lt;b&gt;9&lt;/b&gt; characters"));
        assert!(!page.contains("<b>"));
    }

    #[test]
    fn the_head_probe_carries_no_language() {
        assert!(!empty().headers().contains_key(header::CONTENT_LANGUAGE));
    }
}
