use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::avatar::check;
use crate::avatar::entry::{self, Entry, HEADER_BYTES, MAX_FILE_BYTES};

pub const DIR_NAME: &str = "avatars";
pub const BLOCK_BYTES: u64 = 4096;

struct Meta {
    charged: u64,
    used: u64,
}

#[derive(Default)]
struct Index {
    scanned: Option<[u8; 32]>,
    files: HashMap<String, Meta>,
    charged: u64,
    tick: u64,
    wiped: u64,
}

impl Index {
    fn next_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    fn forget_all(&mut self) {
        self.files.clear();
        self.charged = 0;
        self.scanned = None;
    }
}

enum Place {
    Missing,
    Directory,
    Refused,
}

pub(crate) struct Disk {
    dir: PathBuf,
    budget: u64,
    asked: AtomicU64,
    index: Mutex<Index>,
}

pub(crate) fn charge(len: u64) -> u64 {
    len.div_ceil(BLOCK_BYTES).max(1) * BLOCK_BYTES
}

fn max_file_len() -> u64 {
    u64::try_from(MAX_FILE_BYTES).unwrap_or(u64::MAX)
}

fn place(dir: &Path) -> Place {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() => Place::Directory,
        Ok(_) => {
            tracing::warn!(
                "the avatar cache path is not a plain directory; pictures stay in memory"
            );
            Place::Refused
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Place::Missing,
        Err(error) => {
            tracing::warn!(kind = ?error.kind(), "the avatar cache directory cannot be inspected");
            Place::Refused
        }
    }
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    if !matches!(place(dir), Place::Directory) {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn open_plain(path: &Path, write: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(!write).write(write);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(not(unix))]
    {
        if fs::symlink_metadata(path)?.file_type().is_symlink() {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    Ok(file)
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.flush()
}

fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    let file = open_plain(path, false)?;
    let limit = max_file_len();
    if file.metadata()?.len() > limit {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    Ok(bytes)
}

fn header_matches(path: &Path, origin: &[u8; 32]) -> bool {
    let mut header = [0u8; HEADER_BYTES];
    open_plain(path, false)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && entry::belongs_to(&header, origin)
}

fn touch(path: &Path) {
    let touched = open_plain(path, true).and_then(|file| file.set_modified(SystemTime::now()));
    if let Err(error) = touched {
        tracing::debug!(kind = ?error.kind(), "the use of a cached avatar could not be recorded");
    }
}

fn remove(path: &Path) -> bool {
    match fs::remove_file(path) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => true,
        Err(error) => {
            tracing::warn!(kind = ?error.kind(), "an avatar cache file could not be removed");
            false
        }
    }
}

fn suffix() -> io::Result<String> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::other("no randomness for a file name"))?;
    Ok(check::hex(&bytes))
}

impl Disk {
    pub(crate) fn new(cache_dir: &Path, budget: u64) -> Disk {
        Disk {
            dir: cache_dir.join(DIR_NAME),
            budget,
            asked: AtomicU64::new(0),
            index: Mutex::new(Index::default()),
        }
    }

    fn index(&self) -> MutexGuard<'_, Index> {
        self.index.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn pending(&self, index: &Index) -> bool {
        self.asked.load(Ordering::SeqCst) > index.wiped
    }

