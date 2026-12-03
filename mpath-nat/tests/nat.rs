use std::{net::SocketAddr, time::Duration};

use aok::{OK, Void};
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_nat::{
  Error, EwmaRtt, NatClassifier, NatProbeInput, NatType, StunReq, StunResp, adaptive_hedge_delay,
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn stun_ipv4_and_ipv6_fingerprint_roundtrip() -> Void {
  let tx_id = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: true,
    add_fingerprint: true,
  };
  let mut buf = [0u8; 128];
  let len = req.encode_to(&mut buf)?;
  let back_req = StunReq::decode_from(&buf[..len])?;
  assert_eq!(back_req, req);

  for mapped in [
    "203.0.113.45:54321".parse::<SocketAddr>()?,
    "[2001:db8::42]:41000".parse::<SocketAddr>()?,
  ] {
    let other: SocketAddr = "198.51.100.9:3479".parse()?;
    let resp = StunResp {
      tx_id,
      mapped: Some(mapped),
      other: Some(other),
      add_fingerprint: true,
    };
    let rlen = resp.encode_to(&mut buf)?;
    let back_resp = StunResp::decode_from(&buf[..rlen])?;
    assert_eq!(back_resp, resp);

    // Flipping a header byte must fail STUN FINGERPRINT CRC32 validation.
    let mut bad = buf[..rlen].to_vec();
    bad[10] ^= 0xFF;
    assert!(matches!(
      StunResp::decode_from(&bad),
      Err(Error::StunFingerprint)
    ));
  }
  OK
}

