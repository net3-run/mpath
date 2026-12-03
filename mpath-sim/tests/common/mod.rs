use std::time::Duration;

use aok::anyhow;
use mpath_core::{MpConfig, MpSession, Role};
use mpath_link::{LinkCaps, LinkKind};
use mpath_sim::{SimLink, SimWorld, drive_session_pair};

/// Generates deterministic pseudo-random test payload bytes.
pub fn make_payload(len: usize, seed: u64) -> Vec<u8> {
  let mut out = Vec::with_capacity(len);
  let mut x = seed;
  while out.len() < len {
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    let b = x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
    let take = b.len().min(len - out.len());
    out.extend_from_slice(&b[..take]);
  }
  out
}

/// N simulated paths with their paired client/server sessions.
pub struct SimPair {
  pub cli: MpSession,
  pub srv: MpSession,
  pub cli_link_li: Vec<SimLink>,
  pub srv_link_li: Vec<SimLink>,
}

/// Binds one UDP socket per port on each side and registers every server port
/// as a client path.
pub fn setup_pair(
  world: &SimWorld,
  cli_node: usize,
  srv_node: usize,
  cli_port_li: &[u16],
  srv_port_li: &[u16],
  cfg: MpConfig,
) -> aok::Result<SimPair> {
  let cli_link_li: Vec<SimLink> = cli_port_li
    .iter()
    .map(|&port| world.bind_socket(cli_node, false, port))
    .collect::<Result<_, _>>()?;
  let srv_link_li: Vec<SimLink> = srv_port_li
    .iter()
    .map(|&port| world.bind_socket(srv_node, false, port))
    .collect::<Result<_, _>>()?;
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), cli_port_li.to_vec(), t0)?;
  let srv = MpSession::new(Role::Server, cfg, srv_port_li.to_vec(), t0)?;
  for (i, &port) in srv_port_li.iter().enumerate() {
    let addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, port);
    cli.add_path_with_caps(i as u16, addr, LinkCaps::NONE, t0)?;
  }
  Ok(SimPair {
    cli,
    srv,
    cli_link_li,
    srv_link_li,
  })
}

/// Pumps both sessions until the handshake reaches `Active` or `max_sim` lapses.
pub fn pump_handshake(world: &SimWorld, pair: &mut SimPair, max_sim: Duration) -> aok::Result<()> {
  let step = Duration::from_millis(2);
  while !pair.cli.is_active() || !pair.srv.is_active() {
    if world.elapsed() > max_sim {
      return Err(anyhow!("handshake stalled at {:?}", world.elapsed()));
    }
    drive_session_pair(
      world,
      &mut pair.cli,
      &mut pair.srv,
      &pair.cli_link_li,
      &pair.srv_link_li,
      step,
    );
  }
  Ok(())
}
