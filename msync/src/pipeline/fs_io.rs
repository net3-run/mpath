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
use ihash::HashSet;
#[cfg(target_os = "linux")]
use libc::{
  EACCES, EINVAL, ENOSYS, EOPNOTSUPP, EXDEV, c_int, c_ulong, copy_file_range, ioctl, loff_t,
};
#[cfg(unix)]
use libc::{UTIME_OMIT, c_long, futimens, timespec};
#[cfg(target_os = "linux")]
use qio::yield_now;
use qio::{
  buf::{ByteBuf, IoBufMutExt},
  fs::{File, OpenOpt, create_dir_all, read as fs_read, remove_file, rename, sync_dir},
  spawn_local,
};

use crate::{
  Error, Result,
  chunk::DeltaStep,
  ignore::{PART_PREFIX, is_reserved_rel},
  space::{part_path_for_target, rel_to_fs_path, rel_to_fs_path_cached},
};

const IO_BATCH_WAVE: usize = 64;
const COPY_SPAN_MAX: usize = 2 * 1024 * 1024;
#[cfg(target_os = "linux")]
const REFLINK_ALIGN: u64 = 4096;
#[cfg(target_os = "linux")]
const KERNEL_COPY_STEP: usize = 16 * 1024 * 1024;
#[cfg(target_os = "linux")]
const FICLONERANGE_IOCTL: c_ulong = 0x4020_940d;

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

/// Reads an exact byte slice `[offset..offset + len]` from an open file via `qio::fs`.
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

async fn write_part_and_rename(
  part: &FsPath,
  target: &FsPath,
  data: Bytes,
  mtime_ns: u64,
) -> Result<()> {
  let mut file = OpenOpt::new()
    .create(true)
    .write(true)
    .truncate(true)
    .open(part)
    .await?;
  let res: Result<()> = async {
    if !data.is_empty() {
      let (wres, _) = file.write_all_at(ByteBuf::from(data), 0).await;
      wres?;
    }
    #[cfg(unix)]
    set_open_file_mtime(&file, mtime_ns)?;
    file.close().await?;
    rename(part, target).await?;
    #[cfg(not(unix))]
    set_file_mtime(target, mtime_ns).await?;
    Ok(())
  }
  .await;
  if res.is_err() {
    let _ = async_remove_optional(part).await;
  }
  res
}

/// Writes an entire small file atomically via `.msync.part.<nonce>` + `rename`,
/// stamping `mtime_ns` on the open descriptor before closing.
pub async fn async_write_atomic(
  root: &FsPath,
  rel: &str,
  data: Bytes,
  nonce: u64,
  mtime_ns: u64,
) -> Result<()> {
  let target = rel_to_fs_path(root, rel)?;
  if let Some(parent) = target.parent() {
    create_dir_all(parent).await?;
  }
  let part = part_path_for_target(&target, nonce)?;
  write_part_and_rename(&part, &target, data, mtime_ns).await
}

/// Pre-creates missing parent directories once and writes small files atomically
/// in concurrent waves of 64 via `.msync.part.<nonce>` + `futimens(fd)` + `rename`.
pub async fn async_write_atomic_batch(
  root: &FsPath,
  item_li: Vec<(String, Bytes, u64, u64)>,
  created_dir_set: &mut HashSet<PathBuf>,
  verified_dir_set: &mut HashSet<PathBuf>,
) -> Result<()> {
  if item_li.is_empty() {
    return Ok(());
  }
  let mut task_li = Vec::with_capacity(item_li.len());
  for (rel, data, nonce, mtime_ns) in item_li {
    let target = rel_to_fs_path_cached(root, &rel, verified_dir_set)?;
    if let Some(parent) = target.parent()
      && !created_dir_set.contains(parent)
    {
      create_dir_all(parent).await?;
      created_dir_set.insert(parent.to_path_buf());
      verified_dir_set.insert(parent.to_path_buf());
    }
    let file_name = target
      .file_name()
      .and_then(|n| n.to_str())
      .ok_or(Error::PathEscape)?;
    let part_parent = target.parent().unwrap_or(root);
    let part = part_parent.join(format!("{PART_PREFIX}{nonce:016x}.{file_name}"));
    task_li.push((part, target, data, mtime_ns));
  }

  let mut iter = task_li.into_iter();
  loop {
    let mut handle_li = Vec::with_capacity(IO_BATCH_WAVE);
    for (part, target, data, mtime_ns) in iter.by_ref().take(IO_BATCH_WAVE) {
      handle_li.push(spawn_local(async move {
        write_part_and_rename(&part, &target, data, mtime_ns).await
      }));
    }
    if handle_li.is_empty() {
      break;
    }
    let mut first_err = None;
    for handle in handle_li {
      match handle.await {
        Ok(Ok(())) => {}
        Ok(Err(err)) if first_err.is_none() => first_err = Some(err),
        Err(_) if first_err.is_none() => first_err = Some(Error::ChannelClosed),
        _ => {}
      }
    }
    if let Some(err) = first_err {
      return Err(err);
    }
  }
  Ok(())
}

