use std::fmt;
use std::io::Cursor;
use std::time::{Duration, Instant};

use image::codecs::jpeg::JpegEncoder;
use image::error::LimitErrorKind;
use image::imageops::{self, FilterType};
use image::metadata::Orientation;
use image::{
    DynamicImage, GenericImageView, ImageBuffer, ImageDecoder, ImageError, ImageFormat,
    ImageReader, Limits, Pixel, Rgb, RgbImage, Rgba, RgbaImage, SubImage,
};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

pub const MAX_INPUT_BYTES: usize = 2 * 1024 * 1024;
pub const MIN_SIDE: u32 = 16;
pub const MAX_SIDE: u32 = 4096;
pub const MAX_PIXELS: u64 = 16_000_000;
pub const MAX_ALLOC_BYTES: u64 = 64 * 1024 * 1024;
pub const OUTPUT_SIDE: u32 = 256;
pub const JPEG_QUALITY: u8 = 85;
pub const WORKERS: usize = 1;
pub const QUEUE_WAIT: Duration = Duration::from_secs(1);
pub const DEADLINE: Duration = Duration::from_secs(5);
pub const DIGEST_BYTES: usize = 8;
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG_MAGIC: &[u8] = b"\xff\xd8\xff";
const RIFF_MAGIC: &[u8] = b"RIFF";
const WEBP_MAGIC: &[u8] = b"WEBP";
const JPEG_MARKER: u8 = 0xFF;
const JPEG_STUFFED_ZERO: u8 = 0x00;
const JPEG_TEMPORARY: u8 = 0x01;
const JPEG_FIRST_RESTART: u8 = 0xD0;
const JPEG_START_OF_IMAGE: u8 = 0xD8;
const JPEG_END_OF_IMAGE: u8 = 0xD9;
const JPEG_START_OF_SCAN: u8 = 0xDA;
const JPEG_LENGTH_BYTES: usize = 2;

static SLOTS: Semaphore = Semaphore::const_new(WORKERS);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AvatarError {
    #[error("the image is not a PNG, JPEG or WebP file of the declared type")]
    UnsupportedFormat,
    #[error("the image is larger than the upload limit")]
    TooLarge,
    #[error("the image dimensions are outside the allowed range")]
    DimensionsOutOfRange,
    #[error("the image could not be decoded")]
    Invalid,
    #[error("the image took longer than the deadline to process")]
    Timeout,
    #[error("too many images are being processed")]
    Busy,
    #[error("image processing failed")]
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarFormat {
    Png,
    Jpeg,
    WebP,
}

impl AvatarFormat {
    pub fn from_content_type(value: &str) -> Result<AvatarFormat, AvatarError> {
        let essence = value
            .split_once(';')
            .map_or(value, |(essence, _)| essence)
            .trim();
        if essence.eq_ignore_ascii_case("image/png") {
            Ok(AvatarFormat::Png)
        } else if essence.eq_ignore_ascii_case("image/jpeg") {
            Ok(AvatarFormat::Jpeg)
        } else if essence.eq_ignore_ascii_case("image/webp") {
            Ok(AvatarFormat::WebP)
        } else {
            Err(AvatarError::UnsupportedFormat)
        }
    }

    fn sniff(bytes: &[u8]) -> Result<AvatarFormat, AvatarError> {
        if bytes.starts_with(PNG_MAGIC) {
            Ok(AvatarFormat::Png)
        } else if bytes.starts_with(JPEG_MAGIC) {
            Ok(AvatarFormat::Jpeg)
        } else if bytes.starts_with(RIFF_MAGIC) && bytes.get(8..12) == Some(WEBP_MAGIC) {
            Ok(AvatarFormat::WebP)
        } else {
            Err(AvatarError::UnsupportedFormat)
        }
    }

    fn image_format(self) -> ImageFormat {
        match self {
            AvatarFormat::Png => ImageFormat::Png,
            AvatarFormat::Jpeg => ImageFormat::Jpeg,
            AvatarFormat::WebP => ImageFormat::WebP,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Normalized {
    jpeg: Vec<u8>,
    digest: String,
}

impl Normalized {
    pub fn jpeg(&self) -> &[u8] {
        &self.jpeg
    }

    pub fn into_jpeg(self) -> Vec<u8> {
        self.jpeg
    }

    pub fn size(&self) -> usize {
        self.jpeg.len()
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }
}

impl fmt::Debug for Normalized {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Normalized")
            .field("size", &self.jpeg.len())
            .field("digest", &self.digest)
            .finish_non_exhaustive()
    }
}

#[doc(hidden)]
pub fn processing_slots() -> &'static Semaphore {
    &SLOTS
}

pub async fn normalize(bytes: Vec<u8>, declared: AvatarFormat) -> Result<Normalized, AvatarError> {
    normalize_with(bytes, declared, &SLOTS, QUEUE_WAIT, DEADLINE).await
}

async fn normalize_with(
    bytes: Vec<u8>,
    declared: AvatarFormat,
    slots: &'static Semaphore,
    wait: Duration,
    budget: Duration,
) -> Result<Normalized, AvatarError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(AvatarError::TooLarge);
    }
    let format = AvatarFormat::sniff(&bytes)?;
    if format != declared {
        return Err(AvatarError::UnsupportedFormat);
    }
    let permit = tokio::time::timeout(wait, slots.acquire())
        .await
        .map_err(|_| AvatarError::Busy)?
        .map_err(|_| AvatarError::Failed)?;
    let cutoff = Instant::now()
        .checked_add(budget)
        .ok_or(AvatarError::Failed)?;
    let deadline = tokio::time::Instant::from_std(cutoff);
    let task = tokio::task::spawn_blocking(move || {
        let result = convert(&bytes, format, cutoff);
        drop(bytes);
        drop(permit);
        result
    });
    match tokio::time::timeout_at(deadline, task).await {
        Err(_) => Err(AvatarError::Timeout),
        Ok(Err(failure)) if failure.is_panic() => Err(AvatarError::Invalid),
        Ok(Err(_)) => Err(AvatarError::Failed),
        Ok(Ok(result)) => result,
    }
}

