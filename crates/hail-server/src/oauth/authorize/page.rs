use std::collections::BTreeMap;

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hail_proto::Secret;
use hail_proto::auth::ClientId;

use crate::discovery::AUTHORIZE_PATH;
use crate::signin::{
    CREDENTIALS, FieldSpec, HostedForm, InputKind, MAX_USERNAME_BYTES, has_control,
};

const HTML: &str = "text/html; charset=utf-8";
const STYLE: &str = "body{margin:0;background:#f4f5f7;color:#1b1f24;font:16px/1.5 system-ui,-apple-system,\"Segoe UI\",sans-serif}main{box-sizing:border-box;max-width:24rem;margin:4rem auto;padding:2rem;background:#fff;border:1px solid #d5d9de;border-radius:8px}h1{margin:0;font-size:1.5rem}p{margin:.5rem 0 0}label{display:block;margin-top:1rem;font-size:.875rem;font-weight:600}input{box-sizing:border-box;width:100%;margin-top:.25rem;padding:.5rem;font:inherit;border:1px solid #6b737d;border-radius:4px}button{width:100%;margin-top:1.5rem;padding:.625rem;font:inherit;font-weight:600;color:#fff;background:#0a66c2;border:0;border-radius:4px}.error{color:#b3261e;font-weight:600}";
const STYLE_SOURCE: &str = "'sha256-2KRZQt9+g4BpihCThlUQSBGFcxu6jRNEmiSs7f2jSVc='";
const DEFAULT_POLICY: &str = "default-src 'none'; style-src 'sha256-2KRZQt9+g4BpihCThlUQSBGFcxu6jRNEmiSs7f2jSVc='; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";
const BUSY: &str = "The server is busy. Try again in a moment.";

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

    fn text(self) -> (&'static str, &'static str) {
        match self {
            Notice::InvalidLink => (
                "This sign-in link is not valid",
                "Start signing in again from the Hail app.",
            ),
            Notice::UnknownApp => (
                "This app is not registered",
                "The sign-in link names an app or a return address that this server does not know. Start signing in again from the Hail app.",
            ),
            Notice::Expired => (
                "This sign-in page has expired",
                "Start signing in again from the Hail app.",
            ),
            Notice::Resubmitted => (
                "This form cannot be used again",
                "The form was already sent or did not come from this page. Start signing in again from the Hail app.",
            ),
            Notice::TooMany(_) => ("Too many attempts", "Wait a minute, then try again."),
            Notice::Busy | Notice::Unavailable => ("The server is busy", "Try again in a moment."),
            Notice::Timeout => ("The form did not arrive in time", "Go back and try again."),
            Notice::Failed => (
                "Sign-in failed",
                "The server could not complete the sign-in. Try again later.",
            ),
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

fn client_name(client_id: &ClientId) -> &'static str {
    match client_id {
        ClientId::Desktop => "Hail for desktop",
        ClientId::Ios => "Hail for iOS",
        ClientId::Android => "Hail for Android",
        ClientId::Cli => "Hail command line",
        ClientId::Console => "Hail admin console",
        ClientId::Unknown(_) => "Hail",
    }
}

fn autocomplete(field: &FieldSpec) -> &'static str {
    match field.name {
        "username" => "username",
        "password" => "current-password",
        "new_password" | "confirm_password" => "new-password",
        _ => "off",
    }
}

fn document(title: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{} - Hail</title>\n<style>{STYLE}</style>\n</head>\n<body>\n<main>\n{body}</main>\n</body>\n</html>\n",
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
    notice: Option<&str>,
) -> String {
    let mut out = format!(
        "<h1>Sign in</h1>\n<p>Continue to {}</p>\n",
        escape(client_name(client_id))
    );
    if let Some(message) = form.step.message {
        out.push_str(&format!("<p>{}</p>\n", escape(message)));
    }
    if let Some(error) = form
        .failure
        .as_ref()
        .map(|failure| failure.message.as_str())
        .or(notice)
    {
        out.push_str(&format!(
            "<p class=\"error\" role=\"alert\">{}</p>\n",
            escape(error)
        ));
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
            escape(field.label),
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
        "Sign in"
    } else {
        "Continue"
    };
    out.push_str(&format!(
        "<button type=\"submit\">{action}</button>\n</form>\n"
    ));
    out
}

fn html(status: StatusCode, form_action: Option<&str>, body: String) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(HTML)),
            (header::CONTENT_SECURITY_POLICY, policy_header(form_action)),
        ],
        body,
    )
        .into_response()
}

pub fn form(
    client_id: &ClientId,
    form: &HostedForm,
    inputs: &BTreeMap<String, Secret>,
    form_action: &str,
) -> Response {
    let body = document("Sign in", &form_body(client_id, form, inputs, None));
    html(StatusCode::OK, Some(form_action), body)
}

pub fn busy(
    client_id: &ClientId,
    form: &HostedForm,
    inputs: &BTreeMap<String, Secret>,
    form_action: &str,
) -> Response {
    let body = document("Sign in", &form_body(client_id, form, inputs, Some(BUSY)));
    let mut response = html(StatusCode::SERVICE_UNAVAILABLE, Some(form_action), body);
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(1_u64));
    response
}

pub fn empty() -> Response {
    html(StatusCode::OK, None, String::new())
}

pub fn notice(notice: Notice) -> Response {
    let (title, message) = notice.text();
    let body = document(
        title,
        &format!("<h1>{}</h1>\n<p>{}</p>\n", escape(title), escape(message)),
    );
    let mut response = html(notice.status(), None, body);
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
        ))
        .await;
        assert_eq!(change.matches("autocomplete=\"new-password\"").count(), 2);
        assert_eq!(change.matches(" autofocus").count(), 1);
    }
}
