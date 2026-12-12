//! Staging part files: prepare, chunk write and hole punching.

#[cfg(target_os = "macos")]
use super::copy::try_clone_file;
use super::{copy::copy_file_spans, *};

/// Opens a staging `.msync.part.<nonce>` file and populates all `CopyLocal`
/// segments from `src_path` asynchronously via `hio::fs`.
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
  let cloned_ok = src_path.is_some_and(|src| try_clone_file(src, part_path));
  #[cfg(not(target_os = "macos"))]
  let cloned_ok = false;
  let (cloned, mut part_file) = if cloned_ok {
    match open_opt().read(true).write(true).open(part_path).await {
      Ok(file) => (true, file),
      // A read-only source clones with read-only permissions; drop the clone
      // and fall back to creating a fresh writable staging file.
      Err(_) => {
        let _ = async_remove_optional(part_path).await;
        let file = open_opt()
          .create(true)
          .write(true)
          .truncate(true)
          .open(part_path)
          .await?;
        (false, file)
      }
    }
  } else {
    let file = open_opt()
      .create(true)
      .write(true)
      .truncate(true)
      .open(part_path)
      .await?;
    (false, file)
  };
  // A cloned source may be longer than the remote baseline, so always size
  // the staging file to the target length (including zero).
  part_file.set_len(total_len).await?;
  if total_len > 0 {
    // Reserve extents up front so a mid-transfer ENOSPC fails before the
    // session makes progress. Filesystems without preallocation degrade to a
    // plain write; that is a hint, not a correctness requirement.
    if let Err(err) = part_file.allocate(0, total_len).await {
      log::debug!("staging preallocation unavailable for {part_path:?}: {err}");
    }
    if let Err(err) = part_file.advise(0, total_len, Advise::Sequential).await {
      log::debug!("staging sequential advise unavailable for {part_path:?}: {err}");
    }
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
      if cloned {
        // Clone already placed every byte at its original offset; only spans
        // whose target offset moved require a copy.
        span_li.retain(|&(dst, src_off, _)| dst != src_off);
      }
      if !span_li.is_empty() {
        let src_file = open_opt().read(true).open(src).await?;
        copy_file_spans(&src_file, &mut part_file, &span_li).await?;
        let _ = src_file.close().await;
      }
    }
  }
  Ok(part_file)
}

/// Writes one received chunk into an open staging file at `offset`.
///
/// An all-zero chunk becomes a hole when the platform can punch one: the
/// staging file already has the target length, so skipping the write keeps a
/// sparse source sparse instead of materializing gigabytes of zeros.
pub async fn async_write_chunk(file: &mut File, offset: u64, data: Bytes) -> Result<()> {
  if data.is_empty() {
    return Ok(());
  }
  if is_zero_buf(&data) && punch_hole(file, offset, data.len() as u64) {
    return Ok(());
  }
  let (res, _) = file.write_all_at(BytesBuf::from(data), offset).await;
  res?;
  Ok(())
}

fn is_zero_buf(data: &[u8]) -> bool {
  data.iter().all(|&b| b == 0)
}

#[cfg(target_os = "linux")]
fn punch_hole(file: &File, offset: u64, len: u64) -> bool {
  use std::os::fd::AsRawFd;

  const FALLOC_FL_KEEP_SIZE: c_int = 0x01;
  const FALLOC_FL_PUNCH_HOLE: c_int = 0x02;
  let Ok(off) = libc::off_t::try_from(offset) else {
    return false;
  };
  let Ok(len) = libc::off_t::try_from(len) else {
    return false;
  };
  // SAFETY: `file` owns a live descriptor and the range is validated above.
  unsafe {
    libc::fallocate(
      file.as_raw_fd(),
      FALLOC_FL_PUNCH_HOLE | FALLOC_FL_KEEP_SIZE,
      off,
      len,
    ) == 0
  }
}

#[cfg(target_os = "macos")]
fn punch_hole(file: &File, offset: u64, len: u64) -> bool {
  use std::os::fd::AsRawFd;

  // Matches `<sys/fcntl.h>`: two leading u32 fields, then the 64-bit range.
  #[repr(C)]
  struct Fpunchhole {
    fp_flags: u32,
    reserved: u32,
    fp_offset: libc::off_t,
    fp_length: libc::off_t,
  }
  let (Ok(fp_offset), Ok(fp_length)) = (libc::off_t::try_from(offset), libc::off_t::try_from(len))
  else {
    return false;
  };
  let req = Fpunchhole {
    fp_flags: 0,
    reserved: 0,
    fp_offset,
    fp_length,
  };
  // SAFETY: `file` owns a live descriptor and `req` outlives the call.
  unsafe { libc::fcntl(file.as_raw_fd(), libc::F_PUNCHHOLE, &raw const req) == 0 }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn punch_hole(_file: &File, _offset: u64, _len: u64) -> bool {
  false
}