#[test]
fn nat_classifier_identifies_every_nat_type() -> Void {
  let pub_sock: SocketAddr = "203.0.113.10:5000".parse()?;
  let priv_sock: SocketAddr = "192.168.1.2:5000".parse()?;
  let mapped1: SocketAddr = "203.0.113.10:5000".parse()?;
  let mapped_nat: SocketAddr = "198.51.100.2:41000".parse()?;
  let mapped_other: SocketAddr = "198.51.100.2:41001".parse()?;

  assert_eq!(
    NatClassifier::classify(&NatProbeInput {
      local_addr: Some(pub_sock),
      mapped_primary: Some(mapped1),
      recv_change_ip_port: true,
      ..Default::default()
    })
    .nat,
    NatType::OpenInternet
  );

  assert_eq!(
    NatClassifier::classify(&NatProbeInput {
      local_addr: Some(pub_sock),
      mapped_primary: Some(mapped1),
      recv_change_ip_port: false,
      ..Default::default()
    })
    .nat,
    NatType::SymUdpFirewall
  );

  assert_eq!(
    NatClassifier::classify(&NatProbeInput {
      local_addr: Some(priv_sock),
      mapped_primary: Some(mapped_nat),
      mapped_other: Some(mapped_nat),
      recv_change_ip_port: true,
      ..Default::default()
    })
    .nat,
    NatType::FullCone
  );

  assert_eq!(
    NatClassifier::classify(&NatProbeInput {
      local_addr: Some(priv_sock),
      mapped_primary: Some(mapped_nat),
      mapped_other: Some(mapped_nat),
      recv_change_port: true,
      ..Default::default()
    })
    .nat,
    NatType::Restricted
  );

  assert_eq!(
    NatClassifier::classify(&NatProbeInput {
      local_addr: Some(priv_sock),
      mapped_primary: Some(mapped_nat),
      mapped_other: Some(mapped_nat),
      ..Default::default()
    })
    .nat,
    NatType::PortRestricted
  );

  let inc = NatClassifier::classify(&NatProbeInput {
    local_addr: Some(priv_sock),
    mapped_primary: Some(mapped_nat),
    mapped_other: Some(mapped_other),
    port_sample_li: vec![41000, 41002, 41004, 41006],
    ..Default::default()
  });
  assert_eq!(inc.nat, NatType::SymmetricEasyInc);
  assert_eq!(inc.stride, 2);

  let dec = NatClassifier::classify(&NatProbeInput {
    local_addr: Some(priv_sock),
    mapped_primary: Some(mapped_nat),
    mapped_other: Some(mapped_other),
    port_sample_li: vec![41010, 41009, 41008],
    ..Default::default()
  });
  assert_eq!(dec.nat, NatType::SymmetricEasyDec);
  assert_eq!(dec.stride, -1);

  assert_eq!(
    NatClassifier::classify(&NatProbeInput {
      local_addr: Some(priv_sock),
      mapped_primary: Some(mapped_nat),
      mapped_other: Some(mapped_other),
      port_sample_li: vec![41000, 52111, 30005],
      ..Default::default()
    })
    .nat,
    NatType::Symmetric
  );

  // Port allocation that wraps `65535 -> 1024` must still read as `EasyInc`.
  let wrap_inc = NatClassifier::classify(&NatProbeInput {
    local_addr: Some(priv_sock),
    mapped_primary: Some("198.51.100.2:65534".parse()?),
    mapped_other: Some("198.51.100.2:65535".parse()?),
    port_sample_li: vec![65534, 65535, 1024, 1025],
    ..Default::default()
  });
  assert_eq!(wrap_inc.nat, NatType::SymmetricEasyInc);
  assert_eq!(wrap_inc.stride, 1);

  // The inverse wrap `1024 -> 65535` must read as `EasyDec`.
  let wrap_dec = NatClassifier::classify(&NatProbeInput {
    local_addr: Some(priv_sock),
    mapped_primary: Some("198.51.100.2:1026".parse()?),
    mapped_other: Some("198.51.100.2:1025".parse()?),
    port_sample_li: vec![1026, 1025, 1024, 65535],
    ..Default::default()
  });
  assert_eq!(wrap_dec.nat, NatType::SymmetricEasyDec);
  assert_eq!(wrap_dec.stride, -1);

  // Multiple independent STUN endpoints classify symmetric NATs without
  // relying on RFC 5780 `OTHER-ADDRESS`.
  let multi_stun = NatClassifier::classify(&NatProbeInput {
    local_addr: Some(priv_sock),
    mapped_primary: Some("198.51.100.2:41000".parse()?),
    mapped_stun_li: vec!["198.51.100.2:41002".parse()?, "198.51.100.2:41004".parse()?],
    ..Default::default()
  });
  assert_eq!(multi_stun.nat, NatType::SymmetricEasyInc);
  assert_eq!(multi_stun.stride, 2);

  let multi_stun_dec = NatClassifier::classify(&NatProbeInput {
    local_addr: Some(priv_sock),
    mapped_primary: Some("198.51.100.2:41010".parse()?),
    mapped_stun_li: vec!["198.51.100.2:41008".parse()?],
    ..Default::default()
  });
  assert_eq!(multi_stun_dec.nat, NatType::SymmetricEasyDec);
  assert_eq!(multi_stun_dec.stride, -2);

  // A wide multi-STUN port spread is a hard symmetric NAT, not an easy stride.
  assert_eq!(
    NatClassifier::classify(&NatProbeInput {
      local_addr: Some(priv_sock),
      mapped_primary: Some("198.51.100.2:41000".parse()?),
      mapped_stun_li: vec!["198.51.100.2:45000".parse()?, "198.51.100.2:52000".parse()?,],
      ..Default::default()
    })
    .nat,
    NatType::Symmetric
  );

  // Same public IP with a translated port is PAT (e.g. hairpin/carrier PAT), never NoPat.
  let rewritten_same_ip = NatClassifier::classify(&NatProbeInput {
    local_addr: Some(pub_sock),
    mapped_primary: Some("203.0.113.10:41000".parse()?),
    recv_change_ip_port: true,
    ..Default::default()
  });
  assert_ne!(rewritten_same_ip.nat, NatType::NoPat);
  assert_eq!(rewritten_same_ip.nat, NatType::FullCone);

  // A single concurrent +8 port jump inside consistent +2 steps must still infer EasyInc (+2).
  let outlier_inc = NatClassifier::classify(&NatProbeInput {
    local_addr: Some(priv_sock),
    mapped_primary: Some("198.51.100.2:41000".parse()?),
    mapped_other: Some("198.51.100.2:41002".parse()?),
    port_sample_li: vec![41000, 41002, 41010, 41012, 41014],
    ..Default::default()
  });
  assert_eq!(outlier_inc.nat, NatType::SymmetricEasyInc);
  assert_eq!(outlier_inc.stride, 2);

  let mut buf = [0u8; 8];
  let len = {
    let mut w = Writer::new(&mut buf);
    NatType::SymmetricEasyInc.encode(&mut w)?;
    w.position()
  };
  assert_eq!(
    NatType::decode(&mut Reader::new(&buf[..len]))?,
    NatType::SymmetricEasyInc
  );
  OK
}

