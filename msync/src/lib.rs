#![cfg_attr(docsrs, feature(doc_cfg))]

//! High-speed incremental multipath directory sync engine and rsync-like CLI
//! built over `qio` and `mpath`.

mod auth;
mod bootstrap;
mod catalog;
mod chunk;
mod engine;
mod error;
mod ignore;
#[cfg(feature = "cli")]
pub mod json;
mod model;
mod pipeline;
mod proto;
mod slab;
mod space;

#[cfg(feature = "cli")]
pub mod cli;
#[cfg(feature = "cli")]
pub mod runner;

pub use auth::{AuthChallenge, AuthSession, SeedPolicy, StandaloneSecretAuth, SyncAuth};
pub use bootstrap::{
  MSG_SYNC_SETUP, MSG_SYNC_SETUP_ACK, MSG_SYNC_TCP_READY, SyncSetupAck, SyncSetupReq,
  bootstrap_client_over_ctl, bootstrap_server_over_ctl, resolve_server_root,
};
pub use catalog::{CatalogEntry, SyncCatalog};
pub use chunk::{
  CHUNK_AVG_LEN, CHUNK_MAX_LEN, CHUNK_MIN_LEN, ChunkCache, ChunkMeta, DeltaPlan, DeltaStep,
  FileChunkIndex, SMALL_FILE_MAX, build_delta_plan, chunk_bytes, chunk_file_streaming,
  empty_chunk_li, verify_bytes_root, verify_chunk_digest, verify_file_root,
};
pub use engine::{
  DEFAULT_TCP_CONN_CNT, DEFAULT_UDP_PORT_CNT, MAX_TCP_CONN_CNT, MAX_UDP_PORT_CNT,
  SubscriptionSession, SyncConfig, SyncStats, bind_listener, bind_listener_addr_li, run_bidi_sync,
  run_bidi_sync_blocking, run_client_conn, run_pull, run_pull_blocking, run_push,
  run_push_blocking, serve_conn, serve_sync, serve_sync_blocking,
};
pub use error::{EXIT_OK, Error, Result};
pub use ignore::{
  DEFAULT_IGNORE_FILE, IgnoreConfig, IgnoreFilter, PART_PREFIX, STATE_DIR, ScannedFile,
  is_reserved_name, is_reserved_rel, load_ignore_rule_li, save_ignore_rule_li,
};
pub use model::{
  Area, AreaSlice, Entry, EntryFingerprint, KeyDeriver, LengthyEntry, Path, PathComponent,
  PayloadDigest, PrivateInterest, ReconciliationIndex, ReconciliationRange, SubspaceId, Summary,
  Timestamp, derive_key, payload_root, verify_tree,
};
pub use pipeline::{ComputeOutput, ComputePool, ComputeTask, build_io_runtime};
pub use proto::{
  ChunkSelection, ConflictPolicy, PROTO_VERSION, StreamFrameMux, SyncEntryMeta, SyncFrame,
  SyncMode, SyncPathRule, SyncRuleKind, TombstoneMeta, encode_manifest_list, encode_wire_frame,
};
pub use slab::{
  Compressor, PACK_BATCH_MAX, PACK_BATCH_TARGET, PackBatch, PackBatchBuilder, PackBatchEntry,
};
pub use space::{
  BaselineMap, ConflictOutcome, SyncScope, compare_lww, make_conflict_rel_path, rel_to_fs_path,
  resolve_entry, willow_to_rel_path,
};
