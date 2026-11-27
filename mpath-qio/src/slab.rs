use std::{mem::MaybeUninit, ptr, rc::Rc};

use mpath_link::OwnedBuf;
use qio::{
  buf::{BufPool, IoBuf, IoBufMut, PoolCfg, PooledBuf, SetLen, SizeClass},
  net::try_current_net_core,
};

/// Default preallocated capacity per slab page (covers 1500B MTU + headers + alignment).
pub const SLAB_CAP: usize = SizeClass::K2.block_size();
/// Maximum pre-warmed pages touched at pool creation.
const POOL_PREALLOC_MAX: usize = 256;

/// Reusable datagram page owned cleanly across `qio` completion submissions.
#[derive(Debug)]
#[repr(transparent)]
pub struct SlabPage {
  buf: PooledBuf,
}

impl SlabPage {
  /// Resets the initialized length to zero without releasing the arena block.
  #[inline]
  pub fn clear(&mut self) {
    self.buf.clear();
  }

  /// Replaces the initialized contents with `src`, reusing the backing block.
  #[inline]
  pub fn copy_from(&mut self, src: &[u8]) {
    let n = src.len();
    let cap = self.buf.cap();
    assert!(
      n <= cap,
      "SlabPage copy_from ({n}) exceeds capacity ({cap})"
    );
    let uninit = IoBufMut::as_uninit(&mut self.buf);
    // SAFETY: `n <= cap <= uninit.len()` was asserted above; `src` is valid for
    // `n` bytes and cannot overlap the heap/arena buffer inside `self.buf`.
    unsafe {
      ptr::copy_nonoverlapping(src.as_ptr(), uninit.as_mut_ptr().cast::<u8>(), n);
      self.buf.set_len(n);
    }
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
    self.buf.as_slice()
  }

  /// Mutable view over the initialized bytes in this page.
  #[must_use]
  #[inline]
  pub fn as_mut_slice(&mut self) -> &mut [u8] {
    self.buf.as_mut_slice()
  }

  /// Exposes `min(len, cap)` writable bytes in this block.
  /// On Linux (`MAP_ANON` / `MADV_DONTNEED`) OS-mapped arena pages are guaranteed valid;
  /// on other targets or under Miri, the exposed tail is zero-initialized.
  #[inline]
  pub fn prepare_len(&mut self, len: usize) {
    let clamped = len.min(self.buf.cap());
    #[cfg(not(all(target_os = "linux", not(miri))))]
    {
      let old = self.buf.len();
      if clamped > old {
        IoBufMut::as_uninit(&mut self.buf)[old..clamped].fill(MaybeUninit::new(0));
      }
    }
    // SAFETY: On Linux non-Miri builds, `qio::buf::BufPool` backs arenas with
    // `MAP_ANON` / `MADV_DONTNEED` whose bytes are always OS-initialized; on other
    // targets and Miri, any extended tail was zero-filled above.
    unsafe { self.buf.set_len(clamped) };
  }

  /// Ensures `capacity()` writable bytes for direct non-blocking `recvfrom`/`recvmmsg`.
  #[inline]
  pub fn prepare_for_rx(&mut self) {
    self.prepare_len(self.buf.cap());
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

  /// Allocated capacity of the underlying block.
  #[must_use]
  #[inline]
  pub fn capacity(&self) -> usize {
    self.buf.cap()
  }
}

// SAFETY: `buf` owns an arena block whose mapping address stays stable while the
// buffer or its raw token is alive; `as_init`, `into_raw`, and `from_raw` defer directly
// to `qio::buf::PooledBuf`.
unsafe impl IoBuf for SlabPage {
  type Raw = <PooledBuf as IoBuf>::Raw;

  #[inline]
  fn as_init(&self) -> &[u8] {
    self.buf.as_init()
  }

  #[inline]
  fn into_raw(self) -> (Self::Raw, *const u8, usize) {
    IoBuf::into_raw(self.buf)
  }

