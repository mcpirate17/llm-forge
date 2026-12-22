//! Serialized, bounded telemetry append and rotation. Parent directories are trusted.
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const INVENTORY_LIMIT: usize = 4096;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
/// Why Forge refuses to use this file, with the command that fixes a wrong mode.
fn refusal(meta: &fs::Metadata, private: bool) -> Option<String> {
    let mode = meta.mode() & 0o7777;
    let (forbidden, fix) = if private {
        (0o077, "chmod go-rwx")
    } else {
        (0o022, "chmod go-w")
    };
    if !meta.is_file() {
        Some("it is not a regular file; move it aside".into())
    } else if meta.uid() != unsafe { libc::geteuid() } {
        Some(format!("it belongs to user {}; move it aside", meta.uid()))
    } else if meta.nlink() != 1 {
        Some(format!("it has {} hard links; move it aside", meta.nlink()))
    } else if mode & forbidden != 0 {
        Some(format!(
            "mode {mode:03o} gives other users access; run `{fix}` on it"
        ))
    } else {
        None
    }
}
fn check(path: &Path, meta: &fs::Metadata, private: bool) -> io::Result<()> {
    match refusal(meta, private) {
        Some(reason) => Err(invalid(&format!("{}: {reason}", path.display()))),
        None => Ok(()),
    }
}
fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".lock");
    PathBuf::from(name)
}
struct Lease(File);
impl Drop for Lease {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
    }
}
fn lock(path: &Path) -> io::Result<Lease> {
    let path = lock_path(path);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(&path)?;
    check(&path, &file.metadata()?, true)?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(Lease(file));
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::WouldBlock && error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "telemetry writer lock timed out",
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn open_log(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    check(path, &file.metadata()?, false)?;
    Ok(file)
}
fn prefix(path: &Path) -> io::Result<String> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| invalid("telemetry filename must be UTF-8"))?;
    Ok(format!("{name}.forge-rotation-"))
}
fn rotation_name_matches(name: &str, prefix: &str) -> bool {
    let Some(tail) = name.strip_prefix(prefix) else {
        return false;
    };
    let Some((pid, nonce)) = tail.split_once('-') else {
        return false;
    };
    !pid.is_empty()
        && pid.bytes().all(|b| b.is_ascii_digit())
        && nonce.len() == 32
        && nonce
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
/// Rotated logs beside `path`, each one checked as safe to delete.
fn rotated(path: &Path) -> io::Result<Vec<(SystemTime, PathBuf)>> {
    let prefix = prefix(path)?;
    let mut found = Vec::new();
    for (count, entry) in fs::read_dir(parent(path))?.enumerate() {
        if count >= INVENTORY_LIMIT {
            return Err(invalid("telemetry rotation inventory exceeds 4096 entries"));
        }
        let entry = entry?;
        if !entry
            .file_name()
            .to_str()
            .is_some_and(|s| rotation_name_matches(s, &prefix))
        {
            continue;
        }
        let metadata = fs::symlink_metadata(entry.path())?;
        check(&entry.path(), &metadata, false)?;
        found.push((metadata.modified()?, entry.path()));
    }
    Ok(found)
}
fn prune(path: &Path, keep: usize) -> io::Result<()> {
    let mut found = rotated(path)?;
    found.sort();
    let remove = found.len().saturating_sub(keep);
    for (_, stale) in found.into_iter().take(remove) {
        fs::remove_file(stale)?;
    }
    Ok(())
}
fn rotate(path: &Path) -> io::Result<()> {
    let id = crate::resource_id("rotation").map_err(io::Error::other)?;
    let tail = id
        .strip_prefix("rotation-")
        .ok_or_else(|| invalid("invalid rotation identity"))?;
    let target = parent(path).join(format!("{}{tail}", prefix(path)?));
    let source = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| invalid("telemetry path contains NUL"))?;
    let destination = CString::new(target.as_os_str().as_bytes())
        .map_err(|_| invalid("telemetry path contains NUL"))?;
    let rc = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
/// Whether `record` would accept the files as they are now. Nothing is created,
/// written or locked. `Ok(false)` means no log exists yet.
pub(super) fn inspect(path: &Path) -> io::Result<bool> {
    let folder = parent(path);
    if !folder.try_exists()? {
        return Ok(false);
    }
    let name = CString::new(folder.as_os_str().as_bytes())
        .map_err(|_| invalid("telemetry path contains NUL"))?;
    if unsafe { libc::access(name.as_ptr(), libc::W_OK | libc::X_OK) } != 0 {
        let error = io::Error::last_os_error();
        return Err(invalid(&format!("{}: {error}", folder.display())));
    }
    let mut exists = false;
    for (file, private) in [(lock_path(path), true), (path.to_owned(), false)] {
        let meta = match fs::symlink_metadata(&file) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        check(&file, &meta, private)?;
        if meta.mode() & 0o200 == 0 {
            return Err(invalid(&format!(
                "{}: it is read-only; run `chmod u+w` on it",
                file.display()
            )));
        }
        exists |= !private;
    }
    rotated(path)?;
    Ok(exists)
}
pub(super) fn record(path: &Path, encoded: &[u8], max_bytes: u64, keep: usize) -> io::Result<()> {
    if encoded.len() as u64 > max_bytes {
        return Err(invalid("telemetry record exceeds log budget"));
    }
    fs::create_dir_all(parent(path))?;
    let _lease = lock(path)?;
    let mut file = open_log(path)?;
    if file.metadata()?.len().saturating_add(encoded.len() as u64) > max_bytes {
        // Validate the bounded inventory before changing the active log.
        prune(path, keep.saturating_sub(1))?;
        drop(file);
        rotate(path)?;
        file = open_log(path)?;
    }
    file.write_all(encoded)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::sync::Arc;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(crate::resource_id("telemetry-test").unwrap());
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn unsafe_sink_types_and_oversized_records_fail_without_modification() {
        let dir = Scratch::new();
        let sentinel = dir.0.join("sentinel");
        let path = dir.0.join("events.jsonl");
        fs::write(&sentinel, b"original").unwrap();
        symlink(&sentinel, &path).unwrap();
        assert!(record(&path, b"x\n", 16, 5).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"original");
        fs::remove_file(&path).unwrap();
        fs::hard_link(&sentinel, &path).unwrap();
        assert!(record(&path, b"x\n", 16, 5).is_err());
        fs::remove_file(&path).unwrap();
        let raw = CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(raw.as_ptr(), 0o600) }, 0);
        assert!(record(&path, b"x\n", 16, 5).is_err());
        fs::remove_file(&path).unwrap();
        assert!(record(&path, b"this record exceeds", 3, 5).is_err());
        assert!(!path.exists());
        assert_eq!(fs::read(&sentinel).unwrap(), b"original");
    }

    #[test]
    fn inspection_agrees_with_the_writer_and_names_file_and_fix() {
        let dir = Scratch::new();
        let path = dir.0.join("logs/events.jsonl");
        assert!(!inspect(&path).unwrap());
        assert!(!dir.0.join("logs").exists(), "inspection must not create");
        record(&path, b"x\n", 16, 5).unwrap();
        assert!(inspect(&path).unwrap());
        let rotated =
            path.with_file_name(format!("events.jsonl.forge-rotation-1-{}", "a".repeat(32)));
        fs::write(&rotated, b"old").unwrap();
        fs::set_permissions(&rotated, fs::Permissions::from_mode(0o644)).unwrap();
        for (file, bad, good, fix) in [
            (
                path.clone(),
                0o664,
                0o600,
                "mode 664 gives other users access; run `chmod go-w`",
            ),
            (
                lock_path(&path),
                0o640,
                0o600,
                "mode 640 gives other users access; run `chmod go-rwx`",
            ),
            (rotated.clone(), 0o622, 0o644, "run `chmod go-w`"),
        ] {
            fs::set_permissions(&file, fs::Permissions::from_mode(bad)).unwrap();
            let seen = inspect(&path).unwrap_err().to_string();
            assert!(seen.contains(fix), "{seen}");
            assert!(seen.contains(file.to_str().unwrap()), "{seen}");
            // One byte of budget forces the rotation that reads the older logs.
            let refused = record(&path, b"y\n", 2, 5).unwrap_err().to_string();
            assert_eq!(refused, seen);
            fs::set_permissions(&file, fs::Permissions::from_mode(good)).unwrap();
            assert!(inspect(&path).unwrap());
        }
        assert_eq!(fs::read(&path).unwrap(), b"x\n");
        fs::hard_link(&path, dir.0.join("second")).unwrap();
        assert!(inspect(&path)
            .unwrap_err()
            .to_string()
            .contains("2 hard links"));
        fs::remove_file(&path).unwrap();
        symlink(dir.0.join("second"), &path).unwrap();
        assert!(inspect(&path)
            .unwrap_err()
            .to_string()
            .contains("not a regular file"));
    }

    #[test]
    fn rotation_prunes_only_exact_generated_names_and_is_private() {
        let dir = Scratch::new();
        let path = dir.0.join("events.jsonl");
        let foreign = dir.0.join("events.jsonl.forge-rotation-important");
        fs::write(&foreign, b"preserve").unwrap();
        for i in 0..8 {
            record(&path, format!("{i}\n").as_bytes(), 2, 2).unwrap();
        }
        assert_eq!(fs::read(&foreign).unwrap(), b"preserve");
        let count = fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .filter(|name| {
                name.to_str()
                    .is_some_and(|s| rotation_name_matches(s, &prefix(&path).unwrap()))
            })
            .count();
        assert_eq!(count, 2);
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn concurrent_writers_rotate_without_losing_or_duplicating_events() {
        let dir = Scratch::new();
        let path = Arc::new(dir.0.join("events.jsonl"));
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for j in 0..30 {
                        record(&path, format!("{i}:{j}\n").as_bytes(), 64, 100).unwrap();
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let mut rows = Vec::new();
        for entry in fs::read_dir(&dir.0).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            if entry.path() == *path
                || name
                    .to_str()
                    .is_some_and(|s| rotation_name_matches(s, &prefix(&path).unwrap()))
            {
                rows.extend(
                    fs::read_to_string(entry.path())
                        .unwrap()
                        .lines()
                        .map(str::to_owned),
                );
            }
        }
        rows.sort();
        rows.dedup();
        assert_eq!(rows.len(), 240);
    }

    #[test]
    fn inventory_limit_fails_before_rotation() {
        let dir = Scratch::new();
        let path = dir.0.join("events.jsonl");
        fs::write(&path, b"old\n").unwrap();
        for i in 0..INVENTORY_LIMIT {
            fs::write(dir.0.join(format!("foreign-{i}")), b"").unwrap();
        }
        assert!(record(&path, b"new\n", 4, 5).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old\n");
    }
}
