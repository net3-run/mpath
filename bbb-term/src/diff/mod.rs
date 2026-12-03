use mpath_codec::{Decode, Encode, Reader, Result as CodecResult, Writer};

mod ansi;
mod decode;
mod encode;
mod render;
mod scroll;

pub use decode::decode_apply_diff;
pub use encode::{diff_is_full_screen, encode_diff_into, encode_diff_to_vec};
pub use render::render_ansi;
use scroll::{cell_equal_with, detect_scroll, row_equal_rc, row_equal_with, scrolled_prev_row};

pub(super) const MAX_ROW_RUN: usize = 4096;

pub(super) const MAX_PATCH_ROW: usize = 2048;
pub(super) const MAX_OSC_BATCH: usize = 16;
pub(super) const MAX_OSC_ITEM_LEN: usize = 128 * 1024;
pub(super) const STACK_SCROLL_ROW_CNT: usize = 256;

pub(super) const HDR_FULL: u16 = 1 << 0;
pub(super) const HDR_CURSOR_POS: u16 = 1 << 1;
pub(super) const HDR_CURSOR_STYLE: u16 = 1 << 2;
pub(super) const HDR_MODES: u16 = 1 << 3;
pub(super) const HDR_BELL: u16 = 1 << 4;
pub(super) const HDR_TITLE: u16 = 1 << 5;
pub(super) const HDR_OSC: u16 = 1 << 6;
pub(super) const HDR_SCROLL: u16 = 1 << 7;
pub(super) const HDR_ROWS: u16 = 1 << 8;
pub(super) const HDR_WRAP_PENDING: u16 = 1 << 9;

pub(super) const ROW_BLANK: u8 = 1 << 0;
pub(super) const ROW_WRAPPED: u8 = 1 << 1;
pub(super) const ROW_SPARSE: u8 = 1 << 2;
pub(super) const ROW_CLEAR_TAIL: u8 = 1 << 3;

pub(super) const RUN_TEXT: u8 = 1 << 7;
pub(super) const RUN_FG: u8 = 1 << 6;
pub(super) const RUN_BG: u8 = 1 << 5;
pub(super) const RUN_ATTR: u8 = 1 << 4;
pub(super) const RUN_UL: u8 = 1 << 3;

/// Optional scroll hint indicating vertical shift (`delta > 0` up, `delta < 0` down)
/// inside inclusive row margins `[top..=bottom]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollHint {
  pub top: u16,
  pub bottom: u16,
  pub delta: i16,
}

impl Encode for ScrollHint {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u16_be(self.top)?;
    w.u16_be(self.bottom)?;
    w.i16_be(self.delta)
  }
}

impl<'de> Decode<'de> for ScrollHint {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      top: r.u16_be()?,
      bottom: r.u16_be()?,
      delta: r.i16_be()?,
    })
  }
}
