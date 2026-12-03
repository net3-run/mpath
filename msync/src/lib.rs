#![cfg_attr(docsrs, feature(doc_cfg))]

//! High-speed incremental multipath directory sync engine and rsync-like CLI
//! built over `hio` and `mpath`.

mod auth;
mod bootstrap;
mod cache_store;
mod catalog;
mod chunk;
mod engine;
mod error;
mod gear;
mod ignore;
#[cfg(feature = "cli")]
pub mod json;
mod model;
mod pipeline;
#[doc(hidden)]
pub mod progress_fmt;
mod proto;
mod security;
mod slab;
mod space;
mod state;

#[doc(hidden)]
pub mod test_support;

#[cfg(feature = "cli")]
pub mod cli;
#[cfg(feature = "cli")]
pub mod runner;

pub use auth::{AuthSession, SeedPolicy, StandaloneSecretAuth, SyncAuth};
pub use bootstrap::{
  SyncSetupReq, bootstrap_client_over_ctl, bootstrap_server_over_ctl, resolve_server_root,
};
pub use cache_store::GcStats;
pub use catalog::{CatalogEntry, ScanMerge, SyncCatalog};
pub use chunk::{
  CHUNK_HARD_MAX, ChunkCache, ChunkMeta, FileChunkIndex, adaptive_chunk_spec, chunk_bytes,
  chunk_bytes_with_avg, chunk_digest, chunk_file_streaming, chunk_file_with_avg, chunk_offset_li,
  empty_chunk_li, hash_file_blake3, verify_file_blake3,
};
pub use engine::{
  SubscriptionSession, SyncConfig, SyncStats, bind_listener, bind_listener_addr_li, run_bidi_sync,
  run_bidi_sync_blocking, run_pull, run_pull_blocking, run_push, run_push_blocking, serve_conn,
  serve_sync,
};
pub use error::{EXIT_OK, Error, Result};
pub use ignore::{is_reserved_name, load_ignore_rule_li, save_ignore_rule_li};
pub use model::{
  AreaSlice, Entry, LengthyEntry, Path, PayloadDigest, ReconciliationIndex, ReconciliationRange,
  SubspaceId, Summary, Timestamp, payload_root,
};
pub use pipeline::{ComputeOutput, ComputePool, ComputeTask, build_io_runtime};
pub use proto::{
  ChunkSelection, ConflictPolicy, PROTO_VERSION, StreamFrameMux, SyncEntryMeta, SyncFrame,
  SyncMode, SyncPathRule, SyncRuleKind, decode_chunk_list, encode_chunk_list, encode_manifest_list,
  encode_wire_frame,
};
pub use security::SessionKey;
pub use slab::{Compressor, PACK_BATCH_MAX, PackBatch};
pub use space::{BaselineMap, rel_to_fs_path};
