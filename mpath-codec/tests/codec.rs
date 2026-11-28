use aok::{OK, Void};
use mpath_codec::{
  Decode, Encode, Error, Reader, Writer, decode_exact, decode_vec_bounded, encode_slice,
  encode_to_vec, encode_u32_framed,
  varint::{QUIC_MAX, decode_quic, encode_quic, quic_len},
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn primitive_and_varint_roundtrip() -> Void {
  let mut buf = [0u8; 256];
  let mut w = Writer::new(&mut buf);
  0x12u8.encode(&mut w)?;
  0x3456u16.encode(&mut w)?;
  0x789a_bcdeu32.encode(&mut w)?;
  0x0102_0304_0506_0708u64.encode(&mut w)?;
  true.encode(&mut w)?;
  w.varint(0)?;
  w.varint(127)?;
  w.varint(16_385)?;
  w.varint(u64::MAX)?;
  "mpath-zero-copy".encode(&mut w)?;
  [1u8, 2, 3, 4].encode(&mut w)?;

  let wire = w.finish().to_vec();
  let mut r = Reader::new(&wire);
  assert_eq!(u8::decode(&mut r)?, 0x12);
  assert_eq!(u16::decode(&mut r)?, 0x3456);
  assert_eq!(u32::decode(&mut r)?, 0x789a_bcde);
  assert_eq!(u64::decode(&mut r)?, 0x0102_0304_0506_0708);
  assert!(bool::decode(&mut r)?);
  assert_eq!(r.varint()?, 0);
  assert_eq!(r.varint()?, 127);
  assert_eq!(r.varint()?, 16_385);
  assert_eq!(r.varint()?, u64::MAX);
  assert_eq!(<&str>::decode(&mut r)?, "mpath-zero-copy");
  assert_eq!(<[u8; 4]>::decode(&mut r)?, [1, 2, 3, 4]);
  assert!(r.is_empty());
  OK
}

#[test]
fn quic_varint_boundaries_and_short_buffer() -> Void {
  for value in [
    0u64,
    1,
    63,
    64,
    16_383,
    16_384,
    (1 << 30) - 1,
    1 << 30,
    QUIC_MAX,
  ] {
    let mut buf = [0u8; 8];
    let len = encode_quic(value, &mut buf)?;
    assert_eq!(len, quic_len(value));
    assert_eq!(decode_quic(&buf)?, (value, len));
  }
  assert_eq!(
    encode_quic(QUIC_MAX + 1, &mut [0u8; 8]),
    Err(Error::VarintOverflow)
  );
  assert_eq!(encode_quic(64, &mut [0u8; 1]), Err(Error::BufferFull));
  assert_eq!(decode_quic(&[]), Err(Error::Truncated));
  assert_eq!(decode_quic(&[0x40]), Err(Error::Truncated));
  assert_eq!(decode_quic(&[0x80, 0, 0]), Err(Error::Truncated));
  assert_eq!(decode_quic(&[0xC0, 0, 0, 0, 0, 0, 0, 5])?, (5, 8));
  OK
}

#[test]
fn bounds_and_non_minimal_varint_rejected() -> Void {
  let mut small = [0u8; 2];
  let mut w = Writer::new(&mut small);
  assert_eq!(w.u32_be(1), Err(Error::BufferFull));

  let mut r = Reader::new(&[0x80, 0x00]);
  assert_eq!(r.varint(), Err(Error::VarintNotMinimal));

  let mut r = Reader::new(&[0xff; 10]);
  assert_eq!(r.varint(), Err(Error::VarintOverflow));

  let mut r = Reader::new(&[0x01]);
  assert_eq!(r.u16_be(), Err(Error::Truncated));

  let mut r = Reader::new(&[0x02]);
  assert_eq!(r.bool(), Err(Error::Bool));
  OK
}

#[test]
fn signed_option_tuple_slice_and_framed_roundtrip() -> Void {
  let pair: (i16, Option<i64>) = (-321, Some(-9_876_543_210));
  let none_pair: (i32, Option<u16>) = (-42, None);

  let raw = encode_to_vec(&(pair, none_pair), 4)?;
  let decoded: ((i16, Option<i64>), (i32, Option<u16>)) = decode_exact(&raw)?;
  assert_eq!(decoded, (pair, none_pair));

  let mut trailing = raw;
  trailing.push(0);
  assert_eq!(
    decode_exact::<((i16, Option<i64>), (i32, Option<u16>))>(&trailing),
    Err(Error::Trailing)
  );

  let item_li = vec![10u32, 20, 30, 40];
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    encode_slice(&mut w, &item_li, 4)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(decode_vec_bounded::<u32>(&mut r, 4)?, item_li);
  assert!(r.is_empty());

  struct Wrap<'a>(&'a [u32]);
  impl mpath_codec::Encode for Wrap<'_> {
    fn encode(&self, w: &mut Writer<'_>) -> mpath_codec::Result<()> {
      encode_slice(w, self.0, 4)
    }
  }
  let framed = encode_u32_framed(&Wrap(&item_li), 8)?;
  let body_len = u32::from_be_bytes([framed[0], framed[1], framed[2], framed[3]]) as usize;
  assert_eq!(body_len + 4, framed.len());
  let mut r2 = Reader::new(&framed[4..]);
  assert_eq!(decode_vec_bounded::<u32>(&mut r2, 4)?, item_li);
  OK
}