fn convert(bytes: &[u8], format: AvatarFormat, cutoff: Instant) -> Result<Normalized, AvatarError> {
    let (decoded, orientation) = decode(bytes, format)?;
    in_time(cutoff)?;
    let resized = thumbnail(decoded, cutoff)?;
    in_time(cutoff)?;
    let mut oriented = DynamicImage::ImageRgb8(resized);
    oriented.apply_orientation(orientation);
    let jpeg = encode(&oriented.into_rgb8())?;
    let digest = digest_of(&jpeg);
    Ok(Normalized { jpeg, digest })
}

fn limits() -> Limits {
    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC_BYTES);
    limits
}

fn decode(bytes: &[u8], format: AvatarFormat) -> Result<(DynamicImage, Orientation), AvatarError> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format.image_format());
    reader.limits(limits());
    let mut decoder = reader.into_decoder().map_err(header_error)?;
    let (width, height) = decoder.dimensions();
    if !within_dimensions(width, height) {
        return Err(AvatarError::DimensionsOutOfRange);
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut budget = limits();
    budget
        .reserve(decoder.total_bytes())
        .map_err(|_| AvatarError::DimensionsOutOfRange)?;
    decoder
        .set_limits(budget)
        .map_err(|_| AvatarError::Invalid)?;
    if format == AvatarFormat::Jpeg && !jpeg_is_complete(bytes) {
        return Err(AvatarError::Invalid);
    }
    let decoded = DynamicImage::from_decoder(decoder).map_err(|_| AvatarError::Invalid)?;
    Ok((decoded, orientation))
}

fn jpeg_is_complete(bytes: &[u8]) -> bool {
    let mut from = 0;
    let mut scanned = false;
    while let Some((at, code)) = next_jpeg_marker(bytes, from) {
        match code {
            JPEG_END_OF_IMAGE => return scanned,
            JPEG_STUFFED_ZERO | JPEG_TEMPORARY | JPEG_FIRST_RESTART..=JPEG_START_OF_IMAGE => {
                from = at + 1;
            }
            _ => {
                let Some(&[high, low]) = bytes.get(at + 1..at + 1 + JPEG_LENGTH_BYTES) else {
                    return false;
                };
                let length = usize::from(u16::from_be_bytes([high, low]));
                if length < JPEG_LENGTH_BYTES {
                    return false;
                }
                scanned |= code == JPEG_START_OF_SCAN;
                from = at + 1 + length;
            }
        }
    }
    false
}

