mod normalize;
pub mod response;

pub use normalize::{
    AvatarError, AvatarFormat, DEADLINE, DIGEST_BYTES, JPEG_QUALITY, MAX_ALLOC_BYTES,
    MAX_INPUT_BYTES, MAX_PIXELS, MAX_SIDE, MIN_SIDE, Normalized, OUTPUT_SIDE, QUEUE_WAIT, WORKERS,
    normalize, processing_slots,
};

pub const UPLOAD_PREFIX: char = 'h';

pub fn upload_version(image: &Normalized) -> String {
    format!("{UPLOAD_PREFIX}{}", image.digest())
}
