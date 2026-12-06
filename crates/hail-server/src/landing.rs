use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::admin::SIGN_IN_PATH;
use crate::discovery::{DISCOVERY_PATH, DiscoveryState};
use crate::oauth::authorize::escape;

pub const LANDING_PATH: &str = "/";
const HTML: &str = "text/html; charset=utf-8";
const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const STYLE: &str = "html{color-scheme:light dark}body{margin:0;background:#f4f5f7;color:#1b1f24;font:16px/1.5 system-ui,-apple-system,\"Segoe UI\",sans-serif}main{box-sizing:border-box;max-width:36rem;margin:4rem auto;padding:2rem}h1{margin:0 0 .5rem;font-size:2rem}p{margin:.75rem 0 0}code{overflow-wrap:anywhere}a{color:#0a66c2}ul{margin:.75rem 0 0;padding-left:1.25rem}@media (prefers-color-scheme:dark){body{background:#14171a;color:#e6e8eb}a{color:#6cb2ff}}";

fn render(issuer: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>Hail</title>\n<style>{STYLE}</style>\n</head>\n<body>\n<main>\n<h1>Hail</h1>\n<p>This is a Hail server.</p>\n<p><code>{issuer}</code></p>\n<p>Open the Hail app and enter this server address to sign in.</p>\n<ul>\n<li><a href=\"{SIGN_IN_PATH}\">Administration console</a></li>\n<li><a href=\"{DISCOVERY_PATH}\">Server discovery document</a></li>\n</ul>\n</main>\n</body>\n</html>\n",
        issuer = escape(issuer),
    )
}

pub async fn landing(State(discovery): State<DiscoveryState>) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(HTML)),
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(POLICY),
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
        ],
        render(discovery.config.issuer.as_str()),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_issuer_is_escaped_for_html() {
        let page = render("https://x.example/<b>\"&'");
        assert!(page.contains("<code>https://x.example/&lt;b&gt;&quot;&amp;&#39;</code>"));
        assert!(!page.contains("<b>"));
    }
}
