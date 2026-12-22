use std::sync::Arc;

use hail_core::avatar::{is_token, is_user_id};
use tauri::http::{HeaderValue, Method, Request, Response, StatusCode, Uri, header};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder};

use crate::commands::SharedBridge;
use crate::windows::MAIN;

pub const SCHEME: &str = "avatar";
const HOSTS: [&str; 2] = ["localhost", "avatar.localhost"];
const JPEG: &str = "image/jpeg";
const PRIVATE: &str = "private, no-store";
const NOT_KEPT: &str = "no-store";
const NOSNIFF: &str = "nosniff";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picture<'a> {
    pub user_id: &'a str,
    pub token: &'a str,
}

pub fn parse<'a>(method: &Method, uri: &'a Uri) -> Option<Picture<'a>> {
    if method != Method::GET || uri.query().is_some() || uri.port().is_some() {
        return None;
    }
    if !uri.host().is_some_and(|host| HOSTS.contains(&host)) {
        return None;
    }
    let (user_id, token) = uri.path().strip_prefix('/')?.split_once('/')?;
    (is_user_id(user_id) && is_token(token)).then_some(Picture { user_id, token })
}

fn answer(status: StatusCode, cache: &'static str, body: Vec<u8>) -> Response<Vec<u8>> {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static(NOSNIFF),
    );
    if status == StatusCode::OK {
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(JPEG));
    }
    response
}

pub fn found(bytes: Vec<u8>) -> Response<Vec<u8>> {
    answer(StatusCode::OK, PRIVATE, bytes)
}

pub fn missing() -> Response<Vec<u8>> {
    answer(StatusCode::NOT_FOUND, NOT_KEPT, Vec::new())
}

pub fn serve<R: Runtime>(
    context: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    if context.webview_label() != MAIN {
        return responder.respond(missing());
    }
    let Some(picture) = parse(request.method(), request.uri()) else {
        return responder.respond(missing());
    };
    let Some(bridge) = context
        .app_handle()
        .try_state::<SharedBridge>()
        .map(|bridge| Arc::clone(&bridge))
    else {
        return responder.respond(missing());
    };
    let user_id = picture.user_id.to_owned();
    let token = picture.token.to_owned();
    tauri::async_runtime::spawn(async move {
        let response = match bridge.avatar(&user_id, &token).await {
            Some(bytes) => found(bytes),
            None => missing(),
        };
        responder.respond(response);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e";
    const TOKEN: &str = "h0123456789abcdef";

    fn parsed(method: &Method, text: &str) -> Option<(String, String)> {
        let uri: Uri = text.parse().unwrap();
        parse(method, &uri).map(|picture| (picture.user_id.to_owned(), picture.token.to_owned()))
    }

    #[test]
    fn a_picture_url_names_exactly_one_user_and_one_token_on_every_platform() {
        let expected = Some((ID.to_owned(), TOKEN.to_owned()));
        for url in [
            format!("avatar://localhost/{ID}/{TOKEN}"),
            format!("http://avatar.localhost/{ID}/{TOKEN}"),
            format!("https://avatar.localhost/{ID}/{TOKEN}"),
        ] {
            assert_eq!(parsed(&Method::GET, &url), expected, "{url}");
        }
    }

    #[test]
    fn anything_but_two_valid_segments_on_the_scheme_host_is_refused() {
        let upper = ID.to_uppercase();
        let long = "a".repeat(4096);
        let refused = [
            format!("avatar://localhost/{ID}"),
            format!("avatar://localhost/{ID}/{TOKEN}/"),
            format!("avatar://localhost/{ID}/{TOKEN}/extra"),
            format!("avatar://localhost/x/{ID}/{TOKEN}"),
            format!("avatar://localhost//{ID}/{TOKEN}"),
            format!("avatar://localhost/{ID}/{TOKEN}?v=1"),
            format!("avatar://localhost:8080/{ID}/{TOKEN}"),
            format!("avatar://example.org/{ID}/{TOKEN}"),
            format!("http://localhost.example/{ID}/{TOKEN}"),
            format!("avatar://localhost/{ID}/h0123456789ABCDEF"),
            format!("avatar://localhost/{ID}/x0123456789abcdef"),
            format!("avatar://localhost/{ID}/..%2F..%2Fetc"),
            format!("avatar://localhost/{upper}/{TOKEN}"),
            format!("avatar://localhost/..%2F..%2F..%2F..%2F..%2F..%2F..%2F..%2F/{TOKEN}"),
            format!("avatar://localhost/{long}/{TOKEN}"),
            format!("avatar://localhost/0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d%C3%A9/{TOKEN}"),
        ];
        for url in refused {
            assert_eq!(parsed(&Method::GET, &url), None, "{url}");
        }
        let good = format!("avatar://localhost/{ID}/{TOKEN}");
        for method in [Method::POST, Method::HEAD, Method::OPTIONS] {
            assert_eq!(parsed(&method, &good), None, "{method}");
        }
    }

    #[test]
    fn a_picture_is_a_private_jpeg_and_a_miss_is_an_empty_404_without_reflected_input() {
        let image = found(vec![0xFF, 0xD8, 0xFF]);
        assert_eq!(image.status(), StatusCode::OK);
        assert_eq!(image.headers()[header::CONTENT_TYPE], JPEG);
        assert_eq!(image.headers()[header::CACHE_CONTROL], "private, no-store");
        assert_eq!(image.headers()[header::X_CONTENT_TYPE_OPTIONS], NOSNIFF);
        assert_eq!(image.headers().len(), 3);
        assert_eq!(image.body(), &[0xFF, 0xD8, 0xFF]);
        let miss = missing();
        assert_eq!(miss.status(), StatusCode::NOT_FOUND);
        assert!(miss.body().is_empty());
        assert_eq!(miss.headers()[header::X_CONTENT_TYPE_OPTIONS], NOSNIFF);
        assert_eq!(miss.headers()[header::CACHE_CONTROL], NOT_KEPT);
        assert_eq!(miss.headers().len(), 2);
    }
}
