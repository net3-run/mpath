//! `BytesMut` adapter for the hio buffer traits.
//!
//! `hio_buf` dropped its optional `bytes` integration, but the mux and framed
//! TCP carrier hand receive frames on as `BytesMut` so callers can split and
//! freeze them without copying. This wrapper keeps that zero-copy path while
//! satisfying the address-stable `IoBuf`/`IoBufMut` contracts.

use std::{mem::MaybeUninit, slice::from_raw_parts_mut};

use bytes::BytesMut;
use hio::buf::{IoBuf, IoBufMut, SetLen};

/// Mutable `BytesMut` handle that a hio driver may fill directly.
#[repr(transparent)]
#[derive(Debug, Default)]
pub(crate) struct BytesBufMut(BytesMut);

impl BytesBufMut {
  /// Wraps an existing mutable byte handle.
  #[inline]
  pub(crate) fn new(inner: BytesMut) -> Self {
    Self(inner)
  }

  /// Allocates `cap` bytes of capacity with no visible byte.
  #[inline]
  pub(crate) fn with_cap(cap: usize) -> Self {
    Self(BytesMut::with_capacity(cap))
  }

  /// Returns the wrapped mutable handle.
  #[inline]
  pub(crate) fn into_inner(self) -> BytesMut {
    self.0
  }

  /// Borrows the wrapped handle.
  #[inline]
  pub(crate) fn as_inner(&self) -> &BytesMut {
    &self.0
  }

  /// Returns the writable base address and the whole capacity.
  ///
  /// The visible length is temporarily zeroed so `spare_capacity_mut` exposes
  /// the whole `0..cap` range instead of only the initialized prefix.
  fn uninit_ptr_cap(&mut self) -> (*mut MaybeUninit<u8>, usize) {
    let old_len = self.0.len();
    let cap = self.0.capacity();
    // SAFETY: zero never exceeds the capacity, and shrinking the visible
    // prefix deinitializes no byte.
    unsafe { self.0.set_len(0) };
    let head = self.0.spare_capacity_mut().as_mut_ptr();
    // SAFETY: the original prefix was initialized and was never deinitialized.
    unsafe { self.0.set_len(old_len) };
    (head, cap)
  }
}

// SAFETY: `BytesMut` owns an allocation whose address stays stable across
// moves, so the pointer outlives the token, and `from_raw` rebuilds exactly
// that handle.
unsafe impl IoBuf for BytesBufMut {
  type Raw = BytesMut;

  #[inline]
  fn as_init(&self) -> &[u8] {
    self.0.as_ref()
  }

  #[inline]
  fn into_raw(self) -> (Self::Raw, *const u8, usize) {
    let head = self.0.as_ptr();
    let len = self.0.len();
    (self.0, head, len)
  }

  /// # Safety
  /// Inherits the contract of the corresponding trait method.
  #[inline]
  unsafe fn from_raw(raw: Self::Raw) -> Self {
    Self(raw)
  }
}

// SAFETY: the visible prefix may be any length up to the capacity that the
// caller has initialized.
unsafe impl SetLen for BytesBufMut {
  /// # Safety
  /// Inherits the contract of the corresponding trait method.
  #[inline]
  unsafe fn set_len(&mut self, len: usize) {
    // SAFETY: the caller guarantees `len` fits the capacity and that every
    // byte below it is initialized.
    unsafe { self.0.set_len(len) };
  }
}

// SAFETY: `as_uninit` and `into_raw_mut` expose the whole capacity through
// `uninit_ptr_cap`, and `into_raw_mut` moves the whole owner into the token.
unsafe impl IoBufMut for BytesBufMut {
  #[inline]
  unsafe fn as_uninit(&mut self) -> &mut [MaybeUninit<u8>] {
    let (head, cap) = self.uninit_ptr_cap();
    // SAFETY: `head` carries `0..cap` provenance over the live allocation.
    unsafe { from_raw_parts_mut(head, cap) }
  }

  #[inline]
  fn buf_cap(&self) -> usize {
    self.0.capacity()
  }

  #[inline]
  fn into_raw_mut(self) -> (Self::Raw, *mut u8, usize) {
    let mut me = self;
    let (head, cap) = me.uninit_ptr_cap();
    (me.0, head.cast::<u8>(), cap)
  }
}
