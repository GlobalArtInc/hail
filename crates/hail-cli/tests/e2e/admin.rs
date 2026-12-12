use serde_json::Value;

use crate::http::{self, Response};
use crate::settings::Settings;

const SIGN_IN_COOKIE: &str = "__Host-hail-console-sign-in";
const SESSION_COOKIE: &str = "__Host-hail-console";
const ADMIN_PREFIX: &str = "/api/v1/admin";

pub struct Console {
    port: u16,
    origin: String,
    cookie: String,
    csrf: String,
}

fn cookie_pair(response: &Response, name: &str) -> String {
    let prefix = format!("{name}=");
    response
        .headers_named("set-cookie")
        .find(|value| value.starts_with(&prefix))
        .and_then(|value| value.split(';').next())
        .unwrap_or_else(|| panic!("the answer set no {name} cookie: {}", response.summary()))
        .to_owned()
}

fn location(response: &Response, status: u16, what: &str) -> String {
    assert_eq!(response.status, status, "{what}: {}", response.summary());
    response
        .header("location")
        .unwrap_or_else(|| panic!("{what}: no Location header"))
        .to_owned()
}

fn path_and_query(location: &str) -> String {
    match location
        .strip_prefix("http://")
        .or_else(|| location.strip_prefix("https://"))
    {
        Some(rest) => rest
            .find('/')
            .map_or("/".to_owned(), |at| rest[at..].to_owned()),
        None => location.to_owned(),
    }
}

pub fn hidden(html: &str, name: &str) -> String {
    let marker = format!("name=\"{name}\" value=\"");
    let start = html
        .find(&marker)
        .unwrap_or_else(|| panic!("the hosted page has no {name} field"))
        + marker.len();
    let end = html[start..].find('"').expect("unterminated field") + start;
    html[start..end].to_owned()
}

impl Console {
    pub fn sign_in(settings: &Settings, new_password: &str) -> Console {
        let port = settings.port;
        let origin = settings.issuer.clone();
        let browser = [
            ("Origin", origin.as_str()),
            ("Sec-Fetch-Site", "same-origin"),
        ];
        let started = http::send(port, "GET", "/console/sign-in", &[], &[]);
        let pending = cookie_pair(&started, SIGN_IN_COOKIE);
        let authorize = path_and_query(&location(&started, 303, "console sign-in start"));
        let mut page = http::send(port, "GET", &authorize, &[], &[]);
        assert_eq!(page.status, 200, "hosted page: {}", page.summary());
        let answer = |page: &Response, extra: &[(&str, &str)]| {
            let html = page.text();
            let client = hidden(&html, "client_id");
            let session = hidden(&html, "auth_session");
            let csrf = hidden(&html, "csrf_token");
            let mut pairs = vec![
                ("client_id", client.as_str()),
                ("auth_session", session.as_str()),
                ("csrf_token", csrf.as_str()),
            ];
            pairs.extend_from_slice(extra);
            let body = http::form(&pairs);
            let mut headers = vec![("Content-Type", "application/x-www-form-urlencoded")];
            headers.extend_from_slice(&browser);
            http::send(port, "POST", "/oauth/authorize", &headers, body.as_bytes())
        };
        let admin_password = settings.secret("admin_password");
        page = answer(
            &page,
            &[
                ("username", settings.admin_email.as_str()),
                ("password", admin_password.as_str()),
            ],
        );
        if page.status == 200 && page.text().contains("name=\"new_password\"") {
            page = answer(
                &page,
                &[
                    ("new_password", new_password),
                    ("confirm_password", new_password),
                ],
            );
        }
        let callback = path_and_query(&location(&page, 303, "hosted sign-in"));
        let finished = http::send(port, "GET", &callback, &[("Cookie", pending.as_str())], &[]);
        assert_eq!(
            path_and_query(&location(&finished, 303, "console callback")),
            "/console/",
            "console callback went elsewhere"
        );
        let cookie = cookie_pair(&finished, SESSION_COOKIE);
        let session = http::send(
            port,
            "GET",
            &format!("{ADMIN_PREFIX}/session"),
            &[("Cookie", cookie.as_str())],
            &[],
        );
        assert_eq!(
            session.status,
            200,
            "console session: {}",
            session.summary()
        );
        let csrf = session.json()["csrf_token"]
            .as_str()
            .expect("csrf token")
            .to_owned();
        Console {
            port,
            origin,
            cookie,
            csrf,
        }
    }

    pub fn call(
        &self,
        method: &str,
        path: &str,
        if_match: Option<&str>,
        body: Option<&Value>,
        expect: u16,
    ) -> Response {
        let mut headers = vec![
            ("Cookie", self.cookie.as_str()),
            ("Origin", self.origin.as_str()),
            ("Sec-Fetch-Site", "same-origin"),
            ("X-CSRF-Token", self.csrf.as_str()),
            ("Accept", "application/json"),
        ];
        if let Some(tag) = if_match {
            headers.push(("If-Match", tag));
        }
        let payload = body.map(|value| value.to_string());
        if payload.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        let response = http::send(
            self.port,
            method,
            &format!("{ADMIN_PREFIX}{path}"),
            &headers,
            payload.as_deref().unwrap_or("").as_bytes(),
        );
        assert_eq!(
            response.status,
            expect,
            "{method} {path}: {}",
            response.summary()
        );
        response
    }

    pub fn get(&self, path: &str) -> Response {
        self.call("GET", path, None, None, 200)
    }
}

pub fn etag(response: &Response) -> String {
    response
        .header("etag")
        .map(str::to_owned)
        .or_else(|| response.json()["etag"].as_str().map(str::to_owned))
        .expect("the answer carries no ETag")
}
