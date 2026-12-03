//! Compact big-endian wire codecs: an 11-byte fixed packet header plus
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
pub(crate) use data::DataHead;
pub use data::{DATA_HEAD_LEN, DataFrame, FLAG_FIN, FLAG_UNORDERED_OK, FLAG_URGENT};
pub use frame::{
  DGRAM_FRAME_OVERHEAD, FRAME_TAG_MAX, Frame, Inbound, PING_ECHO_BIT, TAG_DATA, TAG_SKIP_SEQ,
  decode_frames, decode_one, encode_frames, encode_packet,
};
pub use head::{
  FLAG_BATCH_TAIL, FLAG_ENCRYPTED, HEADER_LEN, Header, PacketKind, VER_MASK, VER_VALUE, seq_ahead,
};
pub use hello::{CAP_FEC, CAP_MTU_PROBE, CAP_MULTI_PATH, Hello, HelloAck};
