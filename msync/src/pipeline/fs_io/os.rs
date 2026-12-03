//! Rename, removal and mtime helpers.

use super::*;

/// Closes a staging file before verification and atomic rename (matching
/// `rsync` semantics without stalling every file on synchronous disk flushes).
pub async fn async_sync_part(part_file: File) -> Result<()> {
  part_file.close().await?;
  Ok(())
}

/// Atomically promotes a verified staging file to `target`.
pub async fn async_rename_part(part_path: &FsPath, target: &FsPath) -> Result<()> {
  rename(part_path, target).await?;
  Ok(())
}

/// Removes a file asynchronously (ignoring `NotFound`).
pub async fn async_remove_optional(path: &FsPath) -> Result<()> {
  match remove_file(path).await {
    Ok(()) => Ok(()),
    Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
    Err(err) => Err(err.into()),
  }
}

/// Stamps `mtime_ns` directly on an open staging descriptor via `futimens(fd)`
/// without waiting for a separate path lookup.
pub fn set_open_file_mtime(file: &File, mtime_ns: u64) -> Result<()> {
  if mtime_ns == 0 {
    return Ok(());
  }
  #[cfg(unix)]
  {
    const NS_PER_SEC: u64 = 1_000_000_000;
    let fd = file.as_raw_fd();
    if fd >= 0 {
      let secs = c_long::try_from(mtime_ns / NS_PER_SEC).unwrap_or(c_long::MAX);
      let nsecs = c_long::try_from(mtime_ns % NS_PER_SEC).unwrap_or(0);
      let times = [
        timespec {
          tv_sec: 0,
          tv_nsec: UTIME_OMIT,
        },
        timespec {
          tv_sec: secs,
          tv_nsec: nsecs,
        },
      ];
      // SAFETY: `fd` is an open descriptor owned by `file` and `times` is a valid 2-element array.
      let rc = unsafe { futimens(fd, times.as_ptr()) };
      if rc != 0 {
        return Err(IoError::last_os_error().into());
      }
    }
  }
  #[cfg(not(unix))]
  let _ = file;
  Ok(())
}

/// Writes the peer's modification time asynchronously via `hio::fs::set_time`
/// so the next scan hits `(mtime_ns, size)` in `ChunkCache` on non-Unix targets.
#[cfg(not(unix))]
pub async fn set_file_mtime(path: &FsPath, mtime_ns: u64) -> Result<()> {
  if mtime_ns == 0 {
    return Ok(());
  }
  let ns = i64::try_from(mtime_ns).unwrap_or(i64::MAX);
  hio::fs::set_time(path, None, Some(ns)).await?;
  Ok(())
}

/// Checks if a relative path is valid and not reserved before applying locally.
#[must_use]
pub fn is_valid_sync_rel(rel: &str) -> bool {
  !rel.is_empty() && !is_reserved_rel(rel) && !rel.starts_with('/') && !rel.contains('\\')
}
