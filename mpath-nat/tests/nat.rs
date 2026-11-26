use std::{
  net::{Ipv4Addr, SocketAddr},
  time::{Duration, Instant},
};

use aok::{OK, Void};
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_nat::{
  Error, NatClassifier, NatPmpExtAddrResp, NatPmpMapReq, NatPmpMapResp, NatProbeInput, NatType,
  PortMapLease, PortMapProto, StunReq, StunResp, encode_natpmp_ext_addr_req,
  encode_upnp_add_port_mapping, parse_upnp_ext_ip,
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
fn nat_classifier_identifies_all_variants() -> Void {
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
fn port_map_codecs_and_lease_renewal_work() -> Void {
  assert_eq!(encode_natpmp_ext_addr_req(), [0, 0]);
  let ext_resp = NatPmpExtAddrResp::decode_from(&[0, 128, 0, 0, 0, 0, 0, 10, 203, 0, 113, 7])?;
  assert_eq!(ext_resp.ext_ip, Ipv4Addr::new(203, 0, 113, 7));

  let req = NatPmpMapReq {
    is_tcp: false,
    internal_port: 5001,
    external_port: 5001,
    lifetime_sec: 3600,
  };
  let mut buf = [0u8; 16];
  assert_eq!(req.encode_to(&mut buf)?, 12);

  let map_resp = NatPmpMapResp::decode_from(&[
    0, 129, 0, 0, 0, 0, 0, 20, 0x13, 0x89, 0x13, 0x89, 0, 0, 0x0E, 0x10,
  ])?;
  assert!(!map_resp.is_tcp);
  assert_eq!(map_resp.external_port, 5001);
  assert_eq!(map_resp.lifetime_sec, 3600);

  let soap = encode_upnp_add_port_mapping("UDP", 5001, "192.168.1.9", 5001, 3600);
  assert!(soap.contains("AddPortMapping"));
  let xml =
    b"<s:Envelope><NewExternalIPAddress> 198.51.100.88 </NewExternalIPAddress></s:Envelope>";
  assert_eq!(parse_upnp_ext_ip(xml)?, Ipv4Addr::new(198, 51, 100, 88));

  let t0 = Instant::now();
  let mut lease = PortMapLease::new(PortMapProto::NatPmp, 5001, t0);
  assert!(lease.needs_renew(t0));
  lease.on_mapped(5001, 120, t0);
  assert!(!lease.needs_renew(t0 + Duration::from_secs(59)));
  assert!(lease.needs_renew(t0 + Duration::from_secs(60)));
  lease.mark_expired();
  assert!(lease.needs_renew(t0 + Duration::from_secs(10)));
  OK
}
