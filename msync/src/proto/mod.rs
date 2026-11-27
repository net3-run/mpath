mod decode;
mod frame;
mod mux;
mod types;
mod wire;

pub use frame::SyncFrame;
pub use mux::StreamFrameMux;
pub use types::{
  ChunkSelection, ConflictPolicy, SyncEntryMeta, SyncMode, SyncPathRule, SyncRuleKind,
  TombstoneMeta,
};
pub(crate) use wire::decode_manifest_list;
pub use wire::{decode_chunk_list, encode_chunk_list, encode_manifest_list, encode_wire_frame};

/// Wire protocol version.
pub const PROTO_VERSION: u16 = 3;
/// Hard cap on a single wire frame (32 MiB).
pub(crate) const MAX_FRAME_LEN: usize = 32 * 1024 * 1024;