fn next_jpeg_marker(bytes: &[u8], from: usize) -> Option<(usize, u8)> {
    let rest = bytes.get(from..)?;
    let prefix = rest.iter().position(|&byte| byte == JPEG_MARKER)?;
    let (offset, &code) = rest
        .iter()
        .enumerate()
        .skip(prefix)
        .find(|&(_, &byte)| byte != JPEG_MARKER)?;
    Some((from + offset, code))
}

fn header_error(error: ImageError) -> AvatarError {
    match error {
        ImageError::Limits(limit) if limit.kind() == LimitErrorKind::DimensionError => {
            AvatarError::DimensionsOutOfRange
        }
        _ => AvatarError::Invalid,
    }
}

fn within_dimensions(width: u32, height: u32) -> bool {
    let sides = MIN_SIDE..=MAX_SIDE;
    sides.contains(&width)
        && sides.contains(&height)
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

fn in_time(cutoff: Instant) -> Result<(), AvatarError> {
    if Instant::now() < cutoff {
        Ok(())
    } else {
        Err(AvatarError::Timeout)
    }
}

fn thumbnail(decoded: DynamicImage, cutoff: Instant) -> Result<RgbImage, AvatarError> {
    match decoded {
        DynamicImage::ImageRgb8(opaque) => Ok(shrink(&*centre(&opaque))),
        DynamicImage::ImageRgba8(mut translucent) => {
            flatten_centre(&mut translucent);
            in_time(cutoff)?;
            Ok(DynamicImage::ImageRgba8(shrink(&*centre(&translucent))).into_rgb8())
        }
        other => {
            let flattened = centre_on_white(&other);
            drop(other);
            in_time(cutoff)?;
            Ok(shrink(&flattened))
        }
    }
}

fn shrink<I>(image: &I) -> ImageBuffer<I::Pixel, Vec<<I::Pixel as Pixel>::Subpixel>>
where
    I: GenericImageView,
    I::Pixel: 'static,
    <I::Pixel as Pixel>::Subpixel: 'static,
{
    imageops::resize(image, OUTPUT_SIDE, OUTPUT_SIDE, FilterType::Lanczos3)
}

fn centre_square(width: u32, height: u32) -> (u32, u32, u32) {
    let side = width.min(height);
    let left = width.saturating_sub(side) / 2;
    let top = height.saturating_sub(side) / 2;
    (left, top, side)
}

fn centre<I: GenericImageView>(image: &I) -> SubImage<&I> {
    let (width, height) = image.dimensions();
    let (left, top, side) = centre_square(width, height);
    imageops::crop_imm(image, left, top, side, side)
}

fn flatten_centre(image: &mut RgbaImage) {
    let (width, height) = image.dimensions();
    let (left, top, side) = centre_square(width, height);
    let columns = left..left + side;
    let rows = top..top + side;
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        if columns.contains(&x) && rows.contains(&y) {
            let Rgb([red, green, blue]) = on_white(*pixel);
            *pixel = Rgba([red, green, blue, u8::MAX]);
        }
    }
}

fn centre_on_white(image: &DynamicImage) -> RgbImage {
    let view = centre(image);
    RgbImage::from_fn(view.width(), view.height(), |x, y| {
        on_white(view.get_pixel(x, y))
    })
}

fn on_white(pixel: Rgba<u8>) -> Rgb<u8> {
    let Rgba([red, green, blue, alpha]) = pixel;
    Rgb([blend(red, alpha), blend(green, alpha), blend(blue, alpha)])
}

