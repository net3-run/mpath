//! Whole-file copy, reflink and kernel-copy paths.

use super::*;

async fn write_part_and_rename(
  part: &FsPath,
  target: &FsPath,
  data: Bytes,
  mtime_ns: u64,
) -> Result<()> {
  let file = open_opt()
    .create(true)
    .write(true)
    .truncate(true)
    .open(part)
    .await?;
  let res: Result<()> = async {
    if !data.is_empty() {
      let (wres, _) = file.write_all_at(BytesBuf::from(data), 0).await;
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
) -> Result<()> {
  if item_li.is_empty() {
    return Ok(());
  }
  let mut task_li = Vec::with_capacity(item_li.len());
  for (rel, data, nonce, mtime_ns) in item_li {
    let target = rel_to_fs_path(root, &rel)?;
    if let Some(parent) = target.parent()
      && !created_dir_set.contains(parent)
    {
      create_dir_all(parent).await?;
      created_dir_set.insert(parent.to_path_buf());
    }
    let part = part_path_for_target(&target, nonce)?;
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
pub(super) fn try_clone_file(src: &FsPath, dst: &FsPath) -> bool {
  let (Ok(src_c), Ok(dst_c)) = (
    CString::new(src.as_os_str().as_bytes()),
    CString::new(dst.as_os_str().as_bytes()),
  ) else {
    return false;
  };
  // SAFETY: both paths are NUL-terminated and remain alive for the call.
  unsafe { libc::clonefile(src_c.as_ptr(), dst_c.as_ptr(), libc::FSOPT_NOFOLLOW) == 0 }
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

pub(super) async fn copy_file_spans(
  src_file: &File,
  dst_file: &File,
  span_li: &[(u64, u64, u64)],
) -> Result<()> {
  #[cfg(target_os = "linux")]
  let (start_idx, first_done) = try_kernel_copy_spans(src_file, dst_file, span_li).await?;
  #[cfg(not(target_os = "linux"))]
  let (start_idx, first_done) = (0usize, 0u64);

  if start_idx >= span_li.len() {
    return Ok(());
  }
  let rem_span_li = &span_li[start_idx..];
  let max_span = rem_span_li
    .iter()
    .map(|&(_, _, len)| len)
    .max()
    .unwrap_or(0);
  if max_span == 0 {
    return Ok(());
  }
  let cap = usize::try_from(max_span)
    .unwrap_or(COPY_SPAN_MAX)
    .min(COPY_SPAN_MAX);
  let mut stage_buf = Vec::with_capacity(cap);
  for (idx, &(dst_off, src_off, total_span)) in rem_span_li.iter().enumerate() {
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
  let src_file = open_opt().read(true).open(src).await?;
  let total_len = src_file.stat().await?.size;
  let part_file = open_opt()
    .create(true)
    .write(true)
    .truncate(true)
    .open(&part)
    .await?;
  let res: Result<()> = async {
    if total_len > 0 {
      copy_file_spans(&src_file, &part_file, &[(0, 0, total_len)]).await?;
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
