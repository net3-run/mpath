use std::{net::SocketAddr, time::Instant};

use aok::{OK, Void};
use mpath_cc::CongestionMode;
use mpath_codec::{Reader, Writer};
use mpath_core::{
  MpConfig, MpSession, Role,
  wire::{CAP_MTU_PROBE, CAP_MULTI_PATH, Frame, Header, HelloAck, PacketKind},
};
use mpath_link::LinkAddr;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn plan_peer_port_expansion_keeps_all_arbitrary_ports_at_exact_path_max() -> Void {
  let cli_cfg = MpConfig {
    path_max: 4,
    ..Default::default()
  };
  let now = Instant::now();
  let cli_port_li = vec![41_001, 52_007, 39_113, 60_555];
  let srv_port_li = vec![49_102, 54_311, 38_219, 61_004];
  let entry_sa: SocketAddr = format!("127.0.0.1:{}", srv_port_li[0]).parse()?;
  let entry_addr = LinkAddr::from_socket_addr(entry_sa);

  let mut cli = MpSession::new(Role::Client, cli_cfg, cli_port_li, now)?;
  cli.register_peer_addr(entry_addr);
  let base_id = cli.add_path(0, entry_addr, now)?;
  assert_eq!(base_id, 0);

  let mut pkt_li = Vec::new();
  cli.poll_transmit(now, &mut |_, bytes: &[u8]| {
    pkt_li.push(bytes.to_vec());
    bytes.len()
  });
  let mut rd = Reader::new(&pkt_li[0]);
  let first_hdr = Header::decode(&mut rd)?;
  assert_eq!(first_hdr.kind, PacketKind::Hello);
  let Frame::Hello(hello) = Frame::decode(first_hdr.kind, &mut rd)? else {
    panic!("expected Hello frame");
  };

  let srv_cfg = MpConfig {
    path_max: 4,
    ..Default::default()
  };
  let srv = MpSession::new(Role::Server, srv_cfg, srv_port_li.clone(), now)?;
  let ack = HelloAck {
    nonce: [0x11; 16],
    nonce_echo: hello.nonce,
    conv_id: srv.conv(),
    port_li: srv_port_li.clone(),
    caps: CAP_MULTI_PATH | CAP_MTU_PROBE,
    mtu: 1472,
    init_wnd: 1024 * 1024,
    cc_mode: CongestionMode::Highspeed,
  };
  let mut wire = vec![0u8; 512];
  let wire_len = {
    let mut enc = Writer::new(&mut wire);
    Header::new(PacketKind::HelloAck, srv.conv(), 0).encode(&mut enc)?;
    Frame::HelloAck(Box::new(ack)).encode(&mut enc)?;
    enc.position()
  };
  cli.on_datagram(0, &wire[..wire_len], now)?;
  assert!(cli.is_active());

  let extra = cli.plan_peer_port_expansion(entry_addr, 4);
  assert_eq!(extra.len(), 3);
  for (link_idx, addr) in &extra {
    cli.add_path(u16::try_from(*link_idx).expect("fits u16"), *addr, now)?;
  }
  let mut got_port_li: Vec<u16> = (0..cli.path_cnt())
    .filter_map(|id| cli.path_bind(id).map(|(_, a)| a.port_hint))
    .collect();
  got_port_li.sort_unstable();
  let mut expected_port_li = srv_port_li;
  expected_port_li.sort_unstable();
  assert_eq!(got_port_li, expected_port_li);
  OK
}
