use std::{
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  time::Duration,
};

use hio::{net::try_current_net_core, tcp::TcpListener};
use mpath_codec::{
  Decode, Encode, Reader, Result as CodecResult, Writer, decode_vec_bounded, encode_slice,
};
use mpath_ctl::{ControlChannel, ControlMsg};
use mpath_link::{LinkAddr, LinkKind};
use mpath_nat::NatType;
use mpath_pubip::{BUILTIN_STUN_V4_LI, BUILTIN_STUN_V6_LI, reflect_tcp_socket};
use mpath_punch::{
  CtlPunchSignal, PunchContext, PunchProfile, PunchStrategy, PunchedPath, TcpPuncher,
};

use crate::{
  Result,
  carrier::BootCarrier,
  pool::{discover_local_ip, push_cand},
  race::{CLIENT_GLARE_NONCE, SERVER_GLARE_NONCE},
};

mod dial;
mod sim;

pub use dial::dial_mux_tcp_any;
pub(crate) use dial::{accept_server_tcp, dial_server_tcp};
pub use sim::obfs_tcp_sim_open;

/// Client asks the server to enter synchronized TCP simultaneous open.
pub const MSG_TCP_PUNCH_REQ: u16 = 0x8103;

const TCP_STUN_WAIT: Duration = Duration::from_millis(1200);
const TCP_PUNCH_TIMEOUT: Duration = Duration::from_secs(6);
pub(crate) const TCP_DIRECT_CONNECT_MAX: Duration = Duration::from_secs(3);

/// Wire-encoded candidate list produced by [`prepare_tcp_punch`] for RPC/SSH signaling.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TcpPunchCand {
  pub addr_li: Vec<LinkAddr>,
}

impl Encode for TcpPunchCand {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    encode_slice(w, &self.addr_li, 16)
  }
}

impl<'de> Decode<'de> for TcpPunchCand {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      addr_li: decode_vec_bounded(r, 16)?,
    })
  }
}

/// Local reusable bind address plus external STUN-reflected candidates for TCP simultaneous open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedTcpPunch {
  pub local_bind: LinkAddr,
  pub cand: TcpPunchCand,
}

/// Probes TCP NAT reflection (`reflect_tcp_socket`) or falls back to a reused local bind.
pub async fn prepare_tcp_punch(peer_ip: IpAddr, _nonce: u64) -> PreparedTcpPunch {
  let is_v6 = peer_ip.is_ipv6();
  let loopback_ip = if is_v6 {
    IpAddr::V6(Ipv6Addr::LOCALHOST)
  } else {
    IpAddr::V4(Ipv4Addr::LOCALHOST)
  };
  let unspec_ip = if is_v6 {
    IpAddr::V6(Ipv6Addr::UNSPECIFIED)
  } else {
    IpAddr::V4(Ipv4Addr::UNSPECIFIED)
  };
  let local_ip = if peer_ip.is_loopback() {
    peer_ip
  } else {
    discover_local_ip(peer_ip).unwrap_or(unspec_ip)
  };
  let bind_sa = SocketAddr::new(local_ip, 0);

  let mut cand_li = Vec::with_capacity(3);
  let mut actual_opt = None;
  if !peer_ip.is_loopback() {
    let stun_sa_li: Vec<SocketAddr> = if is_v6 {
      BUILTIN_STUN_V6_LI.iter().map(|spec| spec.addr).collect()
    } else {
      BUILTIN_STUN_V4_LI.iter().map(|spec| spec.addr).collect()
    };
    match reflect_tcp_socket(bind_sa, &stun_sa_li, TCP_STUN_WAIT).await {
      Ok((actual, mapped)) if mapped == actual => {
        actual_opt = Some(LinkAddr::from_tcp_addr(actual));
        push_cand(&mut cand_li, LinkAddr::from_tcp_addr(actual), 120, false);
      }
      Ok((actual, mapped)) => {
        actual_opt = Some(LinkAddr::from_tcp_addr(actual));
        push_cand(&mut cand_li, LinkAddr::from_tcp_addr(mapped), 120, true);
        push_cand(&mut cand_li, LinkAddr::from_tcp_addr(actual), 100, false);
      }
      Err(_) => {}
    }
  }
  if actual_opt.is_none() {
    // On 127.0.0.2 or unaliased loopback addresses, fall back to standard ::1 / 127.0.0.1.
    let fallback_sa = SocketAddr::new(
      if peer_ip.is_loopback() {
        loopback_ip
      } else {
        unspec_ip
      },
      0,
    );
    if let Some(core) = try_current_net_core()
      && let Ok(listener) = TcpListener::bind_reused(core.clone(), bind_sa)
        .or_else(|_| TcpListener::bind_reused(core, fallback_sa))
      && let Ok(local) = listener.local_addr()
    {
      let la = LinkAddr::from_tcp_addr(local);
      actual_opt = Some(la);
      if !local.ip().is_unspecified() {
        push_cand(&mut cand_li, la, 100, false);
      }
    }
  }
  let local_bind = actual_opt.unwrap_or_else(|| {
    let mut la = LinkAddr::unspec(if is_v6 {
      LinkKind::TcpV6
    } else {
      LinkKind::TcpV4
    });
    la.port_hint = 35_000;
    la
  });
  let addr_li: Vec<LinkAddr> = cand_li.into_iter().map(|c| c.addr).collect();
  PreparedTcpPunch {
    local_bind,
    cand: TcpPunchCand { addr_li },
  }
}

