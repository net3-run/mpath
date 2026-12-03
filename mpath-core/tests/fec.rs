//! GF(256) and systematic FEC recovery.

use mpath_core::fec::{FEC_MAX_PARITY, FecDecoder, FecEncoder, FecParityFrame, gf_inv, gf_mul};

#[test]
fn gf256_identity_and_inverse() {
  for a in 1..=255u8 {
    let inv = gf_inv(a);
    assert_eq!(gf_mul(a, inv), 1, "a={a} inv={inv}");
    assert_eq!(gf_mul(a, 0), 0);
    assert_eq!(gf_mul(a, 1), a);
  }
}

#[test]
fn encode_recover_single_and_double_erasure() {
  let mut enc = FecEncoder::new(8, 2);
  let mut payload_li = Vec::new();
  for i in 0..8usize {
    let mut p = vec![(i as u8).wrapping_mul(37).wrapping_add(11); 64 + i * 19];
    for (pos, b) in p.iter_mut().enumerate() {
      *b ^= (pos as u8).wrapping_mul(13);
    }
    let ready = enc.push_data(100 + i as u32, &p);
    assert_eq!(ready, i == 7);
    payload_li.push(p);
  }
  let mut parity_li: [Option<FecParityFrame>; FEC_MAX_PARITY] = [None, None];
  assert_eq!(enc.flush(&mut parity_li), 2);
  let p0 = parity_li[0].as_ref().expect("p0");
  let p1 = parity_li[1].as_ref().expect("p1");

  // Case 1: lose one packet (#3), recover with P0 alone.
  let mut dec = FecDecoder::new();
  let mut out = Vec::new();
  for (i, payload) in payload_li.iter().enumerate() {
    if i != 3 {
      dec.on_data_pkt(100 + i as u32, payload, &mut out);
    }
  }
  assert!(out.is_empty());
  dec.on_parity(p0, &mut out);
  assert_eq!(out.len(), 1);
  assert_eq!(out[0].0, 103);
  assert_eq!(out[0].1.as_ref(), payload_li[3].as_slice());

  // Case 2: lose two packets (#1 and #6), recover with P0 and P1.
  let mut dec2 = FecDecoder::new();
  out.clear();
  dec2.on_parity(p0, &mut out);
  dec2.on_parity(p1, &mut out);
  for (i, payload) in payload_li.iter().enumerate() {
    if i != 1 && i != 6 {
      dec2.on_data_pkt(100 + i as u32, payload, &mut out);
    }
  }
  assert_eq!(out.len(), 2);
  out.sort_by_key(|(seq, _)| *seq);
  assert_eq!(out[0].0, 101);
  assert_eq!(out[0].1.as_ref(), payload_li[1].as_slice());
  assert_eq!(out[1].0, 106);
  assert_eq!(out[1].1.as_ref(), payload_li[6].as_slice());
}

#[test]
fn push_data_beyond_group_len_without_flush_does_not_panic() {
  let mut enc = FecEncoder::new(2, 1);
  assert!(!enc.push_data(1, b"a"));
  assert!(enc.push_data(2, b"b"));
  // Extra pushes before flush must return `true` without panicking on `seq_li`.
  for seq in 3..32u32 {
    assert!(enc.push_data(seq, b"extra"));
  }
  let mut parity_li: [Option<FecParityFrame>; FEC_MAX_PARITY] = [None, None];
  assert_eq!(enc.flush(&mut parity_li), 1);
  assert_eq!(parity_li[0].as_ref().expect("p0").data_cnt, 2);
}