/// Writes a staging file atomically to `target` (used for `.msync/` state files).
///
/// The payload is flushed with `sync_data`, the rename is made durable with a
/// parent-directory `sync_dir`, and a failed write leaves no orphan `.part`
/// file behind. State files carry their own 16-byte integrity tail, so a
/// torn write is rejected on the next load.
pub async fn async_save_state_file(path: &FsPath, data: Vec<u8>, nonce: u64) -> Result<()> {
  if let Some(parent) = path.parent() {
    create_dir_all(parent).await?;
  }
  let file_name = path
    .file_name()
    .and_then(|n| n.to_str())
    .unwrap_or("state.bin");
  let parent = path.parent().unwrap_or(path);
  let part = parent.join(format!("{file_name}.part.{nonce:016x}"));
  let mut file = OpenOpt::new()
    .create(true)
    .write(true)
    .truncate(true)
    .open(&part)
    .await?;
  let res: Result<()> = async {
    if !data.is_empty() {
      let (wres, _) = file.write_all_at(data, 0).await;
      wres?;
    }
    file.sync_data().await?;
    file.close().await?;
    rename(&part, path).await?;
    sync_dir(parent).await?;
    Ok(())
  }
  .await;
  if res.is_err() {
    let _ = async_remove_optional(&part).await;
  }
  res
}

#[cfg(target_os = "linux")]
fn try_reflink_span(src_fd: c_int, dst_fd: c_int, dst_off: u64, src_off: u64, len: u64) -> bool {
  if src_fd < 0
    || dst_fd < 0
    || len == 0
    || !src_off.is_multiple_of(REFLINK_ALIGN)
    || !dst_off.is_multiple_of(REFLINK_ALIGN)
    || !len.is_multiple_of(REFLINK_ALIGN)
  {
    return false;
  }
  let range = FileCloneRange {
    src_fd: i64::from(src_fd),
    src_offset: src_off,
    src_length: len,
    dest_offset: dst_off,
  };
  // SAFETY: `FICLONERANGE` borrows `FileCloneRange` synchronously for the ioctl duration.
  unsafe { ioctl(dst_fd, FICLONERANGE_IOCTL as _, &raw const range) == 0 }
}

/// Clones `src` to `dst` with copy-on-write when the filesystem supports it.
///
/// APFS `clonefile` makes the whole-file reuse path O(1) metadata work instead
/// of reading and rewriting every unchanged byte; the caller overwrites only
/// the fetched chunks afterwards.
#[cfg(target_os = "macos")]
fn try_clone_file(src: &FsPath, dst: &FsPath) -> bool {
  let (Ok(src_c), Ok(dst_c)) = (
    CString::new(src.as_os_str().as_bytes()),
    CString::new(dst.as_os_str().as_bytes()),
  ) else {
    return false;
  };
  // SAFETY: both paths are NUL-terminated and remain alive for the call.
  unsafe { libc::clonefile(src_c.as_ptr(), dst_c.as_ptr(), 0) == 0 }
}

#[cfg(target_os = "linux")]
fn try_copy_file_range_step(
  src_fd: c_int,
  dst_fd: c_int,
  src_off: &mut loff_t,
  dst_off: &mut loff_t,
  len: usize,
) -> result::Result<usize, c_int> {
  loop {
    // SAFETY: valid open file descriptors and mutable offset pointers for the syscall.
    let rc = unsafe { copy_file_range(src_fd, src_off, dst_fd, dst_off, len, 0) };
    if rc >= 0 {
      return Ok(rc as usize);
    }
    let err = IoError::last_os_error();
    if err.kind() == ErrorKind::Interrupted {
      continue;
    }
    return Err(err.raw_os_error().unwrap_or(EINVAL));
  }
}

