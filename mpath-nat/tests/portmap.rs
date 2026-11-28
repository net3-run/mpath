use std::net::{Ipv4Addr, Ipv6Addr};

use aok::{OK, Void};
use mpath_codec::Writer;
use mpath_nat::{
  Error, MapProtocol, MapRequest, NATPMP_RENEW_SEC, NATPMP_VERSION, NatType, PCP_LIFETIME_SEC,
  PCP_SUCCESS, PCP_VERSION, decode_natpmp_map, decode_natpmp_public, decode_pcp_map,
  mapping_useful, pcp_retryable, renew_after_sec,
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn natpmp_map_frame(status: u16) -> [u8; 16] {
  let mut buf = [0u8; 16];
  let mut w = Writer::new(&mut buf);
  w.u8(NATPMP_VERSION).expect("version");
  w.u8(0x80 | 1).expect("opcode");
  w.u16_be(status).expect("status");
  w.u32_be(1_234).expect("epoch");
  w.u16_be(50_000).expect("internal");
  w.u16_be(60_000).expect("external");
  w.u32_be(3_600).expect("lifetime");
  buf
}

#[test]
fn natpmp_map_roundtrip() -> Void {
  let lease = decode_natpmp_map(&natpmp_map_frame(0))?;
  assert_eq!(lease.protocol, MapProtocol::Udp);
  assert_eq!(lease.internal_port, 50_000);
  assert_eq!(lease.external_port, 60_000);
  assert_eq!(lease.lifetime_sec, 3_600);
  assert_eq!(lease.epoch_sec, 1_234);
  OK
}

#[test]
fn natpmp_status_error_is_reported() -> Void {
  let err = decode_natpmp_map(&natpmp_map_frame(2)).expect_err("non-zero status");
  assert!(matches!(err, Error::NatPmpStatus(2)));
  OK
}

#[test]
fn natpmp_public_roundtrip() -> Void {
  let mut buf = [0u8; 12];
  let mut w = Writer::new(&mut buf);
  w.u8(NATPMP_VERSION).expect("version");
  w.u8(0x80).expect("opcode");
  w.u16_be(0).expect("status");
  w.u32_be(99).expect("epoch");
  w.buf(&[203, 0, 113, 7]).expect("ip");
  assert_eq!(
    decode_natpmp_public(&buf)?,
    (Ipv4Addr::new(203, 0, 113, 7), 99)
  );
  OK
}

#[test]
fn pcp_map_request_has_rfc_layout() -> Void {
  let req = MapRequest {
    protocol: MapProtocol::Tcp,
    internal_port: 8_080,
    suggested_external_port: 9_090,
    lifetime_sec: PCP_LIFETIME_SEC,
  };
  let mut buf = [0u8; 60];
  let len = req.encode_pcp(&mut buf, Ipv6Addr::LOCALHOST, &[7u8; 12])?;
  assert_eq!(len, 60);
  assert_eq!(buf[0], PCP_VERSION);
  assert_eq!(buf[1], 1);
  assert_eq!(&buf[4..8], &PCP_LIFETIME_SEC.to_be_bytes());
  assert_eq!(&buf[8..24], &Ipv6Addr::LOCALHOST.octets());
  assert_eq!(&buf[24..36], &[7u8; 12]);
  assert_eq!(buf[36], 6);
  assert_eq!(&buf[40..42], &8_080u16.to_be_bytes());
  assert_eq!(&buf[42..44], &9_090u16.to_be_bytes());

  let mut short = [0u8; 59];
  assert!(
    req
      .encode_pcp(&mut short, Ipv6Addr::LOCALHOST, &[0; 12])
      .is_err()
  );
  OK
}

#[test]
fn pcp_map_roundtrip_and_error_response() -> Void {
  let public = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 7);
  let mut buf = [0u8; 60];
  let mut w = Writer::new(&mut buf);
  w.u8(PCP_VERSION).expect("version");
  w.u8(0x80 | 1).expect("opcode");
  w.u8(0).expect("reserved");
  w.u8(PCP_SUCCESS).expect("result");
  w.u32_be(7_200).expect("lifetime");
  w.u32_be(42).expect("epoch");
  w.buf(&[0u8; 12]).expect("reserved");
  w.buf(&[9u8; 12]).expect("nonce");
  w.u8(17).expect("udp");
  w.buf(&[0u8; 3]).expect("reserved");
  w.u16_be(50_000).expect("internal");
  w.u16_be(60_000).expect("external");
  w.buf(&public.octets()).expect("ip");

  let resp = decode_pcp_map(&buf)?;
  assert_eq!(resp.result, PCP_SUCCESS);
  let lease = resp.lease.expect("success lease");
  assert_eq!(lease.protocol, MapProtocol::Udp);
  assert_eq!(lease.external_ip, public);
  assert_eq!(lease.external_port, 60_000);
  assert_eq!(lease.internal_port, 50_000);
  assert_eq!(lease.lifetime_sec, 7_200);
  assert_eq!(lease.epoch_sec, 42);

  // Error responses are header-only and carry no opcode-specific body.
  let mut err_buf = [0u8; 24];
  let mut w = Writer::new(&mut err_buf);
  w.u8(PCP_VERSION).expect("version");
  w.u8(0x80 | 1).expect("opcode");
  w.u8(0).expect("reserved");
  w.u8(2).expect("result");
  let denied = decode_pcp_map(&err_buf)?;
  assert_eq!(denied.result, 2);
  assert!(denied.lease.is_none());
  assert!(!pcp_retryable(2));
  assert!(pcp_retryable(1));
  OK
}

#[test]
fn truncated_frames_are_rejected() -> Void {
  assert!(decode_natpmp_map(&[0u8; 15]).is_err());
  assert!(decode_natpmp_public(&[0u8; 11]).is_err());
  assert!(decode_pcp_map(&[0u8; 23]).is_err());
  // Success header without the MAP body is truncated.
  let mut header = [0u8; 24];
  header[0] = PCP_VERSION;
  header[1] = 0x80 | 1;
  header[3] = PCP_SUCCESS;
  assert!(decode_pcp_map(&header).is_err());
  OK
}

#[test]
fn renew_and_usefulness_helpers() -> Void {
  assert_eq!(renew_after_sec(0), 60);
  assert_eq!(renew_after_sec(600), 300);
  assert_eq!(renew_after_sec(7_200), NATPMP_RENEW_SEC);
  assert!(mapping_useful(NatType::PortRestricted));
  assert!(!mapping_useful(NatType::SymmetricEasyDec));
  assert!(!mapping_useful(NatType::OpenInternet));
  assert!(!mapping_useful(NatType::NoPat));
  assert!(!mapping_useful(NatType::Symmetric));
  assert!(!mapping_useful(NatType::Unknown));
  OK
}
