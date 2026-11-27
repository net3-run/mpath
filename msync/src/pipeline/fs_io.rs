use std::{
  io::ErrorKind,
  path::{Path as FsPath, PathBuf},
};

use bytes::Bytes;
use ihash::HashSet;
use qio::{
  buf::{ByteBuf, IoBufMutExt},
  fs::{File, OpenOpt, create_dir_all, read as fs_read, remove_file, rename, set_time},
  spawn_local,
};

use crate::{
  Error, Result,
  chunk::DeltaStep,
  ignore::{PART_PREFIX, is_reserved_rel},
  space::{make_part_path, rel_to_fs_path, rel_to_fs_path_cached},
};

const IO_BATCH_WAVE: usize = 64;
const COPY_SPAN_MAX: usize = 2 * 1024 * 1024;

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

async fn write_part_and_rename(part: &FsPath, target: &FsPath, data: Bytes) -> Result<()> {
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
    file.close().await?;
    rename(part, target).await?;
    Ok(())
  }
  .await;
  if res.is_err() {
    let _ = async_remove_optional(part).await;
  }
  res
}

/// Writes an entire small file atomically via `.msync.part.<nonce>` + `rename`.
pub async fn async_write_atomic(root: &FsPath, rel: &str, data: Bytes, nonce: u64) -> Result<()> {
  let target = rel_to_fs_path(root, rel)?;
  if let Some(parent) = target.parent() {
    create_dir_all(parent).await?;
  }
  let part = make_part_path(root, rel, nonce)?;
  write_part_and_rename(&part, &target, data).await
}

/// Pre-creates missing parent directories once and writes small files atomically
/// in concurrent waves of 64 via `.msync.part.<nonce>` + `rename`.
pub async fn async_write_atomic_batch(
  root: &FsPath,
  item_li: Vec<(String, Bytes, u64)>,
  created_dir_set: &mut HashSet<PathBuf>,
  verified_dir_set: &mut HashSet<PathBuf>,
) -> Result<()> {
  if item_li.is_empty() {
    return Ok(());
  }
  let mut task_li = Vec::with_capacity(item_li.len());
  for (rel, data, nonce) in item_li {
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
    task_li.push((part, target, data));
  }

  let mut iter = task_li.into_iter();
  loop {
    let mut handle_li = Vec::with_capacity(IO_BATCH_WAVE);
    for (part, target, data) in iter.by_ref().take(IO_BATCH_WAVE) {
      handle_li.push(spawn_local(async move {
        write_part_and_rename(&part, &target, data).await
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
pub async fn async_save_state_file(path: &FsPath, data: Vec<u8>, nonce: u64) -> Result<()> {
  if let Some(parent) = path.parent() {
    create_dir_all(parent).await?;
  }
  let file_name = path
    .file_name()
    .and_then(|n| n.to_str())
    .unwrap_or("state.bin");
  let part = path
    .parent()
    .unwrap_or(path)
    .join(format!("{file_name}.part.{nonce:016x}"));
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
    file.close().await?;
    rename(&part, path).await?;
    Ok(())
  }
  .await;
  if res.is_err() {
    let _ = async_remove_optional(&part).await;
  }
  res
}

async fn copy_file_spans(
  src_file: &File,
  dst_file: &mut File,
  span_li: &[(u64, u64, u64)],
) -> Result<()> {
  let max_span = span_li.iter().map(|&(_, _, len)| len).max().unwrap_or(0);
  if max_span == 0 {
    return Ok(());
  }
  let cap = usize::try_from(max_span)
    .unwrap_or(COPY_SPAN_MAX)
    .min(COPY_SPAN_MAX);
  let mut stage_buf = Vec::with_capacity(cap);
  for &(dst_off, src_off, total_span) in span_li {
    let mut copied = 0u64;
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
  let part = make_part_path(root, rel, nonce)?;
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
  if let Some(parent) = part_path.parent() {
    create_dir_all(parent).await?;
  }
  let mut part_file = OpenOpt::new()
    .create(true)
    .write(true)
    .truncate(true)
    .open(part_path)
    .await?;
  if total_len > 0 {
    part_file.set_len(total_len).await?;
  }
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
      let src_file = OpenOpt::new().read(true).open(src).await?;
      copy_file_spans(&src_file, &mut part_file, &span_li).await?;
      let _ = src_file.close().await;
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

/// Writes the peer's modification time asynchronously via `qio::fs::set_time`
/// so the next scan hits `(mtime_ns, size)` in `ChunkCache`.
pub async fn set_file_mtime(path: &FsPath, mtime_ns: u64) -> Result<()> {
  if mtime_ns == 0 {
    return Ok(());
  }
  let ns = i64::try_from(mtime_ns).unwrap_or(i64::MAX);
  set_time(path, None, Some(ns)).await?;
  Ok(())
}

/// Checks if a relative path is valid and not reserved before applying locally.
#[must_use]
pub fn is_valid_sync_rel(rel: &str) -> bool {
  !rel.is_empty() && !is_reserved_rel(rel) && !rel.starts_with('/') && !rel.contains('\\')
}