#[cfg(target_os = "linux")]
async fn try_kernel_copy_spans(
  src_file: &File,
  dst_file: &File,
  span_li: &[(u64, u64, u64)],
) -> Result<(usize, u64)> {
  let src_fd = src_file.as_raw_fd();
  let dst_fd = dst_file.as_raw_fd();
  if src_fd < 0 || dst_fd < 0 {
    return Ok((0, 0));
  }
  for (span_idx, &(dst_off, src_off, total_span)) in span_li.iter().enumerate() {
    if total_span == 0 {
      continue;
    }
    if try_reflink_span(src_fd, dst_fd, dst_off, src_off, total_span) {
      continue;
    }
    let mut copied = 0u64;
    let mut cur_src = loff_t::try_from(src_off).map_err(|_| Error::Protocol)?;
    let mut cur_dst = loff_t::try_from(dst_off).map_err(|_| Error::Protocol)?;
    while copied < total_span {
      let take = usize::try_from(total_span - copied)
        .unwrap_or(KERNEL_COPY_STEP)
        .min(KERNEL_COPY_STEP);
      match try_copy_file_range_step(src_fd, dst_fd, &mut cur_src, &mut cur_dst, take) {
        Ok(0) => return Ok((span_idx, copied)),
        Ok(n) => {
          copied += n as u64;
          if copied < total_span {
            yield_now().await;
          }
        }
        Err(ENOSYS | EXDEV | EOPNOTSUPP | EINVAL | EACCES) => {
          return Ok((span_idx, copied));
        }
        Err(errno) => return Err(IoError::from_raw_os_error(errno).into()),
      }
    }
  }
  Ok((span_li.len(), 0))
}

async fn copy_file_spans(
  src_file: &File,
  dst_file: &mut File,
  span_li: &[(u64, u64, u64)],
) -> Result<()> {
  #[cfg(target_os = "linux")]
  let (start_idx, first_done) = try_kernel_copy_spans(src_file, dst_file, span_li).await?;
  #[cfg(not(target_os = "linux"))]
  let (start_idx, first_done) = (0usize, 0u64);

  if start_idx >= span_li.len() {
    return Ok(());
  }
  let rem_spans = &span_li[start_idx..];
  let max_span = rem_spans.iter().map(|&(_, _, len)| len).max().unwrap_or(0);
  if max_span == 0 {
    return Ok(());
  }
  let cap = usize::try_from(max_span)
    .unwrap_or(COPY_SPAN_MAX)
    .min(COPY_SPAN_MAX);
  let mut stage_buf = Vec::with_capacity(cap);
  for (idx, &(dst_off, src_off, total_span)) in rem_spans.iter().enumerate() {
    let mut copied = if idx == 0 { first_done } else { 0 };
    while copied < total_span {
      let take = usize::try_from(total_span - copied)
        .unwrap_or(COPY_SPAN_MAX)
        .min(COPY_SPAN_MAX);
      // Reuse one stage allocation across chunks and size each read slice to
      // `take` so a larger capacity never over-reads the source.
      stage_buf.clear();
      if stage_buf.capacity() < take {
        stage_buf.reserve(take);
      }
      let slice = stage_buf.slice_mut(0..take);
      let (res, slice) = src_file.read_exact_at(slice, src_off + copied).await;
      let buf = slice.into_inner();
      res?;
      let (wres, wbuf) = dst_file.write_all_at(buf, dst_off + copied).await;
      stage_buf = wbuf;
      wres?;
      copied += u64::try_from(take).unwrap_or(0);
    }
  }
  Ok(())
}