  #[inline]
  unsafe fn from_raw(raw: Self::Raw) -> Self {
    Self {
      // SAFETY: the caller passes one un-restored token produced by `into_raw` / `into_raw_mut`.
      buf: unsafe { <PooledBuf as IoBuf>::from_raw(raw) },
    }
  }
}

// SAFETY: forwards `set_len` to `PooledBuf`, which upholds the same invariant.
unsafe impl SetLen for SlabPage {
  #[inline]
  unsafe fn set_len(&mut self, len: usize) {
    // SAFETY: `PooledBuf` owns `cap()` bytes and the caller guarantees initialization below `len`.
    unsafe { SetLen::set_len(&mut self.buf, len) };
  }
}

// SAFETY: forwards `as_uninit`, `buf_cap`, and `into_raw_mut` directly to `PooledBuf`.
unsafe impl IoBufMut for SlabPage {
  #[inline]
  fn as_uninit(&mut self) -> &mut [MaybeUninit<u8>] {
    IoBufMut::as_uninit(&mut self.buf)
  }

  #[inline]
  fn buf_cap(&self) -> usize {
    self.buf.buf_cap()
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

  /// The backing block already holds `capacity()` bytes, so no growth is needed.
  #[inline]
  fn ensure_cap(&mut self, cap: usize) -> bool {
    self.capacity() >= cap
  }

  #[inline]
  fn prepend(&mut self, prefix: &[u8]) {
    let old_len = self.len();
    let p_len = prefix.len();
    let new_len = old_len
      .checked_add(p_len)
      .expect("SlabPage prepend length overflow");
    assert!(
      new_len <= self.capacity(),
      "SlabPage prepend ({new_len}) exceeds capacity ({})",
      self.capacity()
    );
    let uninit = IoBufMut::as_uninit(&mut self.buf);
    uninit.copy_within(0..old_len, p_len);
    // SAFETY: `p_len + old_len <= self.capacity() == uninit.len()` was asserted
    // above, `prefix` does not overlap `self.buf`, and `p_len..new_len` was shifted above.
    unsafe {
      ptr::copy_nonoverlapping(prefix.as_ptr(), uninit.as_mut_ptr().cast::<u8>(), p_len);
      self.buf.set_len(new_len);
    }
  }
}

/// Thread-local slab page pool sharing `qio`'s 1 Hz-reclaimed core `BufPool` when active.
pub struct LocalSlabPool {
  pool: Rc<BufPool>,
}

impl LocalSlabPool {
  /// Connects to `current_net_core().shared_pool()` when inside a `qio` runtime,
  /// otherwise builds an arena-backed fallback pool pre-warming `prealloc` pages.
  #[must_use]
  pub fn new(prealloc: usize) -> Self {
    let pool = if let Some(core) = try_current_net_core() {
      core.shared_pool()
    } else {
      Rc::new(BufPool::with_cfg(
        PoolCfg::new().with_min_keep_arena(1).with_idle_tick_min(2),
      ))
    };
    if prealloc > 0 && pool.live_block_cnt(SizeClass::K2) == 0 {
      let warm_cnt = prealloc.min(POOL_PREALLOC_MAX);
      let mut warm = Vec::with_capacity(warm_cnt);
      for _ in 0..warm_cnt {
        warm.push(pool.alloc(SizeClass::K2));
      }
      drop(warm);
    }
    Self { pool }
  }

  /// Checks out a zero-length `SLAB_CAP` (2 KiB) page from the arena bitmap.
  #[must_use]
  #[inline]
  pub fn take(&self) -> SlabPage {
    SlabPage {
      buf: self.pool.alloc(SizeClass::K2),
    }
  }

  /// Checks out the smallest arena page covering `cap` bytes.
  #[must_use]
  #[inline]
  pub fn take_for(&self, cap: usize) -> Option<SlabPage> {
    if cap <= SLAB_CAP {
      Some(self.take())
    } else {
      SizeClass::for_size(cap).map(|class| SlabPage {
        buf: self.pool.alloc(class),
      })
    }
  }

  /// Returns `page` to its arena immediately on drop.
  #[inline]
  pub fn put(&self, page: SlabPage) {
    drop(page);
  }

  /// Advises the OS to reclaim idle physical pages above `min_keep_arena`.
  pub fn trim_idle_rss(&self, now_ns: u64) -> usize {
    self.pool.trim_idle_rss(now_ns)
  }

  /// Count of checked-out `SizeClass::K2` blocks currently alive.
  #[must_use]
  #[inline]
  pub fn live_block_cnt(&self) -> usize {
    self.pool.live_block_cnt(SizeClass::K2)
  }

  /// Total virtual bytes currently mapped by the underlying arena pool.
  #[must_use]
  #[inline]
  pub fn mapped_byte_cnt(&self) -> usize {
    self.pool.mapped_byte_cnt()
  }
}
