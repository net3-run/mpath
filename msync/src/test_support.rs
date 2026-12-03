//! `#[doc(hidden)]` re-exports for integration tests.
//!
//! Kept deliberately small and hidden from docs so production code still owns
//! the public surface. Only symbols exercised by `tests/` live here.

/// Re-exported for the stalled-signature retry regression test.
pub use crate::engine::common::ctx::stalled_sig_retry_li;
pub use crate::{
  cache_store::{
    Replay, Wal, blob_key, blob_path, read_blob, sync_file_all_durable, sync_file_durable,
    write_atomic, write_blob,
  },
  engine::common::{
    MAX_EAGER_RETRY_CNT, PendingSig, StalledRetry, load_local_state, save_local_state,
    selection_index_li,
    tx_sched::{MIN_TX_BACKLOG_BYTE, TxScheduler, send_queue_limit},
  },
  ignore::{
    glob::{Gitignore, chain_ignored, eval_chain, path_match, seg_match},
    metadata_mtime_ns,
  },
  state::{STATE_TAIL_LEN, StateLock, open_state, seal_state},
};
