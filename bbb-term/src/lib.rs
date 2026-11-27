#![cfg_attr(docsrs, feature(doc_cfg))]

//! Pure sans-I/O VT500 terminal emulator, SSP state synchronization, and adaptive input prediction.

mod cell;
mod diff;
mod error;
mod grid;
mod parser;
mod predict;
mod ssp;

pub use cell::{Cell, Color, Row, attr, shared_blank_row};
pub use diff::{
  FrameDiff, RowPatch, ScrollHint, apply_diff, decode_apply_diff, diff_is_full_screen, diff_screen,
  encode_diff_into, render_ansi,
};
pub use error::{Error, Result};
pub use grid::{Cursor, RowBuf, Screen, term_mode};
pub use parser::VtParser;
pub use predict::{PredictMode, PredictionEngine, StatusBanner};
pub use ssp::{HostFrame, HostUpdate, SspClient, SspHost, UserAction, UserEvent, UserMsg};
