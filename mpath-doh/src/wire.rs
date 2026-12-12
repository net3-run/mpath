//! RFC 1035 query encoding for record types the hio resolver does not emit.

use hio::buf::LocalBufMut;
use hio_dns::DnsError;

const HEADER_LEN: usize = 12;
const TYPE_TXT: u16 = 16;
const CLASS_IN: u16 = 1;
const FLAG_RD: u16 = 0x0100;
const EDNS_OPT_LEN: usize = 11;
const EDNS_UDP_SIZE: u16 = 1232;
const MAX_LABEL_LEN: usize = 63;
const MAX_NAME_LEN: usize = 253;

/// Writes one recursive `TXT` query with an EDNS0 `OPT` record into `buf`.
///
/// `hio_dns` only encodes address record types, but the DoH resolver needs
/// text lookups, so this mirrors its wire layout for the text type. `host`
/// must already be normalized; one trailing dot is ignored.
pub(super) fn encode_txt_query(
  buf: &mut LocalBufMut,
  id: u16,
  host: &str,
) -> Result<usize, DnsError> {
  let name = host.strip_suffix('.').unwrap_or(host);
  let start = buf.len();
  let mut head = [0u8; HEADER_LEN];
  head[0..2].copy_from_slice(&id.to_be_bytes());
  head[2..4].copy_from_slice(&FLAG_RD.to_be_bytes());
  head[4..6].copy_from_slice(&1u16.to_be_bytes());
  // One additional record: the EDNS0 OPT pseudo-RR.
  head[10..12].copy_from_slice(&1u16.to_be_bytes());
  buf.put_slice(&head);

  let mut wire_len = 1usize;
  for label in name.split('.') {
    let len = label.len();
    if len == 0 || len > MAX_LABEL_LEN {
      return Err(DnsError::InvalidName);
    }
    wire_len += 1 + len;
    if wire_len > MAX_NAME_LEN {
      return Err(DnsError::InvalidName);
    }
    buf.put_u8(u8::try_from(len).map_err(|_| DnsError::InvalidName)?);
    buf.put_slice(label.as_bytes());
  }
  buf.put_u8(0);
  buf.put_slice(&TYPE_TXT.to_be_bytes());
  buf.put_slice(&CLASS_IN.to_be_bytes());

  // OPT: root name, type 41, advertised UDP payload size, zero TTL, no data.
  buf.put_u8(0);
  buf.put_slice(&41u16.to_be_bytes());
  buf.put_slice(&EDNS_UDP_SIZE.to_be_bytes());
  buf.put_slice(&[0u8; 4]);
  buf.put_slice(&0u16.to_be_bytes());

  debug_assert_eq!(buf.len() - start, HEADER_LEN + wire_len + 4 + EDNS_OPT_LEN);
  Ok(buf.len() - start)
}
