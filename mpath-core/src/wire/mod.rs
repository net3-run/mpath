//! Compact big-endian wire codecs: a 16-byte fixed packet header plus
//! combinable frames. Decoding is zero-alloc for headers and borrows payload
//! bytes straight out of the input slice.

mod ack;
mod ctrl;
mod data;
mod frame;
mod head;
mod hello;

pub use ack::{AckFrame, NACK_MAX, SACK_MAX, SLOT_SELF, SackRange};
pub use ctrl::{CloseReason, PathProbe, SkipSeq};
pub use data::{DATA_HEAD_LEN, DataFrame, FLAG_FIN, FLAG_UNORDERED_OK, FLAG_URGENT};
pub use frame::{
  FRAME_TAG_MAX, Frame, PING_ECHO_BIT, decode_frames, decode_one, encode_frames, encode_packet,
};
pub use head::{
  FLAG_BATCH_TAIL, FLAG_ENCRYPTED, FLAG_HAS_TS, HEADER_LEN, Header, PacketKind, VER_MASK,
  VER_VALUE, seq_ahead,
};
pub use hello::{CAP_MTU_PROBE, CAP_MULTI_PATH, Hello, HelloAck};
