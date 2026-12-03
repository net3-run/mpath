//! Stream and path management for [`super::MpSession`].
//!
//! `path` owns the path table lifecycle, `tx` the transmit-side stream queues,
//! and `rx` receive-side reassembly plus stream retirement.

mod path;
mod rx;
mod tx;

pub(crate) use rx::RxFrag;