    fn prepare(&self, index: &mut Index, origin: &[u8; 32]) -> bool {
        let present = match place(&self.dir) {
            Place::Directory => true,
            Place::Missing => false,
            Place::Refused => {
                index.forget_all();
                return false;
            }
        };
        if self.pending(index) && !self.clear(index) {
            tracing::warn!(
                "the avatar cache still holds pictures of an ended session; pictures stay in memory"
            );
            return false;
        }
        if present && index.scanned == Some(*origin) {
            return true;
        }
        index.forget_all();
        if let Err(error) = create_private_dir(&self.dir) {
            tracing::warn!(kind = ?error.kind(), "the avatar cache directory cannot be created");
            return false;
        }
        let listed = match fs::read_dir(&self.dir) {
            Ok(listed) => listed,
            Err(error) => {
                tracing::warn!(kind = ?error.kind(), "the avatar cache directory cannot be listed");
                return false;
            }
        };
        let mut kept = Vec::new();
        for item in listed {
            let item = match item {
                Ok(item) => item,
                Err(error) => {
                    tracing::warn!(kind = ?error.kind(), "the avatar cache directory cannot be listed");
                    return false;
                }
            };
            let path = item.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(error) => {
                    tracing::debug!(kind = ?error.kind(), "an avatar cache file vanished");
                    continue;
                }
            };
            if meta.is_dir() {
                tracing::warn!("the avatar cache holds a directory, which is left alone");
                continue;
            }
            let name = item.file_name().into_string().ok();
            let usable = meta.is_file()
                && meta.len() <= max_file_len()
                && name.as_deref().is_some_and(check::is_file_name)
                && header_matches(&path, origin);
            match name {
                Some(name) if usable => {
                    kept.push((name, meta.len(), meta.modified().unwrap_or(UNIX_EPOCH)));
                }
                _ => {
                    remove(&path);
                }
            }
        }
        kept.sort_by_key(|(_, _, modified)| *modified);
        for (name, len, _) in kept {
            let used = index.next_tick();
            let charged = charge(len);
            index.charged += charged;
            index.files.insert(name, Meta { charged, used });
        }
        index.scanned = Some(*origin);
        self.evict(index, None);
        true
    }

    fn forget(&self, index: &mut Index, name: &str) {
        if remove(&self.dir.join(name))
            && let Some(meta) = index.files.remove(name)
        {
            index.charged = index.charged.saturating_sub(meta.charged);
        }
    }

    fn evict(&self, index: &mut Index, keep: Option<&str>) {
        while index.charged > self.budget {
            let oldest = index
                .files
                .iter()
                .filter(|(name, _)| Some(name.as_str()) != keep)
                .min_by_key(|(_, meta)| meta.used)
                .map(|(name, _)| name.clone());
            let Some(oldest) = oldest else {
                return;
            };
            let before = index.charged;
            self.forget(index, &oldest);
            if index.charged == before {
                return;
            }
        }
    }

    pub(crate) fn read(&self, origin: &[u8; 32], name: &str) -> Option<Entry> {
        let mut index = self.index();
        if !self.prepare(&mut index, origin) || !index.files.contains_key(name) {
            return None;
        }
        let path = self.dir.join(name);
        let decoded = read_bounded(&path).map(|bytes| Entry::decode(&bytes, origin));
        match decoded {
            Ok(Ok(entry)) => {
                touch(&path);
                let used = index.next_tick();
                if let Some(meta) = index.files.get_mut(name) {
                    meta.used = used;
                }
                Some(entry)
            }
            Ok(Err(entry::Corrupt)) => {
                tracing::info!("a corrupt avatar cache file was removed");
                self.forget(&mut index, name);
                None
            }
            Err(error) => {
                tracing::info!(kind = ?error.kind(), "an avatar cache file could not be read and was removed");
                self.forget(&mut index, name);
                None
            }
        }
    }

    pub(crate) fn write(
        &self,
        origin: &[u8; 32],
        name: &str,
        entry: &Entry,
        current: impl Fn() -> bool,
    ) {
        let mut index = self.index();
        if !current() || !self.prepare(&mut index, origin) {
            return;
        }
        let bytes = entry.encode(origin);
        if let Err(error) = self.replace(name, &bytes) {
            tracing::warn!(kind = ?error.kind(), "an avatar could not be cached on disk");
            return;
        }
        let charged = charge(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        let used = index.next_tick();
        if let Some(old) = index.files.insert(name.to_owned(), Meta { charged, used }) {
            index.charged = index.charged.saturating_sub(old.charged);
        }
        index.charged += charged;
        self.evict(&mut index, Some(name));
    }

    fn replace(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let temp = self.dir.join(format!("{name}.{}.tmp", suffix()?));
        let written = write_new(&temp, bytes).and_then(|()| fs::rename(&temp, self.dir.join(name)));
        if written.is_err() {
            remove(&temp);
        }
        written
    }

    pub(crate) fn ask_wipe(&self) {
        self.asked.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn wipe(&self) -> bool {
        let mut index = self.index();
        !self.pending(&index) || self.clear(&mut index)
    }

    fn clear(&self, index: &mut Index) -> bool {
        let asked = self.asked.load(Ordering::SeqCst);
        index.forget_all();
        let complete = match place(&self.dir) {
            Place::Missing => true,
            Place::Refused => false,
            Place::Directory => self.remove_all(),
        };
        if complete {
            index.wiped = index.wiped.max(asked);
        }
        complete
    }

    fn remove_all(&self) -> bool {
        let listed = match fs::read_dir(&self.dir) {
            Ok(listed) => listed,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return true,
            Err(error) => {
                tracing::warn!(kind = ?error.kind(), "the avatar cache directory cannot be listed");
                return false;
            }
        };
        let mut complete = true;
        for item in listed {
            let path = match item {
                Ok(item) => item.path(),
                Err(error) => {
                    tracing::warn!(kind = ?error.kind(), "the avatar cache directory cannot be listed");
                    complete = false;
                    continue;
                }
            };
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_dir() => {
                    tracing::warn!("the avatar cache holds a directory, which is left alone");
                }
                Ok(_) => complete &= remove(&path),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    tracing::warn!(kind = ?error.kind(), "an avatar cache file cannot be inspected");
                    complete = false;
                }
            }
        }
        complete
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::avatar::entry::Body;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Scratch {
            let path = std::env::temp_dir().join(format!(
                "hail-avatar-disk-{}-{}",
                std::process::id(),
                suffix().unwrap()
            ));
            fs::create_dir_all(&path).unwrap();
            Scratch(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn entry() -> Entry {
        Entry {
            token: "h0123456789abcdef".to_owned(),
            etag: None,
            stored_at_ms: 0,
            max_age_secs: 60,
            body: Body::Image(Arc::from(&[0xFF, 0xD8, 0xFF, 0xE0][..])),
        }
    }

    #[test]
    fn a_write_that_is_no_longer_current_once_the_index_is_held_leaves_no_file() {
        let scratch = Scratch::new();
        let disk = Disk::new(&scratch.0, 1 << 20);
        let origin = check::origin_key("https://hail.example.org");
        let name = check::file_name(
            "https://hail.example.org",
            "0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e",
        );
        disk.write(&origin, &name, &entry(), || false);
        let written = fs::read_dir(scratch.0.join(DIR_NAME)).map_or(0, Iterator::count);
        assert_eq!(written, 0);
        disk.write(&origin, &name, &entry(), || true);
        assert_eq!(disk.read(&origin, &name), Some(entry()));
    }

    #[test]
    fn a_file_is_charged_by_whole_blocks() {
        assert_eq!(charge(0), BLOCK_BYTES);
        assert_eq!(charge(1), BLOCK_BYTES);
        assert_eq!(charge(BLOCK_BYTES), BLOCK_BYTES);
        assert_eq!(charge(BLOCK_BYTES + 1), 2 * BLOCK_BYTES);
    }
}
