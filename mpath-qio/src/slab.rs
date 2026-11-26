use std::mem::MaybeUninit;

use mpath_link::OwnedBuf;
use qio::buf::{IoBuf, IoBufMut, SetLen};

/// Default preallocated capacity per slab page (covers 1500B MTU + headers + alignment).
pub const SLAB_CAP: usize = 2048;
/// Maximum idle pages retained per single-threaded `LocalSlabPool`.
const POOL_CAP_MAX: usize = 1024;
/// Ceiling above which oversized pages are dropped rather than retained in the pool.
const RETAIN_CAP_MAX: usize = SLAB_CAP * 2;

/// Reusable datagram page owned cleanly across `qio` completion submissions.
#[derive(Debug)]
pub struct SlabPage {
  buf: Vec<u8>,
}

impl SlabPage {
  /// Allocates a new zero-length page backed by `SLAB_CAP` bytes.
  #[must_use]
  pub fn new() -> Self {
    Self {
      buf: Vec::with_capacity(SLAB_CAP),
    }
  }

  /// Resets the initialized length to zero without releasing capacity.
  #[inline]
  pub fn clear(&mut self) {
    self.buf.clear();
  }

  /// Replaces the initialized contents with `src`, reusing the backing allocation.
  #[inline]
  pub fn copy_from(&mut self, src: &[u8]) {
    self.buf.clear();
    self.buf.extend_from_slice(src);
  }

  /// Clamps initialized bytes to `len` when `len < self.len()`.
  #[inline]
  pub fn truncate(&mut self, len: usize) {
    self.buf.truncate(len);
  }

  /// Initialized slice currently held in this page.
  #[must_use]
  #[inline]
  pub fn as_slice(&self) -> &[u8] {
    &self.buf
  }

  /// Mutable view over the initialized bytes in this page.
  #[must_use]
  #[inline]
  pub fn as_mut_slice(&mut self) -> &mut [u8] {
    &mut self.buf
  }

  /// Ensures `SLAB_CAP` writable bytes for direct non-blocking `recvfrom`/`recvmmsg`.
  #[inline]
  pub fn prepare_for_rx(&mut self) {
    self.buf.resize(SLAB_CAP, 0);
  }

  /// Current initialized byte count.
  #[must_use]
  #[inline]
  pub fn len(&self) -> usize {
    self.buf.len()
  }

  /// True when zero initialized bytes are present.
  #[must_use]
  #[inline]
  pub fn is_empty(&self) -> bool {
    self.buf.is_empty()
  }

  /// Allocated capacity of the underlying buffer.
  #[must_use]
  #[inline]
  pub fn capacity(&self) -> usize {
    self.buf.capacity()
  }
}

impl Default for SlabPage {
  fn default() -> Self {
    Self::new()
  }
}

// SAFETY: `buf` owns a heap allocation whose data address stays stable while
// the page is alive, `as_init` exposes exactly the initialized prefix, and the
// raw triple is the one `Vec<u8>` itself produces.
unsafe impl IoBuf for SlabPage {
  type Raw = <Vec<u8> as IoBuf>::Raw;

  #[inline]
  fn as_init(&self) -> &[u8] {
    self.buf.as_init()
  }

  #[inline]
  fn into_raw(self) -> (Self::Raw, *const u8, usize) {
    let len = self.buf.len();
    // Decomposition moves the whole vector into `Raw`, which keeps the
    // allocation alive until `from_raw` restores it.
    let (raw, ptr, _cap) = IoBufMut::into_raw_mut(self.buf);
    (raw, ptr.cast_const(), len)
  }

  #[inline]
  unsafe fn from_raw(raw: Self::Raw) -> Self {
    // SAFETY: the caller passes one un-restored token produced by the
    // decomposition above, so the vector is rebuilt over the same allocation.
    Self {
      buf: unsafe { <Vec<u8> as IoBuf>::from_raw(raw) },
    }
  }
}

