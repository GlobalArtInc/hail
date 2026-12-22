use std::fmt;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use crate::avatar::MAX_IMAGE_BYTES;
use crate::avatar::check::{self, TOKEN_CHARS};

pub(crate) const MAX_ETAG_BYTES: usize = 128;
pub(crate) const MAX_AGE_SECS: u64 = 31_536_000;
const MAGIC: &[u8; 8] = b"HAILAVT1";
const DIGEST_BYTES: usize = 32;
pub(crate) const HEADER_BYTES: usize = MAGIC.len() + DIGEST_BYTES;
pub(crate) const MAX_FILE_BYTES: usize = HEADER_BYTES
    + TOKEN_CHARS
    + 1
    + MAX_ETAG_BYTES
    + 8
    + 8
    + 1
    + 4
    + MAX_IMAGE_BYTES
    + DIGEST_BYTES;
const ABSENT: u8 = 0;
const IMAGE: u8 = 1;
const JPEG_START: [u8; 3] = [0xFF, 0xD8, 0xFF];

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Body {
    Absent,
    Image(Arc<[u8]>),
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) token: String,
    pub(crate) etag: Option<String>,
    pub(crate) stored_at_ms: u64,
    pub(crate) max_age_secs: u64,
    pub(crate) body: Body,
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("image", &matches!(self.body, Body::Image(_)))
            .field("max_age_secs", &self.max_age_secs)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Corrupt;

pub(crate) fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.len() <= MAX_IMAGE_BYTES && bytes.starts_with(&JPEG_START)
}

pub(crate) fn usable_etag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= MAX_ETAG_BYTES
        && tag.bytes().all(|byte| (0x21..=0x7E).contains(&byte))
}

pub(crate) fn belongs_to(header: &[u8], origin: &[u8; 32]) -> bool {
    header.len() >= HEADER_BYTES
        && header[..MAGIC.len()] == MAGIC[..]
        && header[MAGIC.len()..HEADER_BYTES] == origin[..]
}

impl Entry {
    pub(crate) fn fresh(&self, now_ms: u64) -> bool {
        now_ms >= self.stored_at_ms
            && now_ms - self.stored_at_ms < self.max_age_secs.saturating_mul(1000)
    }

    pub(crate) fn found(&self) -> Option<Arc<[u8]>> {
        match &self.body {
            Body::Image(bytes) => Some(Arc::clone(bytes)),
            Body::Absent => None,
        }
    }

