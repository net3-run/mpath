use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec_bounded,
};

use super::MAX_USER_EVENT_CNT;

/// Client-to-host user input event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserEvent {
  Key(Vec<u8>),
  Resize { col_cnt: u16, row_cnt: u16 },
}

impl Encode for UserEvent {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self {
      Self::Key(byte_li) => {
        w.u8(1)?;
        let len = u16::try_from(byte_li.len()).map_err(|_| CodecError::BufferFull)?;
        w.u16_be(len)?;
        w.buf(byte_li)
      }
      Self::Resize { col_cnt, row_cnt } => {
        w.u8(2)?;
        w.u16_be(*col_cnt)?;
        w.u16_be(*row_cnt)
      }
    }
  }
}

impl<'de> Decode<'de> for UserEvent {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      1 => {
        let len = usize::from(r.u16_be()?);
        Ok(Self::Key(r.take(len)?.to_vec()))
      }
      2 => Ok(Self::Resize {
        col_cnt: r.u16_be()?,
        row_cnt: r.u16_be()?,
      }),
      _ => Err(CodecError::Enum),
    }
  }
}

/// Client-to-host state-sync datagram carrying unacknowledged contiguous user events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserMsg {
  pub base_seq: u64,
  pub ack_host_num: u64,
  pub event_li: Vec<UserEvent>,
}

impl Encode for UserMsg {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    encode_user_msg(w, self.base_seq, self.ack_host_num, self.event_li.iter())
  }
}

/// Shared wire encoder for a [`UserMsg`] body: header followed by the bounded event list.
pub(super) fn encode_user_msg<'a, I>(
  w: &mut Writer<'_>,
  base_seq: u64,
  ack_host_num: u64,
  event_li: I,
) -> CodecResult<()>
where
  I: ExactSizeIterator<Item = &'a UserEvent>,
{
  w.u64_be(base_seq)?;
  w.u64_be(ack_host_num)?;
  if event_li.len() > MAX_USER_EVENT_CNT {
    return Err(CodecError::BufferFull);
  }
  w.varint(u64::try_from(event_li.len()).map_err(|_| CodecError::BufferFull)?)?;
  for ev in event_li {
    ev.encode(w)?;
  }
  Ok(())
}

impl<'de> Decode<'de> for UserMsg {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      base_seq: r.u64_be()?,
      ack_host_num: r.u64_be()?,
      event_li: decode_vec_bounded(r, MAX_USER_EVENT_CNT)?,
    })
  }
}
/// Action decoded by [`crate::SspHost::on_user_msg`] for the PTY driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserAction {
  Input(Vec<u8>),
  Resize { col_cnt: u16, row_cnt: u16 },
}
