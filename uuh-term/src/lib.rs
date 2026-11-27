#![cfg_attr(docsrs, feature(doc_cfg))]

//! Pure sans-I/O VT500 terminal emulator, SSP state synchronization, and adaptive input prediction.

mod cell;
mod diff;
mod error;
mod grid;
mod parser;
mod predict;
mod ssp;

pub use cell::{Cell, Color, Row, attr};
pub use diff::{FrameDiff, RowPatch, ScrollHint, apply_diff, diff_screen, render_ansi};
pub use error::{Error, Result};
pub use grid::{Cursor, Screen, term_mode};
pub use parser::VtParser;
pub use predict::{PredictMode, PredictionEngine, StatusBanner};
pub use ssp::{HostFrame, HostUpdate, SspClient, SspHost, UserAction, UserEvent, UserMsg};