/// Streams a local file to `rel` atomically via `.msync.part.<nonce>` + `rename`,
/// keeping peak RAM bounded to `COPY_SPAN_MAX`.
pub async fn async_copy_atomic(src: &FsPath, root: &FsPath, rel: &str, nonce: u64) -> Result<()> {
  let target = rel_to_fs_path(root, rel)?;
  if let Some(parent) = target.parent() {
    create_dir_all(parent).await?;
  }
  let part = part_path_for_target(&target, nonce)?;
  let src_file = OpenOpt::new().read(true).open(src).await?;
  let total_len = src_file.stat().await?.size;
  let mut part_file = OpenOpt::new()
    .create(true)
    .write(true)
    .truncate(true)
    .open(&part)
    .await?;
  let res: Result<()> = async {
    if total_len > 0 {
      copy_file_spans(&src_file, &mut part_file, &[(0, 0, total_len)]).await?;
    }
    let _ = src_file.close().await;
    part_file.close().await?;
    rename(&part, &target).await?;
    Ok(())
  }
  .await;
  if res.is_err() {
    let _ = async_remove_optional(&part).await;
  }
  res
}

/// Opens a staging `.msync.part.<nonce>` file and populates all `CopyLocal`
/// segments from `src_path` asynchronously via `qio::fs`.
pub async fn async_prepare_part_with_reuse(
  src_path: Option<&FsPath>,
  part_path: &FsPath,
  total_len: u64,
  step_li: &[DeltaStep],
) -> Result<File> {
  let res = prepare_part_inner(src_path, part_path, total_len, step_li).await;
  if res.is_err() {
    let _ = async_remove_optional(part_path).await;
  }
  res
}

async fn prepare_part_inner(
  src_path: Option<&FsPath>,
  part_path: &FsPath,
  total_len: u64,
  step_li: &[DeltaStep],
) -> Result<File> {
  if let Some(parent) = part_path.parent() {
    create_dir_all(parent).await?;
  }
  #[cfg(target_os = "macos")]
  let cloned = src_path.is_some_and(|src| try_clone_file(src, part_path));
  #[cfg(not(target_os = "macos"))]
  let cloned = false;
  let mut part_file = if cloned {
    OpenOpt::new()
      .read(true)
      .write(true)
      .open(part_path)
      .await?
  } else {
    OpenOpt::new()
      .create(true)
      .write(true)
      .truncate(true)
      .open(part_path)
      .await?
  };
  // A cloned source may be longer than the remote baseline, so always size
  // the staging file to the target length (including zero).
  part_file.set_len(total_len).await?;
  if let Some(src) = src_path {
    let mut span_li: Vec<(u64, u64, u64)> = Vec::new();
    for step in step_li {
      if let DeltaStep::CopyLocal {
        dst_offset,
        src_offset,
        len,
      } = *step
        && len > 0
      {
        let len_u64 = u64::from(len);
        if let Some((last_dst, last_src, last_len)) = span_li.last_mut()
          && *last_dst + *last_len == dst_offset
          && *last_src + *last_len == src_offset
        {
          *last_len += len_u64;
        } else {
          span_li.push((dst_offset, src_offset, len_u64));
        }
      }
    }
    if !span_li.is_empty() {
      if cloned {
        // Clone already placed every byte at its original offset; only spans
        // whose target offset moved require a copy.
        span_li.retain(|&(dst, src_off, _)| dst != src_off);
      }
      if !span_li.is_empty() {
        let src_file = OpenOpt::new().read(true).open(src).await?;
        copy_file_spans(&src_file, &mut part_file, &span_li).await?;
        let _ = src_file.close().await;
      }
    }
  }
  Ok(part_file)
}

/// Writes one received chunk into an open staging file at `offset`.
pub async fn async_write_chunk(file: &mut File, offset: u64, data: Bytes) -> Result<()> {
  if data.is_empty() {
    return Ok(());
  }
  let (res, _) = file.write_all_at(ByteBuf::from(data), offset).await;
  res?;
  Ok(())
}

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

/// Writes the peer's modification time asynchronously via `qio::fs::set_time`
/// so the next scan hits `(mtime_ns, size)` in `ChunkCache` on non-Unix targets.
#[cfg(not(unix))]
pub async fn set_file_mtime(path: &FsPath, mtime_ns: u64) -> Result<()> {
  if mtime_ns == 0 {
    return Ok(());
  }
  let ns = i64::try_from(mtime_ns).unwrap_or(i64::MAX);
  qio::fs::set_time(path, None, Some(ns)).await?;
  Ok(())
}

/// Checks if a relative path is valid and not reserved before applying locally.
#[must_use]
pub fn is_valid_sync_rel(rel: &str) -> bool {
  !rel.is_empty() && !is_reserved_rel(rel) && !rel.starts_with('/') && !rel.contains('\\')
}
