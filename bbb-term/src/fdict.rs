//! Per-session raw-content Zstandard dictionary shared by both ends of an SSP session.
//!
//! The host trains a small dictionary from the first few diff payloads it emits, measures on the
//! next frame that the dictionary really shrinks the output, and then announces it in-band inside
//! the SSP stream. The frame layout never changes: the existing one-byte compression tag gains
//! `ZstdDict` and `ZstdDictIntro` values, and both ends of a session always run the same `bbb`
//! build (version skew is rejected at bootstrap).
//!
//! Memory stays bounded: at most [`DICT_MAX_BYTES`] of training corpus and the same again for the
//! dictionary itself.

use std::mem;

use mzstd::{
  Compressor, DecodeLimits, DecoderConfig, Decompressor, EncoderConfig, Level,
  dictionary::{DecodeDictionary, DictionaryBuilder, DictionaryContent, PreparedDictionary},
};

use crate::ssp::MAX_PAYLOAD_BYTES;

/// Cap on the training corpus and on the dictionary handed to the peer.
pub const DICT_MAX_BYTES: usize = 16 * 1024;
/// Diffs sampled before a dictionary is built.
const TRAIN_FRAME_MAX: usize = 8;
/// Smallest corpus worth building a dictionary from.
const TRAIN_MIN_BYTES: usize = 1024;
/// The dictionary must beat plain zstd by at least this percentage to be used.
const WIN_PERCENT: usize = 92;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
  /// Collecting diff payloads.
  Training,
  /// Built, waiting for the first post-training frame to measure the gain.
  Deciding,
  /// Measured as a win; every frame may use it.
  Enabled,
  /// Measured as no win; never used again this session.
  Disabled,
}

/// Host-side trainer and dictionary encoder.
pub struct DictEncoder {
  compressor: Compressor,
  level: Level,
  train: Vec<u8>,
  train_frame_cnt: usize,
  raw: Vec<u8>,
  prepared: Option<PreparedDictionary>,
  /// Scratch for the plain-zstd half of the measurement frame.
  scratch: Vec<u8>,
  phase: Phase,
  /// Whether the peer acknowledged a frame carrying the dictionary.
  acked: bool,
}

impl Default for DictEncoder {
  fn default() -> Self {
    Self::new()
  }
}

impl DictEncoder {
  #[must_use]
  pub fn new() -> Self {
    let level = Level::try_from(1).unwrap_or_default();
    let config = EncoderConfig::default().with_level(level);
    Self {
      compressor: Compressor::new(config).unwrap_or_default(),
      level,
      train: Vec::new(),
      train_frame_cnt: 0,
      raw: Vec::new(),
      prepared: None,
      scratch: Vec::new(),
      phase: Phase::Training,
      acked: false,
    }
  }

  /// Whether the next frame should carry the dictionary bytes again.
  #[must_use]
  pub const fn should_announce(&self) -> bool {
    matches!(self.phase, Phase::Enabled) && !self.acked
  }

  /// Whether the peer already acknowledged the frame that carried the dictionary.
  #[must_use]
  pub const fn is_acked(&self) -> bool {
    self.acked
  }

  /// Records that the peer acknowledged a frame at or past the announcement.
  pub const fn mark_acked(&mut self) {
    self.acked = true;
  }

  /// Forgets the acknowledgement so the next eligible frame re-announces the dictionary.
  ///
  /// Used when the host falls back to a base that is not the frame it sent last: the peer may then
  /// have skipped the announcement and must be handed the dictionary again.
  pub const fn reset_ack(&mut self) {
    self.acked = false;
  }

  /// Feeds one diff payload and reports whether this frame should be dictionary-compressed.
  pub fn observe(&mut self, diff: &[u8]) -> bool {
    match self.phase {
      Phase::Training => {
        self.train_on(diff);
        false
      }
      Phase::Deciding => {
        let plain_len = self.compress_plain(diff);
        let mut out = mem::take(&mut self.scratch);
        let dict_len =
          Self::compress_with(&mut self.compressor, self.prepared.as_ref(), diff, &mut out);
        self.scratch = out;
        self.phase = if dict_len.saturating_mul(100) < plain_len.saturating_mul(WIN_PERCENT) {
          Phase::Enabled
        } else {
          Phase::Disabled
        };
        matches!(self.phase, Phase::Enabled)
      }
      Phase::Enabled => true,
      Phase::Disabled => false,
    }
  }

  /// Compresses `diff` without the dictionary into `out`, returning the frame length.
  ///
  /// This is the baseline the dictionary is measured against, exposed so benchmarks can report the
  /// exact saving instead of guessing it.
  pub fn plain_into(&mut self, diff: &[u8], out: &mut Vec<u8>) -> usize {
    Self::compress_with(&mut self.compressor, None, diff, out)
  }

  /// Compresses `diff` with the trained dictionary into `out`, reporting whether it was smaller
  /// than the raw diff.
  pub fn compress_into(&mut self, diff: &[u8], out: &mut Vec<u8>) -> bool {
    let len = self.compress_dict(diff, out);
    len < diff.len()
  }

