#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(target_os = "linux")]
use std::result;
#[cfg(target_os = "macos")]
use std::{ffi::CString, os::unix::ffi::OsStrExt};
use std::{
  io::{Error as IoError, ErrorKind},
  path::{Path as FsPath, PathBuf},
};

use bytes::Bytes;
#[cfg(target_os = "linux")]
use hio::yield_now;
use hio::{
  buf::{IoBuf, IoBufMutExt},
  fs::{Advise, File, create_dir_all, open_opt, read as fs_read, remove_file, rename},
  spawn_local,
};
use ihash::HashSet;
#[cfg(target_os = "linux")]
use libc::{
  EACCES, EINVAL, ENOSYS, EOPNOTSUPP, EXDEV, c_int, c_ulong, copy_file_range, ioctl, loff_t,
};
#[cfg(unix)]
use libc::{UTIME_OMIT, c_long, futimens, timespec};

use crate::{
  Error, Result,
  chunk::DeltaStep,
  ignore::is_reserved_rel,
  space::{part_path_for_target, rel_to_fs_path},
};

const IO_BATCH_WAVE: usize = 64;
const COPY_SPAN_MAX: usize = 2 * 1024 * 1024;
#[cfg(target_os = "linux")]
const REFLINK_ALIGN: u64 = 4096;
#[cfg(target_os = "linux")]
const KERNEL_COPY_STEP: usize = 16 * 1024 * 1024;
#[cfg(target_os = "linux")]
const FICLONERANGE_IOCTL: c_ulong = 0x4020_940d;

/// Immutable `Bytes` handle a hio driver may read directly.
#[repr(transparent)]
pub(super) struct BytesBuf(Bytes);

impl From<Bytes> for BytesBuf {
  #[inline]
  fn from(data: Bytes) -> Self {
    Self(data)
  }
}

// SAFETY: `Bytes` owns a reference-counted allocation whose address stays
// stable across moves, so the pointer outlives the token, and `from_raw`
// rebuilds exactly that handle.
unsafe impl IoBuf for BytesBuf {
  type Raw = Bytes;

  #[inline]
  fn as_init(&self) -> &[u8] {
    &self.0
  }

  #[inline]
  fn into_raw(self) -> (Self::Raw, *const u8, usize) {
    let ptr = self.0.as_ptr();
    let len = self.0.len();
    (self.0, ptr, len)
  }

  /// # Safety
  /// Inherits the contract of the corresponding trait method.
  #[inline]
  unsafe fn from_raw(raw: Self::Raw) -> Self {
    Self(raw)
  }
}

#[cfg(target_os = "linux")]
#[repr(C)]
struct FileCloneRange {
  src_fd: i64,
  src_offset: u64,
  src_length: u64,
  dest_offset: u64,
}

/// Reads an optional file asynchronously; returns `Ok(None)` when missing.
pub async fn async_read_optional(path: &FsPath) -> Result<Option<Vec<u8>>> {
  match fs_read(path).await {
    Ok(buf) => Ok(Some(buf)),
    Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
    Err(err) => Err(err.into()),
  }
}

/// Reads an exact byte slice `[offset..offset + len]` from an open file via `hio::fs`.
pub async fn async_read_slice_file(file: &File, offset: u64, len: usize) -> Result<Vec<u8>> {
  if len == 0 {
    return Ok(Vec::new());
  }
  // `read_exact_at` fills the whole capacity, which may exceed `len`, so hand
  // it a view sized to exactly `len` bytes.
  let buf = Vec::with_capacity(len);
  let slice = buf.slice_mut(0..len);
  let (res, slice) = file.read_exact_at(slice, offset).await;
  let buf = slice.into_inner();
  res?;
  Ok(buf)
}

/// Reads small files in concurrent waves of 64 while preserving exact order.
pub async fn async_read_file_batch(path_li: Vec<PathBuf>) -> Result<Vec<Vec<u8>>> {
  if path_li.is_empty() {
    return Ok(Vec::new());
  }
  let mut out = Vec::with_capacity(path_li.len());
  let mut iter = path_li.into_iter();
  loop {
    let mut handle_li = Vec::with_capacity(IO_BATCH_WAVE);
    for path in iter.by_ref().take(IO_BATCH_WAVE) {
      handle_li.push(spawn_local(async move {
        Ok::<Vec<u8>, Error>(fs_read(&path).await?)
      }));
    }
    if handle_li.is_empty() {
      break;
    }
    // Always drain every spawned handle in the wave so dropping remaining
    // handles never detaches in-flight tasks on an early failure.
    let mut first_err = None;
    for handle in handle_li {
      match handle.await {
        Ok(Ok(data)) => out.push(data),
        Ok(Err(err)) if first_err.is_none() => first_err = Some(err),
        Err(_) if first_err.is_none() => first_err = Some(Error::ChannelClosed),
        _ => {}
      }
    }
    if let Some(err) = first_err {
      return Err(err);
    }
  }
  Ok(out)
}

mod copy;
mod os;
mod part;

pub use copy::{async_copy_atomic, async_write_atomic, async_write_atomic_batch};
#[cfg(not(unix))]
pub use os::set_file_mtime;
pub use os::{
  async_remove_optional, async_rename_part, async_sync_part, is_valid_sync_rel, set_open_file_mtime,
};
pub use part::{async_prepare_part_with_reuse, async_write_chunk};