/// Builds the local punch profile.
///
/// The reflected (STUN-mapped) candidates must stay `reflexive` so
/// `TcpPuncher::pick_local_bind` never tries to bind a public NAT address; only
/// the real local endpoint is bindable.
fn to_punch_profile(cand_li: &[LinkAddr], local_bind: LinkAddr, nonce: u64) -> PunchProfile {
  let mut cand = Vec::with_capacity(cand_li.len());
  for &addr in cand_li {
    push_cand(&mut cand, addr, 100, addr != local_bind);
  }
  PunchProfile::new(NatType::FullCone, 0, nonce, cand)
}

struct TcpPunchRun {
  peer_ip: IpAddr,
  local_nonce: u64,
  remote_prof: PunchProfile,
  session_token: u64,
  io_timeout: Duration,
  initiate: bool,
}

async fn run_tcp_punch<Ctl: ControlChannel, C: BootCarrier>(
  ctl: &Ctl,
  carrier: C,
  run: TcpPunchRun,
) -> Result<Vec<PunchedPath<C::Link>>> {
  let prep = prepare_tcp_punch(run.peer_ip, run.local_nonce).await;
  let local_prof = to_punch_profile(&prep.cand.addr_li, prep.local_bind, run.local_nonce);
  let host = carrier.make_host();
  let signal = CtlPunchSignal::new(ctl);
  let pctx = PunchContext::new(
    &host,
    &signal,
    run.session_token,
    &local_prof,
    &run.remote_prof,
    TCP_PUNCH_TIMEOUT.min(run.io_timeout),
  );
  let puncher = TcpPuncher::default();
  if run.initiate {
    Ok(puncher.initiate(&pctx).await?)
  } else {
    Ok(puncher.respond(&pctx).await?)
  }
}

/// Client-side synchronized TCP simultaneous open over [`ControlChannel`] (generic over `BootCarrier`).
pub async fn client_tcp_punch<Ctl: ControlChannel, C: BootCarrier>(
  ctl: &Ctl,
  carrier: C,
  peer_ip: IpAddr,
  peer_tcp_port: u16,
  session_token: u64,
  io_timeout: Duration,
) -> Result<Vec<PunchedPath<C::Link>>> {
  ctl
    .send(&ControlMsg::new(MSG_TCP_PUNCH_REQ, 1, Vec::new()))
    .await?;
  let mut remote_cand = Vec::with_capacity(1);
  if peer_tcp_port != 0 {
    push_cand(
      &mut remote_cand,
      LinkAddr::from_tcp_addr(SocketAddr::new(peer_ip, peer_tcp_port)),
      100,
      true,
    );
  }
  run_tcp_punch(
    ctl,
    carrier,
    TcpPunchRun {
      peer_ip,
      local_nonce: CLIENT_GLARE_NONCE,
      remote_prof: PunchProfile::new(NatType::FullCone, 0, SERVER_GLARE_NONCE, remote_cand),
      session_token,
      io_timeout,
      initiate: true,
    },
  )
  .await
}

/// Server-side synchronized TCP simultaneous open answering `MSG_TCP_PUNCH_REQ`.
pub async fn server_tcp_punch<Ctl: ControlChannel, C: BootCarrier>(
  ctl: &Ctl,
  carrier: C,
  peer_ip: IpAddr,
  session_token: u64,
  io_timeout: Duration,
) -> Result<Vec<PunchedPath<C::Link>>> {
  run_tcp_punch(
    ctl,
    carrier,
    TcpPunchRun {
      peer_ip,
      local_nonce: SERVER_GLARE_NONCE,
      remote_prof: PunchProfile::new(NatType::FullCone, 0, CLIENT_GLARE_NONCE, Vec::new()),
      session_token,
      io_timeout,
      initiate: false,
    },
  )
  .await
}