  /// Writes `[u32 dictionary length][dictionary][dictionary-compressed diff]` into `out`.
  ///
  /// The announcement is never skipped for being larger than the raw diff: its whole purpose is to
  /// hand the peer the dictionary, and it stops repeating as soon as the frame is acknowledged.
  pub fn announce_into(&mut self, diff: &[u8], out: &mut Vec<u8>) -> bool {
    let mut body = mem::take(&mut self.scratch);
    let body_len = Self::compress_with(
      &mut self.compressor,
      self.prepared.as_ref(),
      diff,
      &mut body,
    );
    let ok = body_len != usize::MAX;
    if ok {
      out.clear();
      out.extend_from_slice(&(self.raw.len() as u32).to_be_bytes());
      out.extend_from_slice(&self.raw);
      out.extend_from_slice(&body[..body_len]);
    }
    self.scratch = body;
    ok
  }

  fn train_on(&mut self, diff: &[u8]) {
    if self.train.len() >= DICT_MAX_BYTES {
      self.build();
      return;
    }
    let room = DICT_MAX_BYTES - self.train.len();
    let take = diff.len().min(room);
    self.train.extend_from_slice(&diff[..take]);
    self.train_frame_cnt += 1;
    if self.train.len() >= DICT_MAX_BYTES
      || (self.train.len() >= TRAIN_MIN_BYTES && self.train_frame_cnt >= TRAIN_FRAME_MAX)
    {
      self.build();
    }
  }

  fn build(&mut self) {
    if let Ok(prepared) = DictionaryBuilder::new(&self.train)
      .with_content(DictionaryContent::Raw)
      .with_level_parameters(self.level)
      .build()
    {
      self.raw = mem::take(&mut self.train);
      self.prepared = Some(prepared);
      self.phase = Phase::Deciding;
      return;
    }
    self.phase = Phase::Disabled;
  }

  fn compress_plain(&mut self, diff: &[u8]) -> usize {
    let mut out = mem::take(&mut self.scratch);
    let len = Self::compress_with(&mut self.compressor, None, diff, &mut out);
    self.scratch = out;
    len
  }

  /// Compresses `diff` with the dictionary into `out`, returning the frame length (`usize::MAX`
  /// when the encoder rejects it).
  fn compress_dict(&mut self, diff: &[u8], out: &mut Vec<u8>) -> usize {
    let mut out_taken = mem::take(out);
    let len = Self::compress_with(
      &mut self.compressor,
      self.prepared.as_ref(),
      diff,
      &mut out_taken,
    );
    *out = out_taken;
    len
  }

  /// Compresses `diff` into `out` with or without the prepared dictionary.
  fn compress_with(
    compressor: &mut Compressor,
    prepared: Option<&PreparedDictionary>,
    diff: &[u8],
    out: &mut Vec<u8>,
  ) -> usize {
    out.clear();
    let result = match prepared {
      Some(prepared) => compressor.compress_with_dictionary_into(prepared, diff, out),
      None => compressor.compress_into(diff, out),
    };
    result.map_or(usize::MAX, |range| range.len())
  }
}

/// Dictionary and compressed-body halves split from an announcement payload.
pub type AnnouncementParts<'a> = (&'a [u8], &'a [u8]);

/// Client-side dictionary holder and decoder.
#[derive(Default)]
pub struct DictDecoder {
  decompressor: Decompressor,
  dict: Option<DecodeDictionary>,
}

impl DictDecoder {
  #[must_use]
  pub fn new() -> Self {
    let limit = MAX_PAYLOAD_BYTES as u64;
    let config = DecoderConfig::default()
      .with_limits(DecodeLimits::default().with_max_output_bytes(Some(limit)));
    Self {
      decompressor: Decompressor::new(config),
      dict: None,
    }
  }

  /// Installs the announced dictionary, replacing any previous one.
  pub fn install(&mut self, raw: &[u8]) -> bool {
    match DecodeDictionary::new(raw, DictionaryContent::Raw) {
      Ok(dict) => {
        self.dict = Some(dict);
        true
      }
      Err(_) => false,
    }
  }

  /// Decodes a dictionary-compressed frame into `out`.
  pub fn decode_into(&mut self, payload: &[u8], out: &mut Vec<u8>) -> bool {
    let Some(dict) = self.dict.as_ref() else {
      return false;
    };
    out.clear();
    self
      .decompressor
      .decompress_with_dictionary_into(dict, payload, out)
      .is_ok()
  }

  /// Splits an announcement payload into the dictionary and the compressed diff body.
  #[must_use]
  pub fn split_announcement(payload: &[u8]) -> Option<AnnouncementParts<'_>> {
    let head: [u8; 4] = payload.get(..4)?.try_into().ok()?;
    let dict_len = usize::try_from(u32::from_be_bytes(head)).ok()?;
    let rest = payload.get(4..)?;
    if dict_len == 0 || dict_len > rest.len() || dict_len > DICT_MAX_BYTES {
      return None;
    }
    Some(rest.split_at(dict_len))
  }
}