fn blend(channel: u8, alpha: u8) -> u8 {
    let alpha = u32::from(alpha);
    let mixed = (u32::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255;
    u8::try_from(mixed).unwrap_or(u8::MAX)
}

fn encode(image: &RgbImage) -> Result<Vec<u8>, AvatarError> {
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
        .encode_image(image)
        .map_err(|_| AvatarError::Failed)?;
    Ok(jpeg)
}

fn digest_of(jpeg: &[u8]) -> String {
    Sha256::digest(jpeg)
        .iter()
        .take(DIGEST_BYTES)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
    use image::{ExtendedColorType, ImageEncoder};
    use tokio::task::JoinSet;

    use super::*;

    const RED: Rgb<u8> = Rgb([220, 20, 20]);
    const GREEN: Rgb<u8> = Rgb([20, 200, 20]);
    const BLUE: Rgb<u8> = Rgb([20, 20, 220]);
    const WHITE: Rgb<u8> = Rgb([255, 255, 255]);
    const PATIENCE: Duration = Duration::from_secs(30);

    fn exif(orientation: u8) -> Vec<u8> {
        let entry = b"II*\x00\x08\x00\x00\x00\x01\x00\x12\x01\x03\x00\x01\x00\x00\x00";
        [entry.as_slice(), &[orientation], &[0; 7]].concat()
    }

    fn stripes(width: u32, height: u32, colours: &[Rgb<u8>]) -> RgbImage {
        let bands = u32::try_from(colours.len()).unwrap();
        RgbImage::from_fn(width, height, |x, _| {
            colours[usize::try_from(x * bands / width).unwrap()]
        })
    }

    fn encoded(image: DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        encoded(
            DynamicImage::ImageRgb8(stripes(width, height, &[GREEN])),
            ImageFormat::Png,
        )
    }

    fn jpeg(image: &RgbImage, exif: &[u8], icc: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut out, 90);
        if !exif.is_empty() {
            encoder.set_exif_metadata(exif.to_vec()).unwrap();
        }
        if !icc.is_empty() {
            encoder.set_icc_profile(icc.to_vec()).unwrap();
        }
        encoder
            .write_image(
                image.as_raw(),
                image.width(),
                image.height(),
                ExtendedColorType::Rgb8,
            )
            .unwrap();
        out
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = u32::MAX;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let body = [kind.as_slice(), data].concat();
        [
            u32::try_from(data.len()).unwrap().to_be_bytes().as_slice(),
            &body,
            &crc32(&body).to_be_bytes(),
        ]
        .concat()
    }

    fn png_header(width: u32, height: u32, depth: u8, colour: u8) -> Vec<u8> {
        let ihdr = [
            width.to_be_bytes().as_slice(),
            &height.to_be_bytes(),
            &[depth, colour, 0, 0, 0],
        ]
        .concat();
        let idat = [
            [0x78, 0x01, 0x01, 0x00, 0x01, 0xFF, 0xFE].as_slice(),
            &[0; 256],
            &0x0100_0001_u32.to_be_bytes(),
        ]
        .concat();
        [
            PNG_MAGIC,
            &chunk(b"IHDR", &ihdr),
            &chunk(b"IDAT", &idat),
            &chunk(b"IEND", &[]),
        ]
        .concat()
    }

    fn reopened(normalized: &Normalized) -> RgbImage {
        let image =
            image::load_from_memory_with_format(normalized.jpeg(), ImageFormat::Jpeg).unwrap();
        assert_eq!((image.width(), image.height()), (OUTPUT_SIDE, OUTPUT_SIDE));
        image.to_rgb8()
    }

    fn assert_near(image: &RgbImage, x: u32, y: u32, expected: Rgb<u8>, tolerance: u8) {
        let actual = image.get_pixel(x, y);
        let close = actual
            .0
            .iter()
            .zip(expected.0)
            .all(|(actual, expected)| actual.abs_diff(expected) <= tolerance);
        assert!(
            close,
            "pixel ({x}, {y}) is {actual:?}, expected {expected:?}"
        );
    }

    fn assert_close(image: &RgbImage, x: u32, y: u32, expected: Rgb<u8>) {
        assert_near(image, x, y, expected, 40);
    }

    fn pool(permits: usize) -> &'static Semaphore {
        Box::leak(Box::new(Semaphore::new(permits)))
    }

    async fn run(bytes: Vec<u8>, declared: AvatarFormat) -> Result<Normalized, AvatarError> {
        normalize_with(bytes, declared, pool(4), PATIENCE, PATIENCE).await
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    fn markers(jpeg: &[u8]) -> Vec<u8> {
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        let mut found = Vec::new();
        let mut at = 2;
        loop {
            assert_eq!(jpeg[at], 0xFF, "no marker at {at}");
            let marker = jpeg[at + 1];
            found.push(marker);
            if marker == 0xD9 {
                assert_eq!(at + 2, jpeg.len(), "data after the end of image");
                return found;
            }
            at += 2 + usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
            if marker == 0xDA {
                while !(jpeg[at] == 0xFF
                    && jpeg[at + 1] != 0x00
                    && !(0xD0..=0xD7).contains(&jpeg[at + 1]))
                {
                    at += 1;
                }
            }
        }
    }

    #[tokio::test]
    async fn png_jpeg_and_webp_become_a_256_pixel_square_jpeg() {
        let image = DynamicImage::ImageRgb8(stripes(40, 30, &[GREEN]));
        for (written, declared) in [
            (ImageFormat::Png, AvatarFormat::Png),
            (ImageFormat::Jpeg, AvatarFormat::Jpeg),
            (ImageFormat::WebP, AvatarFormat::WebP),
        ] {
            let normalized = run(encoded(image.clone(), written), declared)
                .await
                .unwrap();
            assert_close(&reopened(&normalized), 128, 128, GREEN);
            assert_eq!(normalized.size(), normalized.jpeg().len());
            assert_eq!(normalized.digest().len(), 2 * DIGEST_BYTES);
            assert!(
                normalized
                    .digest()
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            );
        }
    }

    #[tokio::test]
    async fn wide_tall_and_odd_images_are_cut_to_their_centre_square() {
        let wide = DynamicImage::ImageRgb8(stripes(96, 32, &[RED, GREEN, BLUE]));
        let tall = wide.rotate90();
        let odd = DynamicImage::ImageRgb8(RgbImage::from_fn(65, 32, |x, _| match x {
            0..16 => RED,
            16..49 => GREEN,
            _ => BLUE,
        }));
        for image in [wide, tall, odd] {
            let bytes = encoded(image, ImageFormat::Png);
            let pixels = reopened(&run(bytes, AvatarFormat::Png).await.unwrap());
            for (x, y) in [(4, 4), (251, 4), (128, 128), (4, 251), (251, 251)] {
                assert_close(&pixels, x, y, GREEN);
            }
        }
    }

    #[tokio::test]
    async fn every_exif_orientation_is_applied() {
        let quadrants = RgbImage::from_fn(32, 32, |x, y| match (x < 16, y < 16) {
            (true, true) => RED,
            (false, true) => GREEN,
            (true, false) => BLUE,
            (false, false) => WHITE,
        });
        let corners = [
            [RED, GREEN, BLUE, WHITE],
            [GREEN, RED, WHITE, BLUE],
            [WHITE, BLUE, GREEN, RED],
            [BLUE, WHITE, RED, GREEN],
            [RED, BLUE, GREEN, WHITE],
            [BLUE, RED, WHITE, GREEN],
            [WHITE, GREEN, BLUE, RED],
            [GREEN, WHITE, RED, BLUE],
        ];
        for (orientation, expected) in (1..).zip(corners) {
            let bytes = jpeg(&quadrants, &exif(orientation), &[]);
            let pixels = reopened(&run(bytes, AvatarFormat::Jpeg).await.unwrap());
            let points = [(32, 32), (224, 32), (32, 224), (224, 224)];
            for ((x, y), colour) in points.into_iter().zip(expected) {
                assert_close(&pixels, x, y, colour);
            }
        }
    }

    #[tokio::test]
    async fn transparency_is_flattened_onto_white() {
        let half = RgbaImage::from_fn(32, 32, |x, _| {
            if x < 16 {
                Rgba([20, 20, 220, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let bytes = encoded(DynamicImage::ImageRgba8(half), ImageFormat::Png);
        let pixels = reopened(&run(bytes, AvatarFormat::Png).await.unwrap());
        assert_close(&pixels, 64, 128, BLUE);
        assert_close(&pixels, 192, 128, WHITE);
        let translucent = RgbaImage::from_pixel(32, 32, Rgba([60, 60, 60, 128]));
        let bytes = encoded(DynamicImage::ImageRgba8(translucent), ImageFormat::Png);
        let pixels = reopened(&run(bytes, AvatarFormat::Png).await.unwrap());
        let Rgb(channels) = *pixels.get_pixel(128, 128);
        assert!(
            channels.iter().all(|channel| channel.abs_diff(157) <= 2),
            "{channels:?}"
        );
    }

    #[tokio::test]
    async fn other_formats_and_mismatched_types_are_unsupported() {
        let jpeg_bytes = jpeg(&stripes(32, 32, &[RED]), &[], &[]);
        let refused: [(&[u8], AvatarFormat); 10] = [
            (b"GIF89a\x10\x00\x10\x00\x80\x00\x00", AvatarFormat::Png),
            (
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
                AvatarFormat::Png,
            ),
            (
                b"\x00\x00\x00\x18ftypheic\x00\x00\x00\x00mif1heic",
                AvatarFormat::Jpeg,
            ),
            (b"II*\x00\x08\x00\x00\x00", AvatarFormat::Jpeg),
            (b"BM\x3a\x00\x00\x00\x00\x00", AvatarFormat::Png),
            (b"\x00\x00\x01\x00\x01\x00\x10\x10", AvatarFormat::Png),
            (b"RIFF\x24\x00\x00\x00AVI LIST", AvatarFormat::WebP),
            (b"RIFF\x24\x00\x00\x00WAVEfmt ", AvatarFormat::WebP),
            (b"", AvatarFormat::Png),
            (&jpeg_bytes, AvatarFormat::Png),
        ];
        for (bytes, declared) in refused {
            let error = run(bytes.to_vec(), declared).await.unwrap_err();
            assert_eq!(error, AvatarError::UnsupportedFormat, "{bytes:?}");
        }
        assert_eq!(
            AvatarFormat::from_content_type(" image/PNG ; charset=binary"),
            Ok(AvatarFormat::Png)
        );
        assert_eq!(
            AvatarFormat::from_content_type("image/gif"),
            Err(AvatarError::UnsupportedFormat)
        );
    }

    #[tokio::test]
    async fn a_truncated_png_or_jpeg_is_invalid() {
        let image = stripes(256, 256, &[RED, GREEN, BLUE]);
        let thumbnail_markers = b"\xff\xd8\xff\xda\x00\x02\xff\xd9";
        let mut truncated = [
            (png(32, 32), AvatarFormat::Png),
            (jpeg(&image, &[], &[]), AvatarFormat::Jpeg),
            (jpeg(&image, thumbnail_markers, &[]), AvatarFormat::Jpeg),
        ];
        for (bytes, _) in &mut truncated {
            bytes.truncate(bytes.len() / 2);
        }
        assert!(contains(&truncated[1].0, &[0xFF, 0xDA]));
        for (bytes, declared) in truncated {
            let error = run(bytes, declared).await.unwrap_err();
            assert_eq!(error, AvatarError::Invalid, "{declared:?}");
        }
    }

    #[tokio::test]
    async fn oversized_headers_are_refused_before_any_pixel_is_decoded() {
        let bomb = png_header(20_000, 20_000, 8, 2);
        assert!(bomb.len() < 512);
        let started = Instant::now();
        let error = run(bomb, AvatarFormat::Png).await.unwrap_err();
        assert_eq!(error, AvatarError::DimensionsOutOfRange);
        assert!(started.elapsed() < PATIENCE);
        for header in [
            png_header(MAX_SIDE, MAX_SIDE, 8, 2),
            png_header(3000, 3000, 16, 6),
        ] {
            let error = run(header, AvatarFormat::Png).await.unwrap_err();
            assert_eq!(error, AvatarError::DimensionsOutOfRange);
        }
    }

    #[tokio::test]
    async fn each_side_must_be_from_16_to_4096_pixels() {
        for (width, height) in [(15, 15), (4097, 16)] {
            let error = run(png(width, height), AvatarFormat::Png)
                .await
                .unwrap_err();
            assert_eq!(error, AvatarError::DimensionsOutOfRange, "{width}x{height}");
        }
        for (width, height) in [(16, 16), (4096, 16)] {
            reopened(&run(png(width, height), AvatarFormat::Png).await.unwrap());
        }
    }

    #[tokio::test]
    async fn the_output_carries_no_metadata() {
        let tagged = jpeg(&stripes(32, 32, &[RED]), &exif(6), b"ICC payload");
        let input = [&tagged[..2], b"\xff\xfe\x00\x08hidden", &tagged[2..]].concat();
        assert!(contains(&input, b"Exif") && contains(&input, b"ICC_PROFILE"));
        let normalized = run(input, AvatarFormat::Jpeg).await.unwrap();
        let found = markers(normalized.jpeg());
        assert!(found.contains(&0xC0), "{found:02x?}");
        assert!(
            found
                .iter()
                .all(|marker| !(0xE1..=0xEF).contains(marker) && ![0xFE, 0xC2].contains(marker)),
            "{found:02x?}"
        );
        for needle in [b"Exif".as_slice(), b"ICC_PROFILE", b"hidden"] {
            assert!(!contains(normalized.jpeg(), needle));
        }
    }

    #[tokio::test]
    async fn trailing_data_after_a_jpeg_is_dropped() {
        let mut input = jpeg(&stripes(32, 32, &[BLUE]), &[], &[]);
        input.extend_from_slice(b"PK\x03\x04<script>alert(1)</script>");
        let normalized = run(input, AvatarFormat::Jpeg).await.unwrap();
        markers(normalized.jpeg());
        assert!(!contains(normalized.jpeg(), b"<script>"));
        assert_close(&reopened(&normalized), 128, 128, BLUE);
    }

    #[tokio::test]
    async fn input_over_two_mebibytes_is_too_large() {
        let mut bytes = vec![0; MAX_INPUT_BYTES + 1];
        bytes[..PNG_MAGIC.len()].copy_from_slice(PNG_MAGIC);
        assert_eq!(
            run(bytes.clone(), AvatarFormat::Png).await.unwrap_err(),
            AvatarError::TooLarge
        );
        bytes.pop();
        assert_eq!(
            run(bytes, AvatarFormat::Png).await.unwrap_err(),
            AvatarError::Invalid
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn six_concurrent_calls_all_finish() {
        let bytes = png(48, 40);
        let single = pool(1);
        let mut calls = JoinSet::new();
        for _ in 0..6 {
            let call = normalize_with(bytes.clone(), AvatarFormat::Png, single, PATIENCE, PATIENCE);
            calls.spawn(call);
        }
        let finished = tokio::time::timeout(Duration::from_secs(60), calls.join_all())
            .await
            .unwrap();
        assert_eq!(finished.len(), 6);
        assert!(finished.iter().all(Result::is_ok), "{finished:?}");
    }

    #[tokio::test]
    async fn a_full_pool_reports_busy_after_the_queue_wait() {
        static NONE: Semaphore = Semaphore::const_new(0);
        let waiting = normalize_with(
            png(32, 32),
            AvatarFormat::Png,
            &NONE,
            Duration::from_millis(50),
            Duration::from_secs(3600),
        );
        let error = tokio::time::timeout(Duration::from_secs(30), waiting)
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error, AvatarError::Busy);
    }

    #[tokio::test]
    async fn the_deadline_starts_once_a_slot_is_free() {
        static ONE: Semaphore = Semaphore::const_new(1);
        let held = ONE.acquire().await.unwrap();
        let release = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(3000)).await;
            drop(held);
        });
        normalize_with(
            png(32, 32),
            AvatarFormat::Png,
            &ONE,
            Duration::from_secs(5),
            Duration::from_millis(2500),
        )
        .await
        .unwrap();
        release.await.unwrap();
    }

    #[tokio::test]
    async fn a_timed_out_job_keeps_its_slot_until_the_work_ends() {
        static ONE: Semaphore = Semaphore::const_new(1);
        let small = png(32, 32);
        let mut large = Vec::new();
        PngEncoder::new_with_quality(&mut large, CompressionType::Fast, PngFilter::Paeth)
            .write_image(
                stripes(4096, 3906, &[GREEN]).as_raw(),
                4096,
                3906,
                ExtendedColorType::Rgb8,
            )
            .unwrap();
        let error = normalize_with(
            large,
            AvatarFormat::Png,
            &ONE,
            PATIENCE,
            Duration::from_millis(1),
        )
        .await
        .unwrap_err();
        assert_eq!(error, AvatarError::Timeout);
        assert_eq!(ONE.available_permits(), 0);
        let error = normalize_with(
            small.clone(),
            AvatarFormat::Png,
            &ONE,
            Duration::ZERO,
            PATIENCE,
        )
        .await
        .unwrap_err();
        assert_eq!(error, AvatarError::Busy);
        let waited = Instant::now();
        while ONE.available_permits() == 0 {
            assert!(waited.elapsed() < Duration::from_secs(30));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        normalize_with(small, AvatarFormat::Png, &ONE, PATIENCE, PATIENCE)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn the_shared_entry_point_normalises_an_image() {
        let normalized = normalize(png(32, 32), AvatarFormat::Png).await.unwrap();
        assert_close(&reopened(&normalized), 128, 128, GREEN);
    }

    fn framed(width: u32, height: u32, left: u32, top: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            if (left + 3..left + 29).contains(&x) && (top + 3..top + 29).contains(&y) {
                Rgba([20, 20, 220, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        })
    }

    #[tokio::test]
    async fn transparent_edges_of_a_cropped_square_end_white() {
        for (width, height, left, top) in [(96, 32, 32, 0), (32, 96, 0, 32)] {
            let image = DynamicImage::ImageRgba8(framed(width, height, left, top));
            let bytes = encoded(image, ImageFormat::Png);
            let pixels = reopened(&run(bytes, AvatarFormat::Png).await.unwrap());
            let edges = [
                (2, 128),
                (253, 128),
                (128, 2),
                (128, 253),
                (2, 2),
                (253, 253),
            ];
            for (x, y) in edges {
                assert_near(&pixels, x, y, WHITE, 12);
            }
            assert_near(&pixels, 128, 128, BLUE, 12);
        }
    }

    #[tokio::test]
    async fn other_colour_types_are_flattened_onto_white() {
        let grey = ImageBuffer::from_fn(32, 32, |x, _| {
            image::LumaA([if x < 16 { 60 } else { 0 }, if x < 16 { 255 } else { 0 }])
        });
        let wide = ImageBuffer::from_fn(48, 48, |x, _| match x {
            0..16 => Rgba([0_u16, 0, 0, 0]),
            16..32 => Rgba([0, 0, 0, 32768]),
            _ => Rgba([5140, 5140, 56540, 65535]),
        });
        let bytes = encoded(DynamicImage::ImageLumaA8(grey), ImageFormat::Png);
        let pixels = reopened(&run(bytes, AvatarFormat::Png).await.unwrap());
        assert_near(&pixels, 64, 128, Rgb([60, 60, 60]), 12);
        assert_near(&pixels, 192, 128, WHITE, 12);
        let bytes = encoded(DynamicImage::ImageRgba16(wide), ImageFormat::Png);
        let pixels = reopened(&run(bytes, AvatarFormat::Png).await.unwrap());
        assert_near(&pixels, 42, 128, WHITE, 12);
        assert_near(&pixels, 128, 128, Rgb([127, 127, 127]), 12);
        assert_near(&pixels, 213, 128, BLUE, 12);
    }

    fn restart_scan(entropy: &[u8], tail: &[u8]) -> Vec<u8> {
        let head = [
            0xFF, 0xD8, 0xFF, 0xDD, 0x00, 0x04, 0x00, 0x02, 0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01,
            0x00, 0x00, 0x3F, 0x00,
        ];
        [head.as_slice(), entropy, tail].concat()
    }

    #[test]
    fn restart_markers_and_stuffed_zeros_carry_no_length() {
        let entropy = [0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56, 0xFF, 0xD1, 0x78];
        assert!(jpeg_is_complete(&restart_scan(&entropy, &[0xFF, 0xD9])));
        assert!(!jpeg_is_complete(&restart_scan(&entropy, &[])));
        assert!(!jpeg_is_complete(&[0xFF, 0xD8, 0xFF, 0xD9]));
    }

    #[test]
    fn bytes_around_the_end_of_image_marker_do_not_matter() {
        let entropy = [0x12, 0xFF, 0xD0, 0x34];
        let garbage = [0xFF, 0xD9, b'P', b'K', 0xFF, 0xE0, 0x00];
        assert!(jpeg_is_complete(&restart_scan(&entropy, &garbage)));
        let filled = [0xFF, 0xFF, 0xFF, 0xD9];
        assert!(jpeg_is_complete(&restart_scan(&entropy, &filled)));
    }

    #[test]
    fn a_segment_length_below_two_is_rejected() {
        for length in [0, 1] {
            let bytes = [
                0xFF, 0xD8, 0xFF, 0xDD, 0x00, length, 0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9,
            ];
            assert!(!jpeg_is_complete(&bytes), "{length}");
        }
        let empty = [
            0xFF, 0xD8, 0xFF, 0xDD, 0x00, 0x02, 0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9,
        ];
        assert!(jpeg_is_complete(&empty));
    }
}