// SAFETY: `set_len` only forwards to `Vec<u8>`, whose contract requires the same
// conditions the caller already guarantees for this page.
unsafe impl SetLen for SlabPage {
  #[inline]
  unsafe fn set_len(&mut self, len: usize) {
    // SAFETY: the vector owns `capacity()` bytes and the caller guarantees that
    // every byte below `len` is initialized.
    unsafe { self.buf.set_len(len) };
  }
}

// SAFETY: `as_uninit` exposes exactly the `0..capacity` region of the vector,
// `buf_cap` reports the same capacity, and `into_raw_mut` moves the whole
// owning vector into the token while the data address stays stable.
unsafe impl IoBufMut for SlabPage {
  #[inline]
  fn as_uninit(&mut self) -> &mut [MaybeUninit<u8>] {
    IoBufMut::as_uninit(&mut self.buf)
  }

  #[inline]
  fn buf_cap(&self) -> usize {
    self.buf.capacity()
  }

  #[inline]
  fn into_raw_mut(self) -> (Self::Raw, *mut u8, usize) {
    IoBufMut::into_raw_mut(self.buf)
  }
}

impl OwnedBuf for SlabPage {
  #[inline]
  fn as_slice(&self) -> &[u8] {
    SlabPage::as_slice(self)
  }

  #[inline]
  fn as_mut_slice(&mut self) -> &mut [u8] {
    SlabPage::as_mut_slice(self)
  }

  #[inline]
  fn clear(&mut self) {
    SlabPage::clear(self);
  }

  #[inline]
  fn copy_from(&mut self, src: &[u8]) {
    SlabPage::copy_from(self, src);
  }

  #[inline]
  fn truncate(&mut self, len: usize) {
    SlabPage::truncate(self, len);
  }

  #[inline]
  fn capacity(&self) -> usize {
    SlabPage::capacity(self)
  }

  /// The backing vector already holds `capacity()` bytes, so no growth is needed.
  #[inline]
  fn ensure_cap(&mut self, cap: usize) -> bool {
    self.capacity() >= cap
  }

  #[inline]
  fn prepend(&mut self, prefix: &[u8]) {
    OwnedBuf::prepend(&mut self.buf, prefix);
  }
}

/// Thread-local slab page pool avoiding steady-state heap allocations in the reactor.
pub struct LocalSlabPool {
  free_li: Vec<SlabPage>,
  alloc_cnt: usize,
}

impl LocalSlabPool {
  /// Builds a pool pre-seeded with `prealloc` pages (clamped to `POOL_CAP_MAX`).
  #[must_use]
  pub fn new(prealloc: usize) -> Self {
    let seed = prealloc.min(POOL_CAP_MAX);
    let mut free_li = Vec::with_capacity(seed);
    for _ in 0..seed {
      free_li.push(SlabPage::new());
    }
    Self {
      free_li,
      alloc_cnt: seed,
    }
  }

  /// Checks out a clean page, allocating one only when the free list is empty.
  #[inline]
  pub fn take(&mut self) -> SlabPage {
    match self.free_li.pop() {
      Some(mut page) => {
        page.clear();
        page
      }
      None => {
        self.alloc_cnt = self.alloc_cnt.saturating_add(1);
        SlabPage::new()
      }
    }
  }

  /// Returns `page` to the pool unless the pool is full or the page grew too large.
  #[inline]
  pub fn put(&mut self, mut page: SlabPage) {
    page.clear();
    if self.free_li.len() < POOL_CAP_MAX && page.capacity() <= RETAIN_CAP_MAX {
      self.free_li.push(page);
    }
  }

  /// Releases excess idle pages above `keep` to bound peak RSS after traffic bursts.
  pub fn shrink_to(&mut self, keep: usize) {
    if self.free_li.len() > keep {
      self.free_li.truncate(keep);
      self.free_li.shrink_to(keep);
    }
  }

  /// Number of idle pages currently available in the free list.
  #[must_use]
  #[inline]
  pub fn free_len(&self) -> usize {
    self.free_li.len()
  }

  /// Total pages allocated by this pool over its lifetime.
  #[must_use]
  #[inline]
  pub const fn alloc_cnt(&self) -> usize {
    self.alloc_cnt
  }
}
