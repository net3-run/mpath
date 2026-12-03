#![cfg_attr(docsrs, feature(doc_cfg))]

//! Pure sans-I/O VT500 terminal emulator, SSP state synchronization, and adaptive input prediction.

mod bufencode;
mod cell;
mod diff;
mod error;
mod fdict;
mod grapheme;
mod grid;
mod parser;
mod predict;
mod ssp;
mod style;

pub use cell::{Cell, Color, Row, attr, shared_blank_row};
pub use diff::{
  ScrollHint, decode_apply_diff, diff_is_full_screen, encode_diff_into, encode_diff_to_vec,
  render_ansi,
};
pub use error::{Error, Result};
pub use fdict::{AnnouncementParts, DictDecoder, DictEncoder};
pub use grid::{Cursor, RowBuf, Screen, term_mode};
pub use parser::VtParser;
pub use predict::{PredictMode, PredictionEngine, StatusBanner};
pub use ssp::{
  FrameCodec, HostFrame, HostUpdate, SspClient, SspHost, UserAction, UserEvent, UserMsg,
};
pub use style::{STYLE_DEFAULT, Style, StyleTable};
