use aok::{OK, Void};
#[cfg(feature = "bytes")]
use bytes::Bytes;
use mpath_codec::{
  Decode, Encode, Error, Reader, Writer, decode_exact, decode_vec, decode_vec_bounded,
  encode_slice, encode_to_vec, encode_u32_framed, encode_vec, encode_vec_uninit,
  varint::{self, QUIC_MAX, decode_quic, encode_quic, quic_len},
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
  0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10u128.encode(&mut w)?;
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
  assert_eq!(
    u128::decode(&mut r)?,
    0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10
  );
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
fn quic_varint_boundary_and_short_buffer() -> Void {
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
  type NestedPair = ((i16, Option<i64>), (i32, Option<u16>));

  let pair: (i16, Option<i64>) = (-321, Some(-9_876_543_210));
  let none_pair: (i32, Option<u16>) = (-42, None);

  let raw = encode_to_vec(&(pair, none_pair), 4)?;
  let decoded: NestedPair = decode_exact(&raw)?;
  assert_eq!(decoded, (pair, none_pair));

  let mut trailing = raw;
  trailing.push(0);
  assert_eq!(decode_exact::<NestedPair>(&trailing), Err(Error::Trailing));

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

#[test]
fn writer_fill_bounds_rewind_and_quic_varint_cursor() -> Void {
  let mut buf = [0u8; 36];
  let mut w = Writer::new(&mut buf);
  // Filling past `position()` must fail even inside underlying buffer capacity.
  assert_eq!(w.fill_u16_be(0, 0x1234), Err(Error::BufferFull));
  assert!(!w.is_overflow());

  let pos = w.reserve(4)?;
  assert_eq!(pos, 0);
  w.u8(0xAA)?;
  assert_eq!(w.fill_u32_be(2, 1), Err(Error::BufferFull));
  w.fill_u32_be(0, 0x0102_0304)?;

  // `quic_varint` overflows without setting `is_overflow`, and `BufferFull` sets it until `rewind`.
  assert_eq!(w.quic_varint(QUIC_MAX + 1), Err(Error::VarintOverflow));
  assert!(!w.is_overflow());

  let saved = w.position();
  w.advance(24)?;
  assert_eq!(w.position(), saved + 24);
  assert_eq!(w.quic_varint(1 << 30), Err(Error::BufferFull));
  assert!(w.is_overflow());
  w.rewind(saved);
  assert!(!w.is_overflow());
  w.rewind(saved + 100);
  assert_eq!(w.position(), saved);

  for val in [
    0u64,
    63,
    64,
    16_383,
    16_384,
    (1 << 30) - 1,
    1 << 30,
    QUIC_MAX,
  ] {
    w.quic_varint(val)?;
  }
  let mut r = Reader::new(w.as_slice());
  assert_eq!(r.u32_be()?, 0x0102_0304);
  assert_eq!(r.u8()?, 0xAA);
  for expected in [
    0u64,
    63,
    64,
    16_383,
    16_384,
    (1 << 30) - 1,
    1 << 30,
    QUIC_MAX,
  ] {
    assert_eq!(r.quic_varint()?, expected);
  }
  assert!(r.is_empty());
  OK
}

#[test]
fn leb128_varint_edge_and_framed_rewind_guard() -> Void {
  assert_eq!(varint::decode(&[]), Err(Error::Truncated));
  assert_eq!(varint::decode(&[0x80]), Err(Error::Truncated));
  assert_eq!(varint::decode(&[0x81, 0x00]), Err(Error::VarintNotMinimal));
  assert_eq!(
    varint::decode(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00]),
    Err(Error::VarintNotMinimal)
  );
  assert_eq!(
    varint::decode(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02]),
    Err(Error::VarintOverflow)
  );
  let max_wire = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
  assert_eq!(varint::decode(&max_wire)?, (u64::MAX, varint::MAX_LEN));

  let mut out = [0u8; varint::MAX_LEN];
  let n = varint::encode(u64::MAX, &mut out)?;
  assert_eq!(n, varint::MAX_LEN);
  assert_eq!(out, max_wire);
  assert_eq!(varint::encode(128, &mut [0u8; 1]), Err(Error::BufferFull));

  let mut w = Writer::new(&mut out);
  encode_vec(&mut w, &[1u8, 2, 3])?;
  let mut r = Reader::new(w.finish());
  assert_eq!(decode_vec::<u8>(&mut r)?, vec![1, 2, 3]);
  assert!(r.is_empty());

  struct RewindEncode;
  impl Encode for RewindEncode {
    fn encode(&self, w: &mut Writer<'_>) -> mpath_codec::Result<()> {
      w.rewind(0);
      Ok(())
    }
  }
  assert_eq!(encode_u32_framed(&RewindEncode, 64), Err(Error::BufferFull));
  OK
}

#[test]
fn cursor_uninit_and_error_edge() -> Void {
  assert_eq!(decode_exact::<Option<u8>>(&[2]), Err(Error::Enum));
  assert_eq!(decode_exact::<&str>(&[1, 0xFF]), Err(Error::Utf8));
  assert_eq!(decode_exact::<String>(&[1, 0xFF]), Err(Error::Utf8));

  let mut raw_buf = [0u8; 8];
  let mut w = Writer::new(&mut raw_buf);
  assert_eq!(
    encode_slice(&mut w, &[1u8, 2, 3], 2),
    Err(Error::BufferFull)
  );

  let mut r = Reader::new(&[5, 1, 2]);
  assert_eq!(decode_vec_bounded::<u8>(&mut r, 4), Err(Error::Truncated));
  let mut r = Reader::new(&[5, 1, 2]);
  assert_eq!(decode_vec_bounded::<u8>(&mut r, 10), Err(Error::Truncated));

  let vec_buf = encode_vec_uninit(16, |w| {
    w.u16_be(0xCAFE)?;
    "ok".encode(w)
  })?;
  let mut r = Reader::new(&vec_buf);
  assert_eq!(r.position(), 0);
  assert_eq!(r.remaining(), 5);
  assert_eq!(r.array::<0>()?, [0u8; 0]);
  assert_eq!(r.u16_be()?, 0xCAFE);
  assert_eq!(r.rest(), &[2, b'o', b'k']);
  r.skip(1)?;
  assert_eq!(r.take_rest(), b"ok");
  assert!(r.is_empty());

  assert_eq!(
    encode_vec_uninit(1, |w| w.u32_be(1)),
    Err(Error::BufferFull)
  );

  #[cfg(feature = "bytes")]
  {
    let src = Bytes::from_static(b"zero-copy");
    let encoded = encode_to_vec(&src, 4)?;
    let decoded: Bytes = decode_exact(&encoded)?;
    assert_eq!(decoded, src);
  }
  OK
}
