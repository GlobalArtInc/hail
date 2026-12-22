#![allow(dead_code)]

use std::io::Cursor;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use serde_json::Value;
use tower::ServiceExt;
use uuid::Uuid;

use crate::admin_crud_support::{ADMIN_BASE, Console};
use crate::tokens_support::ISSUER;

pub const CURRENT: &str = "private, max-age=31536000, immutable";
pub const STALE: &str = "private, max-age=86400";
pub const MISSING: &str = "private, max-age=86400";
pub const MISSING_VERSION: &str = "private, max-age=60";

pub struct Raw {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Raw {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    pub fn header(&self, name: header::HeaderName) -> Option<&str> {
        self.headers.get(name).map(|value| value.to_str().unwrap())
    }

    pub fn summary(&self) -> String {
        format!("status {}: {}", self.status.as_u16(), self.json())
    }
}

pub async fn raw(router: &Router, request: Request<Body>) -> Raw {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    Raw {
        status,
        headers,
        body,
    }
}

pub fn client_path(user: Uuid, query: &str) -> String {
    format!("/api/v1/users/{user}/avatar{query}")
}

pub fn admin_request(
    console: &Console,
    method: Method,
    path: &str,
    content_type: Option<&str>,
    body: Body,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(format!("{ADMIN_BASE}{path}"))
        .header(header::COOKIE, &console.cookie)
        .header(header::ORIGIN, ISSUER)
        .header("sec-fetch-site", "same-origin")
        .header("x-csrf-token", &console.csrf);
    if let Some(content_type) = content_type {
        builder = builder.header(header::CONTENT_TYPE, content_type);
    }
    builder.body(body).unwrap()
}

pub fn png(width: u32, height: u32) -> Vec<u8> {
    coloured_png(width, height, [200, 60, 30])
}

pub fn coloured_png(width: u32, height: u32, colour: [u8; 3]) -> Vec<u8> {
    let image = DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb(colour)));
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

pub fn assert_picture(raw: &Raw, cache: &str, version: &str) {
    assert_eq!(raw.status, StatusCode::OK, "{}", raw.summary());
    assert_eq!(raw.header(header::CONTENT_TYPE), Some("image/jpeg"));
    assert_eq!(raw.header(header::CACHE_CONTROL), Some(cache));
    assert_eq!(
        raw.header(header::ETAG),
        Some(format!("\"{version}\"").as_str())
    );
    assert_eq!(raw.header(header::X_CONTENT_TYPE_OPTIONS), Some("nosniff"));
    assert_eq!(
        raw.header(header::CONTENT_SECURITY_POLICY),
        Some("default-src 'none'")
    );
    assert_eq!(raw.header(header::PRAGMA), None);
}

pub fn assert_missing(raw: &Raw, cache: &str) {
    assert_eq!(raw.status, StatusCode::NOT_FOUND, "{}", raw.summary());
    assert_eq!(raw.json()["code"], "avatar_not_found");
    assert_eq!(
        raw.header(header::CONTENT_TYPE),
        Some("application/problem+json")
    );
    assert_eq!(raw.header(header::CACHE_CONTROL), Some(cache));
}

pub fn assert_admin_missing(raw: &Raw) {
    assert_eq!(raw.status, StatusCode::NOT_FOUND, "{}", raw.summary());
    assert_eq!(raw.json()["code"], "avatar_not_found");
    assert_eq!(
        raw.header(header::CONTENT_TYPE),
        Some("application/problem+json")
    );
    assert_eq!(raw.header(header::CACHE_CONTROL), Some("no-store"));
    assert_eq!(raw.header(header::PRAGMA), Some("no-cache"));
}

pub fn assert_refused(raw: &Raw, status: StatusCode, code: &str) {
    assert_eq!(raw.status, status, "{}", raw.summary());
    assert_eq!(raw.json()["code"], code, "{}", raw.summary());
    assert_eq!(raw.header(header::CACHE_CONTROL), Some("no-store"));
}
