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

/// Reusable datagram page with an O(1) front headroom cursor so obfuscation/framing
/// prepends and strips headers without `memmove`.
#[derive(Debug)]
pub struct SlabPage {
  buf: PooledBuf,
  head: usize,
}

impl SlabPage {
  /// Resets the cursor and initialized length to zero without releasing the arena block.
  #[inline]
  pub fn clear(&mut self) {
    self.head = 0;
    self.buf.clear();
  }

  /// Replaces the initialized contents with `src`, reusing the backing block.
  /// Oversized input is clamped to the block capacity instead of aborting, since
  /// this in-traits method cannot report an error.
  #[inline]
  pub fn copy_from(&mut self, src: &[u8]) {
    self.head = 0;
    let cap = self.buf.cap();
    let n = src.len().min(cap);
    let uninit = IoBufMut::as_uninit(&mut self.buf);
    // SAFETY: `n <= cap <= uninit.len()`; `src` is valid for `n` bytes and cannot
    // overlap the heap/arena buffer inside `self.buf`.
    unsafe {
      ptr::copy_nonoverlapping(src.as_ptr(), uninit.as_mut_ptr().cast::<u8>(), n);
      self.buf.set_len(n);
    }
  }

  /// Fallible [`Self::copy_from`]; returns `false` when `src` exceeds the page.
  #[inline]
  pub fn try_copy_from(&mut self, src: &[u8]) -> bool {
    if src.len() > self.buf.cap() {
      return false;
    }
    self.copy_from(src);
    true
  }

  /// Clamps visible initialized bytes above `head` to `len`.
  #[inline]
  pub fn truncate(&mut self, len: usize) {
    self.buf.truncate(self.head.saturating_add(len));
  }

  /// Initialized slice currently held in this page starting at `head`.
  #[must_use]
  #[inline]
  pub fn as_slice(&self) -> &[u8] {
    let raw = self.buf.as_slice();
    &raw[self.head.min(raw.len())..]
  }

  /// Mutable view over the initialized bytes in this page starting at `head`.
  #[must_use]
  #[inline]
  pub fn as_mut_slice(&mut self) -> &mut [u8] {
    let raw = self.buf.as_mut_slice();
    let off = self.head.min(raw.len());
    &mut raw[off..]
  }

  /// Exposes `min(head + len, cap) - head` writable bytes while preserving `head`.
  /// On Linux (`MAP_ANON` / `MADV_DONTNEED`) OS-mapped arena pages are guaranteed valid;
  /// on other targets or under Miri, the exposed tail is zero-initialized.
  #[inline]
  pub fn prepare_len(&mut self, len: usize) {
    let target = self.head.saturating_add(len).min(self.buf.cap());
    #[cfg(not(all(target_os = "linux", not(miri))))]
    {
      let old = self.buf.len();
      if target > old {
        IoBufMut::as_uninit(&mut self.buf)[old..target].fill(MaybeUninit::new(0));
      }
    }
    // SAFETY: On Linux non-Miri builds, `qio::buf::BufPool` backs arenas with
    // `MAP_ANON` / `MADV_DONTNEED` whose bytes are always OS-initialized; on other
    // targets and Miri, any extended tail was zero-filled above.
    unsafe { self.buf.set_len(target) };
  }

  /// Ensures `capacity()` writable bytes from offset `0` for direct non-blocking `recvfrom`/`recvmmsg`.
  #[inline]
  pub fn prepare_for_rx(&mut self) {
    self.head = 0;
    self.prepare_len(self.buf.cap());
  }

  /// Reserves `head` leading bytes for zero-copy encapsulation and exposes `payload_cap` bytes after it.
  #[inline]
  pub fn reserve_head(&mut self, head: usize, payload_cap: usize) {
    self.head = 0;
    self.prepare_len(head.saturating_add(payload_cap));
    self.head = head.min(self.buf.len());
  }

  /// Advances the front read cursor by `n` bytes in O(1) without copying.
  #[inline]
  pub fn advance(&mut self, n: usize) {
    self.head = self.head.saturating_add(n).min(self.buf.len());
  }

  /// Reclaims `n` leading headroom bytes ahead of `as_slice()` in O(1).
  #[inline]
  pub fn unadvance(&mut self, n: usize) -> bool {
    if self.head >= n {
      self.head -= n;
      true
    } else {
      false
    }
  }

  /// Current visible initialized byte count.
  #[must_use]
  #[inline]
  pub fn len(&self) -> usize {
    self.buf.len().saturating_sub(self.head)
  }

  /// True when zero initialized bytes are present past `head`.
  #[must_use]
  #[inline]
  pub fn is_empty(&self) -> bool {
    self.len() == 0
  }

  /// Remaining allocated capacity after `head`.
  #[must_use]
  #[inline]
  pub fn capacity(&self) -> usize {
    self.buf.cap().saturating_sub(self.head)
  }
}

