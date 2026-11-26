use std::{
  io::{self, Write},
  net::{IpAddr, Ipv4Addr, SocketAddr},
  time::Duration,
};

const PCAP_MAGIC: u32 = 0xA1B2_C3D4;
const PCAP_VER_MAJOR: u16 = 2;
const PCAP_VER_MINOR: u16 = 4;
const LINKTYPE_RAW_IP: u32 = 101;
const SNAP_LEN: u32 = 65535;

/// Lightweight libpcap binary writer encapsulating simulated UDP frames for Wireshark inspection.
pub struct PcapWriter<W: Write> {
  inner: W,
  pkt_cnt: u64,
}

impl<W: Write> PcapWriter<W> {
  /// Writes the 24-byte libpcap global header immediately.
  pub fn new(mut inner: W) -> io::Result<Self> {
    let mut hdr = [0u8; 24];
    hdr[0..4].copy_from_slice(&PCAP_MAGIC.to_le_bytes());
    hdr[4..6].copy_from_slice(&PCAP_VER_MAJOR.to_le_bytes());
    hdr[6..8].copy_from_slice(&PCAP_VER_MINOR.to_le_bytes());
    // zone = 0, sigfigs = 0
    hdr[16..20].copy_from_slice(&SNAP_LEN.to_le_bytes());
    hdr[20..24].copy_from_slice(&LINKTYPE_RAW_IP.to_le_bytes());
    inner.write_all(&hdr)?;
    Ok(Self { inner, pkt_cnt: 0 })
  }

  /// Appends one simulated UDP packet at virtual timestamp `at`.
  pub fn write_udp(
    &mut self,
    at: Duration,
    src: SocketAddr,
    dst: SocketAddr,
    payload: &[u8],
  ) -> io::Result<()> {
    let src_v4 = match src.ip() {
      IpAddr::V4(ip) => ip,
      IpAddr::V6(_) => Ipv4Addr::LOCALHOST,
    };
    let dst_v4 = match dst.ip() {
      IpAddr::V4(ip) => ip,
      IpAddr::V6(_) => Ipv4Addr::LOCALHOST,
    };

    let udp_len = u16::try_from(8 + payload.len()).unwrap_or(u16::MAX);
    let total_len = u16::try_from(20 + usize::from(udp_len)).unwrap_or(u16::MAX);

    let mut ip_udp = [0u8; 28];
    ip_udp[0] = 0x45;
    ip_udp[2..4].copy_from_slice(&total_len.to_be_bytes());
    ip_udp[8] = 64;
    ip_udp[9] = 17; // UDP
    ip_udp[12..16].copy_from_slice(&src_v4.octets());
    ip_udp[16..20].copy_from_slice(&dst_v4.octets());
    ip_udp[20..22].copy_from_slice(&src.port().to_be_bytes());
    ip_udp[22..24].copy_from_slice(&dst.port().to_be_bytes());
    ip_udp[24..26].copy_from_slice(&udp_len.to_be_bytes());

    let rec_len = u32::try_from(28 + payload.len()).unwrap_or(SNAP_LEN);
    let ts_sec = u32::try_from(at.as_secs()).unwrap_or(u32::MAX);
    let ts_usec = at.subsec_micros();

    let mut rec = [0u8; 16];
    rec[0..4].copy_from_slice(&ts_sec.to_le_bytes());
    rec[4..8].copy_from_slice(&ts_usec.to_le_bytes());
    rec[8..12].copy_from_slice(&rec_len.to_le_bytes());
    rec[12..16].copy_from_slice(&rec_len.to_le_bytes());

    self.inner.write_all(&rec)?;
    self.inner.write_all(&ip_udp)?;
    self.inner.write_all(payload)?;
    self.pkt_cnt += 1;
    Ok(())
  }

  #[must_use]
  pub const fn pkt_cnt(&self) -> u64 {
    self.pkt_cnt
  }

  pub fn flush(&mut self) -> io::Result<()> {
    self.inner.flush()
  }

  #[must_use]
  pub fn into_inner(self) -> W {
    self.inner
  }
}