#[test]
fn no_pat_preserves_local_port_across_ip_rewrite() -> Void {
  let input = NatProbeInput {
    local_addr: Some("192.0.2.10:5000".parse().expect("local")),
    mapped_primary: Some("203.0.113.9:5000".parse().expect("mapped")),
    ..Default::default()
  };
  let report = NatClassifier::classify(&input);
  assert_eq!(report.nat, NatType::NoPat);

  // A translated port stays PAT and never becomes no-PAT.
  let pat = NatProbeInput {
    local_addr: Some("192.0.2.10:5000".parse().expect("local")),
    mapped_primary: Some("203.0.113.9:6000".parse().expect("mapped")),
    ..Default::default()
  };
  assert_ne!(NatClassifier::classify(&pat).nat, NatType::NoPat);
  OK
}

#[test]
fn cgnat_stride_above_multi_stun_span_is_easy_symmetric() -> Void {
  let input = NatProbeInput {
    local_addr: Some("192.0.2.10:5000".parse().expect("local")),
    mapped_primary: Some("203.0.113.9:40000".parse().expect("mapped")),
    mapped_stun_li: vec!["203.0.113.9:40020".parse().expect("mapped")],
    port_sample_li: vec![40000, 40020, 40040, 40060],
    ..Default::default()
  };
  let report = NatClassifier::classify(&input);
  assert_eq!(report.nat, NatType::SymmetricEasyInc);
  assert_eq!(report.stride, 20);
  OK
}

#[test]
fn noisy_cgnat_stride_ignores_single_outlier() -> Void {
  let input = NatProbeInput {
    local_addr: Some("192.0.2.10:5000".parse().expect("local")),
    mapped_primary: Some("203.0.113.9:40000".parse().expect("mapped")),
    mapped_stun_li: vec!["203.0.113.9:41000".parse().expect("mapped")],
    port_sample_li: vec![40000, 40040, 40080, 40500, 40120],
    ..Default::default()
  };
  let report = NatClassifier::classify(&input);
  assert_eq!(report.nat, NatType::SymmetricEasyInc);
  assert_eq!(report.stride, 40);
  OK
}

#[test]
fn stun_rejects_malformed_attr_len_and_ignores_unknown_family() -> Void {
  let tx_id = [3u8; 12];
  let mut buf = [0u8; 128];
  let mut w = Writer::new(&mut buf);
  // STUN Binding Request with malformed CHANGE-REQUEST length (2 bytes + 2 pad).
  w.u16_be(0x0001)?;
  w.u16_be(8)?;
  w.u32_be(0x2112_A442)?;
  w.buf(&tx_id)?;
  w.u16_be(0x0003)?;
  w.u16_be(2)?;
  w.u16_be(0x0004)?;
  w.u16_be(0)?;
  assert!(matches!(
    StunReq::decode_from(w.as_slice()),
    Err(Error::StunLen)
  ));

  // STUN Binding Response with malformed FINGERPRINT length (2 bytes + 2 pad).
  let mut w = Writer::new(&mut buf);
  w.u16_be(0x0101)?;
  w.u16_be(8)?;
  w.u32_be(0x2112_A442)?;
  w.buf(&tx_id)?;
  w.u16_be(0x8028)?;
  w.u16_be(2)?;
  w.u16_be(0)?;
  w.u16_be(0)?;
  assert!(matches!(
    StunResp::decode_from(w.as_slice()),
    Err(Error::StunLen)
  ));

  // STUN Binding Response with malformed IPv4 XOR-MAPPED-ADDRESS length (6 bytes + 2 pad).
  let mut w = Writer::new(&mut buf);
  w.u16_be(0x0101)?;
  w.u16_be(12)?;
  w.u32_be(0x2112_A442)?;
  w.buf(&tx_id)?;
  w.u16_be(0x0020)?;
  w.u16_be(6)?;
  w.u8(0)?;
  w.u8(0x01)?;
  w.u16_be(0x1234)?;
  w.u16_be(0x5678)?;
  w.u16_be(0)?;
  assert!(matches!(
    StunResp::decode_from(w.as_slice()),
    Err(Error::StunLen)
  ));

  // Unknown address family after valid XOR-MAPPED-ADDRESS must not clobber mapped.
  let mut w = Writer::new(&mut buf);
  w.u16_be(0x0101)?;
  w.u16_be(20)?;
  w.u32_be(0x2112_A442)?;
  w.buf(&tx_id)?;
  w.u16_be(0x0020)?;
  w.u16_be(8)?;
  w.u8(0)?;
  w.u8(0x01)?;
  w.u16_be(1234 ^ 0x2112)?;
  w.u32_be(0xCB00_7101 ^ 0x2112_A442)?;
  w.u16_be(0x0020)?;
  w.u16_be(4)?;
  w.u8(0)?;
  w.u8(0x03)?;
  w.u16_be(0)?;
  let resp = StunResp::decode_from(w.as_slice())?;
  assert_eq!(resp.mapped, Some("203.0.113.1:1234".parse()?));
  OK
}

