use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

use super::MAX_PAYLOAD_BYTES;

/// Compression tag carried by every host frame in its existing one-byte field.
///
/// Both ends of a session run the same `bbb` build (version skew is rejected at the bootstrap in
/// `bbb/src/proto.rs`), so the tag may grow new values without changing the frame layout: the
/// dictionary is negotiated per session and announced in-band by [`FrameCodec::ZstdDictIntro`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameCodec {
  /// Diff payload as-is.
  Raw = 0,
  /// Plain zstd frame.
  Zstd = 1,
  /// Zstd frame compressed with the session dictionary.
  ZstdDict = 2,
  /// Session dictionary announcement: `[u32 length][dictionary][ZstdDict diff]`.
  ZstdDictIntro = 3,
}

impl FrameCodec {
  #[must_use]
  pub const fn from_tag(tag: u8) -> Option<Self> {
    match tag {
      0 => Some(Self::Raw),
      1 => Some(Self::Zstd),
      2 => Some(Self::ZstdDict),
      3 => Some(Self::ZstdDictIntro),
      _ => None,
    }
  }

  #[must_use]
  pub const fn tag(self) -> u8 {
    self as u8
  }
}

/// Host-to-client state-sync frame (before fragmentation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostFrame {
  pub new_num: u64,
  pub old_num: u64,
  pub throwaway_num: u64,
  pub echo_ack: u64,
  pub exit_code: Option<i32>,
  pub codec: FrameCodec,
  pub diff_payload: Vec<u8>,
}

pub(super) struct HostFrameRef<'a> {
  pub(super) new_num: u64,
  pub(super) old_num: u64,
  pub(super) throwaway_num: u64,
  pub(super) echo_ack: u64,
  pub(super) exit_code: Option<i32>,
  pub(super) codec: FrameCodec,
  pub(super) diff_payload: &'a [u8],
}

pub(super) fn write_host_frame(w: &mut Writer<'_>, frame: &HostFrameRef<'_>) -> CodecResult<()> {
  w.u64_be(frame.new_num)?;
  w.u64_be(frame.old_num)?;
  w.u64_be(frame.throwaway_num)?;
  w.u64_be(frame.echo_ack)?;
  match frame.exit_code {
    Some(code) => {
      w.u8(1)?;
      w.i32_be(code)?;
    }
    None => w.u8(0)?,
  }
  w.u8(frame.codec.tag())?;
  let len = u32::try_from(frame.diff_payload.len()).map_err(|_| CodecError::BufferFull)?;
  w.u32_be(len)?;
  w.buf(frame.diff_payload)
}

pub(super) fn decode_host_frame_ref<'de>(r: &mut Reader<'de>) -> CodecResult<HostFrameRef<'de>> {
  let new_num = r.u64_be()?;
  let old_num = r.u64_be()?;
  let throwaway_num = r.u64_be()?;
  let echo_ack = r.u64_be()?;
  let exit_code = match r.u8()? {
    0 => None,
    1 => Some(r.i32_be()?),
    _ => return Err(CodecError::Enum),
  };
  let codec = FrameCodec::from_tag(r.u8()?).ok_or(CodecError::Enum)?;
  let len = usize::try_from(r.u32_be()?).map_err(|_| CodecError::Truncated)?;
  if len > MAX_PAYLOAD_BYTES {
    return Err(CodecError::Truncated);
  }
  let diff_payload = r.take(len)?;
  Ok(HostFrameRef {
    new_num,
    old_num,
    throwaway_num,
    echo_ack,
    exit_code,
    codec,
    diff_payload,
  })
}

impl Encode for HostFrame {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    let frame_ref = HostFrameRef {
      new_num: self.new_num,
      old_num: self.old_num,
      throwaway_num: self.throwaway_num,
      echo_ack: self.echo_ack,
      exit_code: self.exit_code,
      codec: self.codec,
      diff_payload: &self.diff_payload,
    };
    write_host_frame(w, &frame_ref)
  }
}

impl<'de> Decode<'de> for HostFrame {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let raw = decode_host_frame_ref(r)?;
    Ok(Self {
      new_num: raw.new_num,
      old_num: raw.old_num,
      throwaway_num: raw.throwaway_num,
      echo_ack: raw.echo_ack,
      exit_code: raw.exit_code,
      codec: raw.codec,
      diff_payload: raw.diff_payload.to_vec(),
    })
  }
}
