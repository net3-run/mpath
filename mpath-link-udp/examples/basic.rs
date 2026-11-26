//! Demonstrates binding a 4-port `UdpLink` pool and querying kernel metadata.

use mpath_link::{DatagramLink, LinkId, LinkKind};
use mpath_link_udp::{UdpConfig, UdpLink};

fn main() -> mpath_link_udp::Result<()> {
  let cfg = UdpConfig {
    port_cnt: 4,
    ..UdpConfig::default()
  };
  let mut link = UdpLink::bind(&cfg, LinkId(1), LinkKind::UdpV4)?;
  assert_eq!(link.pool().port_cnt(), 4);

  let mut rx_buf = [0u8; 2048];
  let _ = link.try_recv(&mut rx_buf);
  link.close();
  Ok(())
}
