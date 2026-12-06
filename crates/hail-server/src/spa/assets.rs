use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use crate::profile::etag_of;

pub const INDEX: &str = "index.html";
const HASHED_DIRECTORY: &str = "assets/";
const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const REVALIDATE: &str = "no-cache";
const OCTET_STREAM: &str = "application/octet-stream";
const SOURCE_MAP: &str = "map";
const CONTENT_TYPES: [(&str, &str); 18] = [
    ("html", "text/html; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("mjs", "text/javascript; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("json", "application/json"),
    ("webmanifest", "application/manifest+json"),
    ("txt", "text/plain; charset=utf-8"),
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
    ("ico", "image/x-icon"),
    ("woff2", "font/woff2"),
    ("woff", "font/woff"),
    ("wasm", "application/wasm"),
];

static EMBEDDED: LazyLock<Arc<Assets>> = LazyLock::new(|| Arc::new(Assets::new(embedded_files())));

pub struct Asset {
    pub(super) body: &'static [u8],
    pub(super) content_type: &'static str,
    pub(super) cache_control: &'static str,
    pub(super) etag: String,
}

#[derive(Default)]
pub struct Assets {
    files: HashMap<String, Asset>,
}

impl Assets {
    pub fn new<I>(files: I) -> Assets
    where
        I: IntoIterator<Item = (String, &'static [u8])>,
    {
        let files = files
            .into_iter()
            .filter(|(path, _)| shipped(path))
            .map(|(path, body)| {
                let asset = Asset {
                    body,
                    content_type: content_type(&path),
                    cache_control: cache_control(&path),
                    etag: etag_of(body),
                };
                (path, asset)
            })
            .collect();
        Assets { files }
    }

    pub fn embedded() -> Arc<Assets> {
        EMBEDDED.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub(super) fn get(&self, path: &str) -> Option<&Asset> {
        self.files.get(path)
    }
}

fn extension(path: &str) -> Option<&str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map(|(_, extension)| extension)
}

fn shipped(path: &str) -> bool {
    extension(path).is_none_or(|extension| !extension.eq_ignore_ascii_case(SOURCE_MAP))
}

fn content_type(path: &str) -> &'static str {
    let Some(extension) = extension(path) else {
        return OCTET_STREAM;
    };
    CONTENT_TYPES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(extension))
        .map_or(OCTET_STREAM, |(_, content_type)| content_type)
}

fn cache_control(path: &str) -> &'static str {
    if path.starts_with(HASHED_DIRECTORY) {
        IMMUTABLE
    } else {
        REVALIDATE
    }
}

#[cfg(feature = "console-embed")]
static DIST: include_dir::Dir<'static> =
    include_dir::include_dir!("$CARGO_MANIFEST_DIR/../../console/dist");

#[cfg(feature = "console-embed")]
fn embedded_files() -> Vec<(String, &'static [u8])> {
    let mut found = Vec::new();
    let mut pending = vec![&DIST];
    while let Some(directory) = pending.pop() {
        for entry in directory.entries() {
            match entry {
                include_dir::DirEntry::Dir(child) => pending.push(child),
                include_dir::DirEntry::File(file) => found.push((
                    file.path().to_string_lossy().replace('\\', "/"),
                    file.contents(),
                )),
            }
        }
    }
    found
}

#[cfg(not(feature = "console-embed"))]
fn embedded_files() -> Vec<(String, &'static [u8])> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_types_follow_the_extension() {
        assert_eq!(content_type("index.html"), "text/html; charset=utf-8");
        assert_eq!(
            content_type("assets/index-CK8CmeNq.JS"),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            content_type("assets/index-Bx1.css"),
            "text/css; charset=utf-8"
        );
        assert_eq!(content_type("favicon.svg"), "image/svg+xml");
        assert_eq!(content_type("assets/inter-latin.woff2"), "font/woff2");
        assert_eq!(content_type("assets/a.b/c"), OCTET_STREAM);
        assert_eq!(content_type("assets/blob.bin"), OCTET_STREAM);
    }

    #[test]
    fn source_maps_are_never_embedded() {
        let assets = Assets::new([
            ("assets/index-CK8CmeNq.js".to_owned(), b"a".as_slice()),
            ("assets/index-CK8CmeNq.js.map".to_owned(), b"b".as_slice()),
            ("assets/index-CK8CmeNq.css.MAP".to_owned(), b"c".as_slice()),
        ]);
        assert!(assets.get("assets/index-CK8CmeNq.js").is_some());
        assert!(assets.get("assets/index-CK8CmeNq.js.map").is_none());
        assert!(assets.get("assets/index-CK8CmeNq.css.MAP").is_none());
    }

    #[test]
    fn only_the_hashed_directory_is_immutable() {
        assert_eq!(cache_control("assets/index-CK8CmeNq.js"), IMMUTABLE);
        assert_eq!(cache_control(INDEX), REVALIDATE);
        assert_eq!(cache_control("favicon.svg"), REVALIDATE);
        assert_eq!(cache_control("assetsx/a.js"), REVALIDATE);
    }
}