#[test]
fn random_symmetric_and_multi_ip_preserve_port_never_misclassify() -> Void {
  // Multi-IP NAT preserving local port is symmetric, not NoPat.
  let multi_ip = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.0.2.10:5000".parse()?),
    mapped_primary: Some("203.0.113.9:5000".parse()?),
    mapped_stun_li: vec!["203.0.113.10:5000".parse()?],
    ..Default::default()
  });
  assert_eq!(multi_ip.nat, NatType::Symmetric);
  assert_eq!(multi_ip.stride, 0);

  // Random port allocation with one coincidental +1 jump stays Symmetric.
  let random_sym = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.0.2.10:5000".parse()?),
    mapped_primary: Some("203.0.113.9:40000".parse()?),
    mapped_other: Some("203.0.113.9:41000".parse()?),
    port_sample_li: vec![40000, 41000, 41001, 52000, 30000],
    ..Default::default()
  });
  assert_eq!(random_sym.nat, NatType::Symmetric);
  assert_eq!(random_sym.stride, 0);

  // More than 16 distinct multi-STUN ports guarantees span > 15 without heap alloc.
  let wide_li: Vec<SocketAddr> = (40001..=40017)
    .map(|p| format!("203.0.113.9:{p}").parse().expect("addr"))
    .collect();
  let wide_sym = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.0.2.10:5000".parse()?),
    mapped_primary: Some("203.0.113.9:40000".parse()?),
    mapped_stun_li: wide_li,
    ..Default::default()
  });
  assert_eq!(wide_sym.nat, NatType::Symmetric);
  OK
}

#[test]
fn ewma_rtt_and_adaptive_hedge_delay_edge_cases() -> Void {
  let fallback = Duration::from_millis(120);
  assert_eq!(adaptive_hedge_delay(&mut [], fallback, 50, 300), fallback);
  let mut rtt_li = [100_000, 40_000, 200_000, 80_000];
  // Sorted: [40k, 80k, 100k, 200k], idx = (4 * 3 / 4).min(3) = 3 => 200_000 * 3 / 2 / 1000 = 300ms.
  assert_eq!(
    adaptive_hedge_delay(&mut rtt_li, fallback, 50, 350),
    Duration::from_millis(300)
  );
  // Inverted bounds never panic.
  assert_eq!(
    adaptive_hedge_delay(&mut rtt_li, fallback, 350, 50),
    Duration::from_millis(300)
  );

  let mut ewma = EwmaRtt::new(100_000);
  ewma.record_ok(20_000);
  assert_eq!(ewma.ewma_rtt_us, 20_000);
  assert_eq!(ewma.ok_cnt, 1);
  ewma.record_ok(60_000);
  assert_eq!(ewma.ewma_rtt_us, 30_000);
  ewma.record_fail(u64::MAX - 1);
  assert!(ewma.in_cooldown(u64::MAX - 1));
  OK
}
