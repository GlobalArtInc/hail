pub mod gravatar;
mod normalize;
pub mod response;

use axum::http::{HeaderMap, header};

pub use normalize::{
    AvatarError, AvatarFormat, DEADLINE, DIGEST_BYTES, JPEG_QUALITY, MAX_ALLOC_BYTES,
    MAX_INPUT_BYTES, MAX_PIXELS, MAX_SIDE, MIN_SIDE, Normalized, OUTPUT_SIDE, QUEUE_WAIT, WORKERS,
    normalize, processing_slots,
};

pub const UPLOAD_PREFIX: char = 'h';

pub fn upload_version(image: &Normalized) -> String {
    format!("{UPLOAD_PREFIX}{}", image.digest())
}

pub fn declared(headers: &HeaderMap) -> Option<AvatarFormat> {
    let mut values = headers.get_all(header::CONTENT_TYPE).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    AvatarFormat::from_content_type(value.to_str().ok()?).ok()
}
