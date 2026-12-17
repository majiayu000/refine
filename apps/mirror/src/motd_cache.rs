//! Shell-start cache for `mirror motd`.
//!
//! The motd runs at every shell start, but rendering it walks the score
//! history, about two seconds of CPU, while its inputs change a few times a
//! day at most. So a shell prints the last rendered text at once.
//!
//! The cached text records a fingerprint of the files in the mirror directory
//! (scores, advice, config, weekly report, tips) taken before it was rendered.
//! When any of them has changed since, the cache counts as missing and the
//! shell renders in the foreground: the motd never shows advice that a newer
//! score has withdrawn. Inputs outside that directory (the experiment card in
//! the database, the date) are covered by [`CACHE_TTL`]: past it the shell
//! still prints the cached text, then starts a detached `mirror motd
//! --refresh`. A refresh holds the cache's lock, so shells opened together
//! start one render, not one each, and every write replaces the cache through
//! a temp file of its own, so no reader or other writer sees half a file.

use anyhow::{Context, Result};
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

/// How long a rendered motd is shown before a shell start renders a new one.
pub const CACHE_TTL: Duration = Duration::from_secs(30 * 60);

/// Prefix of the cache, lock and temp file names, which the input fingerprint
/// leaves out.
const FILE_PREFIX: &str = "motd-";
const HEADER: &str = "mirror-motd-inputs ";

pub struct MotdCache {
    dir: PathBuf,
    path: PathBuf,
    lock: PathBuf,
}

impl MotdCache {
    /// One cache per display language and database, in `dir`.
    pub fn new(dir: &Path, lang: &str, db_path: &Path) -> Self {
        let key = fnv1a(db_path.as_os_str().as_encoded_bytes());
        let stem = format!("{FILE_PREFIX}{lang}-{key:016x}");
        Self {
            dir: dir.to_path_buf(),
            path: dir.join(format!("{stem}.cache")),
            lock: dir.join(format!("{stem}.lock")),
        }
    }

    /// Fingerprint of the motd's inputs in the mirror directory: name, size
    /// and modification time of every file but this cache's own.
    pub fn inputs(&self) -> u64 {
        let mut files: Vec<(String, u64, u128)> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with(FILE_PREFIX) {
                    return None;
                }
                let meta = entry.metadata().ok()?;
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
                    .map_or(0, |since| since.as_nanos());
                Some((name, meta.len(), modified))
            })
            .collect();
        files.sort();
        fnv1a(format!("{files:?}").as_bytes())
    }

    /// The cached text and whether it is still fresh at `now`; `None` when
    /// nothing is cached or the inputs changed after it was rendered.
    pub fn read(&self, now: SystemTime) -> Option<(String, bool)> {
        let stored = std::fs::read_to_string(&self.path).ok()?;
        let (header, text) = stored.split_once('\n')?;
        let inputs = u64::from_str_radix(header.strip_prefix(HEADER)?, 16).ok()?;
        if inputs != self.inputs() || text.trim().is_empty() {
            return None;
        }
        let modified = std::fs::metadata(&self.path)
            .and_then(|meta| meta.modified())
            .ok()?;
        // A modification time ahead of `now` (clock change) counts as fresh.
        let fresh = now
            .duration_since(modified)
            .map_or(true, |age| age < CACHE_TTL);
        Some((text.to_string(), fresh))
    }

    /// Replaces the cached text, rendered from `inputs` (taken with
    /// [`Self::inputs`] before rendering); blank text leaves the cache as it was.
    pub fn write(&self, text: &str, inputs: u64) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("create motd cache dir {}", dir.display()))?;
        }
        let tmp = self
            .path
            .with_extension(format!("cache.{}", std::process::id()));
        let stored = format!("{HEADER}{inputs:016x}\n{text}");
        let replaced =
            std::fs::write(&tmp, stored).and_then(|()| std::fs::rename(&tmp, &self.path));
        if replaced.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        replaced.with_context(|| format!("write motd cache {}", self.path.display()))
    }

    /// The refresh lock, or `None` when another refresh holds it. The lock is
    /// released when the returned file is dropped or the process exits.
    pub fn try_lock(&self) -> Result<Option<File>> {
        if let Some(dir) = self.lock.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("create motd cache dir {}", dir.display()))?;
        }
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&self.lock)
            .with_context(|| format!("open motd lock {}", self.lock.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => {
                Err(e).with_context(|| format!("lock {}", self.lock.display()))
            }
        }
    }
}