// SAFETY: `buf` owns an arena block whose mapping address stays stable while the
// buffer or its raw token is alive; `into_raw` offsets `ptr` by `head` inside the
// initialized prefix and stores `head` inside `Raw` so `from_raw` restores identically.
unsafe impl IoBuf for SlabPage {
  type Raw = (<PooledBuf as IoBuf>::Raw, usize);

  #[inline]
  fn as_init(&self) -> &[u8] {
    self.as_slice()
  }

  #[inline]
  fn into_raw(self) -> (Self::Raw, *const u8, usize) {
    let head = self.head;
    let (raw, ptr, total_len) = IoBuf::into_raw(self.buf);
    let clamped = head.min(total_len);
    // SAFETY: `clamped <= total_len` stays inside the initialized `PooledBuf` slice.
    let shifted = unsafe { ptr.add(clamped) };
    ((raw, clamped), shifted, total_len - clamped)
  }

  #[inline]
  unsafe fn from_raw((raw, head): Self::Raw) -> Self {
    Self {
      // SAFETY: the caller passes one un-restored token produced by `into_raw` / `into_raw_mut`.
      buf: unsafe { <PooledBuf as IoBuf>::from_raw(raw) },
      head,
    }
  }
}

// SAFETY: forwards `self.head + len` to `PooledBuf`, which upholds the same invariant.
unsafe impl SetLen for SlabPage {
  #[inline]
  unsafe fn set_len(&mut self, len: usize) {
    let total = self.head.saturating_add(len);
    // SAFETY: `PooledBuf` owns `cap()` bytes and the caller guarantees initialization below `self.head + len`.
    unsafe { SetLen::set_len(&mut self.buf, total) };
  }
}

// SAFETY: exposes writable suffix `[head..cap]` of the stable `PooledBuf` arena block.
unsafe impl IoBufMut for SlabPage {
  #[inline]
  fn as_uninit(&mut self) -> &mut [MaybeUninit<u8>] {
    let uninit = IoBufMut::as_uninit(&mut self.buf);
    let off = self.head.min(uninit.len());
    &mut uninit[off..]
  }

  #[inline]
  fn buf_cap(&self) -> usize {
    self.buf.buf_cap().saturating_sub(self.head)
  }

  #[inline]
  fn into_raw_mut(self) -> (Self::Raw, *mut u8, usize) {
    let head = self.head;
    let (raw, ptr, total_cap) = IoBufMut::into_raw_mut(self.buf);
    let clamped = head.min(total_cap);
    // SAFETY: `clamped <= total_cap` stays within the writable arena block.
    let shifted = unsafe { ptr.add(clamped) };
    ((raw, clamped), shifted, total_cap - clamped)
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
  fn try_copy_from(&mut self, src: &[u8]) -> bool {
    SlabPage::try_copy_from(self, src)
  }

  #[inline]
  fn truncate(&mut self, len: usize) {
    SlabPage::truncate(self, len);
  }

  #[inline]
  fn capacity(&self) -> usize {
    SlabPage::capacity(self)
  }

  /// The backing block already holds `capacity()` bytes after `head`.
  #[inline]
  fn ensure_cap(&mut self, cap: usize) -> bool {
    self.capacity() >= cap
  }

  #[inline]
  fn headroom(&self) -> usize {
    self.head
  }

  #[inline]
  fn reserve_head(&mut self, head: usize, cap: usize) {
    SlabPage::reserve_head(self, head, cap);
  }

  #[inline]
  fn advance(&mut self, n: usize) {
    SlabPage::advance(self, n);
  }

  #[inline]
  fn unadvance(&mut self, n: usize) -> bool {
    SlabPage::unadvance(self, n)
  }

  #[inline]
  fn prepend(&mut self, prefix: &[u8]) -> bool {
    let p_len = prefix.len();
    if self.unadvance(p_len) {
      self.as_mut_slice()[..p_len].copy_from_slice(prefix);
      return true;
    }
    let old_len = self.len();
    let Some(new_len) = old_len.checked_add(p_len) else {
      return false;
    };
    if new_len > self.capacity() {
      return false;
    }
    let head = self.head;
    let uninit = IoBufMut::as_uninit(&mut self.buf);
    uninit.copy_within(head..head + old_len, head + p_len);
    // SAFETY: `p_len + old_len <= self.capacity()` was checked above,
    // `prefix` does not overlap `self.buf`, and existing bytes shifted right above.
    unsafe {
      ptr::copy_nonoverlapping(
        prefix.as_ptr(),
        uninit[head..].as_mut_ptr().cast::<u8>(),
        p_len,
      );
      self.buf.set_len(head + new_len);
    }
    true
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
      head: 0,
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
        head: 0,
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