    pub(crate) fn encode(&self, origin: &[u8; 32]) -> Vec<u8> {
        let image: &[u8] = match &self.body {
            Body::Image(bytes) => bytes,
            Body::Absent => &[],
        };
        let etag = self.etag.as_deref().unwrap_or_default().as_bytes();
        let mut out = Vec::with_capacity(HEADER_BYTES + 64 + image.len() + DIGEST_BYTES);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(origin);
        out.extend_from_slice(self.token.as_bytes());
        out.push(u8::try_from(etag.len()).unwrap_or(0));
        out.extend_from_slice(etag);
        out.extend_from_slice(&self.stored_at_ms.to_le_bytes());
        out.extend_from_slice(&self.max_age_secs.to_le_bytes());
        out.push(match self.body {
            Body::Image(_) => IMAGE,
            Body::Absent => ABSENT,
        });
        out.extend_from_slice(&u32::try_from(image.len()).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(image);
        let digest = Sha256::digest(&out);
        out.extend_from_slice(&digest);
        out
    }

    pub(crate) fn decode(bytes: &[u8], origin: &[u8; 32]) -> Result<Entry, Corrupt> {
        if bytes.len() < HEADER_BYTES + DIGEST_BYTES || bytes.len() > MAX_FILE_BYTES {
            return Err(Corrupt);
        }
        let (content, digest) = bytes.split_at(bytes.len() - DIGEST_BYTES);
        if Sha256::digest(content)[..] != digest[..] || !belongs_to(content, origin) {
            return Err(Corrupt);
        }
        let mut reader = Reader {
            rest: &content[HEADER_BYTES..],
        };
        let token = text(reader.take(TOKEN_CHARS)?)?;
        if !check::is_token(token) {
            return Err(Corrupt);
        }
        let etag_len = usize::from(reader.byte()?);
        let etag = match etag_len {
            0 => None,
            len if len <= MAX_ETAG_BYTES => {
                let tag = text(reader.take(len)?)?;
                if !usable_etag(tag) {
                    return Err(Corrupt);
                }
                Some(tag.to_owned())
            }
            _ => return Err(Corrupt),
        };
        let stored_at_ms = reader.number()?;
        let max_age_secs = reader.number()?;
        if max_age_secs > MAX_AGE_SECS {
            return Err(Corrupt);
        }
        let kind = reader.byte()?;
        let body_len = usize::try_from(reader.length()?).map_err(|_| Corrupt)?;
        let body = match kind {
            ABSENT if body_len == 0 => Body::Absent,
            IMAGE if body_len > 0 => {
                let image = reader.take(body_len)?;
                if !is_jpeg(image) {
                    return Err(Corrupt);
                }
                Body::Image(Arc::from(image))
            }
            _ => return Err(Corrupt),
        };
        if !reader.rest.is_empty() {
            return Err(Corrupt);
        }
        Ok(Entry {
            token: token.to_owned(),
            etag,
            stored_at_ms,
            max_age_secs,
            body,
        })
    }
}

fn text(bytes: &[u8]) -> Result<&str, Corrupt> {
    std::str::from_utf8(bytes).map_err(|_| Corrupt)
}

struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], Corrupt> {
        if self.rest.len() < count {
            return Err(Corrupt);
        }
        let (head, tail) = self.rest.split_at(count);
        self.rest = tail;
        Ok(head)
    }

    fn byte(&mut self) -> Result<u8, Corrupt> {
        Ok(self.take(1)?[0])
    }

    fn length(&mut self) -> Result<u32, Corrupt> {
        let bytes: [u8; 4] = self.take(4)?.try_into().map_err(|_| Corrupt)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn number(&mut self) -> Result<u64, Corrupt> {
        let bytes: [u8; 8] = self.take(8)?.try_into().map_err(|_| Corrupt)?;
        Ok(u64::from_le_bytes(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin() -> [u8; 32] {
        check::origin_key("https://hail.example.org")
    }

    fn image() -> Entry {
        Entry {
            token: "h0123456789abcdef".to_owned(),
            etag: Some("\"h0123456789abcdef\"".to_owned()),
            stored_at_ms: 1_000,
            max_age_secs: 60,
            body: Body::Image(Arc::from(&[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3][..])),
        }
    }

    #[test]
    fn an_entry_survives_the_disk_format_and_is_bound_to_its_origin() {
        let absent = Entry {
            etag: None,
            body: Body::Absent,
            ..image()
        };
        for entry in [image(), absent] {
            let bytes = entry.encode(&origin());
            assert!(bytes.len() <= MAX_FILE_BYTES);
            assert_eq!(Entry::decode(&bytes, &origin()), Ok(entry));
            let other = check::origin_key("https://other.example.org");
            assert_eq!(Entry::decode(&bytes, &other), Err(Corrupt));
        }
    }

    #[test]
    fn a_truncated_flipped_or_extended_file_is_corrupt() {
        let bytes = image().encode(&origin());
        for cut in [0, 1, HEADER_BYTES, bytes.len() / 2, bytes.len() - 1] {
            assert_eq!(
                Entry::decode(&bytes[..cut], &origin()),
                Err(Corrupt),
                "{cut}"
            );
        }
        for at in [
            0,
            HEADER_BYTES,
            HEADER_BYTES + 3,
            bytes.len() - 40,
            bytes.len() - 1,
        ] {
            let mut flipped = bytes.clone();
            flipped[at] ^= 0x01;
            assert_eq!(Entry::decode(&flipped, &origin()), Err(Corrupt), "{at}");
        }
        let mut longer = bytes;
        longer.push(0);
        assert_eq!(Entry::decode(&longer, &origin()), Err(Corrupt));
    }

    #[test]
    fn freshness_ends_at_max_age_and_when_the_clock_goes_back() {
        let entry = image();
        assert!(entry.fresh(1_000));
        assert!(entry.fresh(60_999));
        assert!(!entry.fresh(61_000));
        assert!(!entry.fresh(999));
    }

    #[test]
    fn only_jpeg_bytes_within_the_limit_and_plain_tags_are_kept() {
        assert!(is_jpeg(&[0xFF, 0xD8, 0xFF, 0xDB]));
        assert!(!is_jpeg(b"\x89PNG\r\n"));
        assert!(!is_jpeg(&[]));
        let mut large = vec![0xFF, 0xD8, 0xFF];
        large.resize(MAX_IMAGE_BYTES + 1, 0);
        assert!(!is_jpeg(&large));
        large.truncate(MAX_IMAGE_BYTES);
        assert!(is_jpeg(&large));
        assert!(usable_etag("\"h0123456789abcdef\""));
        assert!(usable_etag(&"a".repeat(MAX_ETAG_BYTES)));
        for bad in ["", "a b", "a\u{7f}", "é", &"a".repeat(MAX_ETAG_BYTES + 1)] {
            assert!(!usable_etag(bad), "{bad:?}");
        }
    }
}