/// The shell-start path: prints the cached motd and returns `true`, starting a
/// background refresh first when it is stale. `false` when nothing is cached
/// yet, so the caller renders in the foreground.
pub fn print_cached(cache: &MotdCache, now: SystemTime, refresh: impl FnOnce()) -> bool {
    let Some((text, fresh)) = cache.read(now) else {
        return false;
    };
    if !fresh {
        refresh();
    }
    print!("{text}");
    true
}

/// Starts `mirror [--db <db>] --lang <lang> motd --refresh` detached from the
/// shell: own process group, no terminal streams, not waited for.
pub fn spawn_refresh(db: Option<&str>, lang: &str) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut command = Command::new(exe);
    if let Some(db) = db {
        command.arg("--db").arg(db);
    }
    command
        .arg("--lang")
        .arg(lang)
        .args(["motd", "--refresh"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    // The refresh outlives this process by design; init reaps it.
    #[allow(clippy::zombie_processes)]
    let _ = command.spawn();
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache_in(dir: &Path) -> MotdCache {
        MotdCache::new(dir, "zh", Path::new("/data/refine.db"))
    }

    #[test]
    fn fresh_then_stale_after_ttl() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = cache_in(dir.path());
        assert!(cache.read(SystemTime::now()).is_none());

        cache.write("🪞 line\n", cache.inputs())?;
        let (text, fresh) = cache.read(SystemTime::now()).unwrap();
        assert_eq!(text, "🪞 line\n");
        assert!(fresh);

        let later = SystemTime::now() + CACHE_TTL + Duration::from_secs(1);
        assert!(!cache.read(later).unwrap().1);
        Ok(())
    }

    #[test]
    fn blank_render_keeps_the_previous_text() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = cache_in(dir.path());
        cache.write("kept\n", cache.inputs())?;
        cache.write("  \n", cache.inputs())?;
        assert_eq!(cache.read(SystemTime::now()).unwrap().0, "kept\n");
        Ok(())
    }

    #[test]
    fn write_leaves_no_temp_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = cache_in(dir.path());
        cache.write("a\n", cache.inputs())?;
        cache.write("b\n", cache.inputs())?;
        let names: Vec<_> = std::fs::read_dir(dir.path())?
            .map(|entry| entry.map(|e| e.file_name()))
            .collect::<std::io::Result<_>>()?;
        assert_eq!(names.len(), 1, "{names:?}");
        Ok(())
    }

    #[test]
    fn second_refresh_is_turned_away_while_one_holds_the_lock() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = cache_in(dir.path());
        let held = cache.try_lock()?;
        assert!(held.is_some());
        assert!(cache.try_lock()?.is_none());
        drop(held);
        assert!(cache.try_lock()?.is_some());
        Ok(())
    }

    #[test]
    fn print_cached_refreshes_only_when_stale() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = cache_in(dir.path());
        let mut started = 0;
        assert!(!print_cached(&cache, SystemTime::now(), || started += 1));

        cache.write("x\n", cache.inputs())?;
        assert!(print_cached(&cache, SystemTime::now(), || started += 1));
        assert_eq!(started, 0);

        let later = SystemTime::now() + CACHE_TTL + Duration::from_secs(1);
        assert!(print_cached(&cache, later, || started += 1));
        assert_eq!(started, 1);
        Ok(())
    }

    #[test]
    fn changed_inputs_drop_the_cache_but_its_own_files_do_not() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = cache_in(dir.path());
        std::fs::write(dir.path().join("advice.json"), "{}")?;
        cache.write("x\n", cache.inputs())?;
        let _lock = cache.try_lock()?;
        assert!(cache.read(SystemTime::now()).is_some());

        std::fs::write(dir.path().join("advice.json"), "{\"advice\":1}")?;
        assert!(cache.read(SystemTime::now()).is_none());
        cache.write("y\n", cache.inputs())?;
        assert!(cache.read(SystemTime::now()).is_some());

        std::fs::remove_file(dir.path().join("advice.json"))?;
        assert!(cache.read(SystemTime::now()).is_none());
        Ok(())
    }

    #[test]
    fn language_and_database_get_their_own_cache() {
        let dir = Path::new("/c");
        let zh = MotdCache::new(dir, "zh", Path::new("/a.db"));
        let en = MotdCache::new(dir, "en", Path::new("/a.db"));
        let other = MotdCache::new(dir, "zh", Path::new("/b.db"));
        assert_ne!(zh.path, en.path);
        assert_ne!(zh.path, other.path);
    }
}
