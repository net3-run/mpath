use std::{
  cell::RefCell,
  cmp::{Ordering, Reverse},
  collections::BinaryHeap,
  net::{Ipv4Addr, SocketAddr},
  rc::Rc,
  time::Instant,
};

use bytes::Bytes;
use fastrand::Rng;
use ihash::{HashMap, HashMapExt};
use mpath_core::wire::PacketKind;
use mpath_link::LinkAddr;

use super::{host::PendingTcpSyn, node::SimNode, socket::SimSocket};
use crate::{clock::SimClock, pcap::PcapWriter};

#[derive(Clone, Eq, PartialEq)]
pub(super) struct InflightPkt {
  pub(super) deliver_us: u64,
  pub(super) seq_id: u64,
  pub(super) dst_node: usize,
  pub(super) is_tcp: bool,
  pub(super) dst_ext_port: u16,
  pub(super) src_ext_sa: SocketAddr,
  pub(super) src_ext_link: LinkAddr,
  pub(super) payload: Bytes,
  pub(super) ecn: u8,
}

impl Ord for InflightPkt {
  fn cmp(&self, other: &Self) -> Ordering {
    self
      .deliver_us
      .cmp(&other.deliver_us)
      .then_with(|| self.seq_id.cmp(&other.seq_id))
  }
}

impl PartialOrd for InflightPkt {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

/// One transmitted datagram's decoded header identity, recorded while tracing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimPacketTrace {
  pub node_id: usize,
  pub kind: PacketKind,
  pub pkt_seq: u32,
  pub len: usize,
}

/// Deterministic discrete-event network simulator owning clock, PRNG, NATs, shapers, and sockets.
pub struct SimWorldInner {
  pub clock: SimClock,
  pub rng: Rng,
  pub(super) node_li: Vec<SimNode>,
  pub(super) sock_li: Vec<SimSocket>,
  pub(super) sock_by_addr: HashMap<(usize, bool, u16), usize>,
  pub(super) node_by_ip: HashMap<Ipv4Addr, usize>,
  pub(super) inflight: BinaryHeap<Reverse<InflightPkt>>,
  pub(super) pending_tcp_syn: Vec<PendingTcpSyn>,
  pub(super) pcap: Option<PcapWriter<Vec<u8>>>,
  pub(super) trace: Option<Vec<SimPacketTrace>>,
  pub(super) seq_id: u64,
  pub(super) next_link_id: u32,
}

/// Shared handle to a deterministic virtual network world.
#[derive(Clone)]
pub struct SimWorld {
  pub(super) inner: Rc<RefCell<SimWorldInner>>,
}

impl SimWorld {
  #[must_use]
  pub fn new(seed: u64) -> Self {
    Self {
      inner: Rc::new(RefCell::new(SimWorldInner {
        clock: SimClock::new(Instant::now()),
        rng: Rng::with_seed(seed),
        node_li: Vec::new(),
        sock_li: Vec::new(),
        sock_by_addr: HashMap::new(),
        node_by_ip: HashMap::new(),
        inflight: BinaryHeap::new(),
        pending_tcp_syn: Vec::new(),
        pcap: None,
        trace: None,
        seq_id: 0,
        next_link_id: 1,
      })),
    }
  }

  /// Enables in-memory libpcap capture across all delivered simulated packets.
  pub fn enable_pcap(&self) {
    let inner = &mut *self.inner.borrow_mut();
    if let Ok(writer) = PcapWriter::new(Vec::new()) {
      inner.pcap = Some(writer);
    }
  }

  /// Consumes and returns captured libpcap bytes if capture was enabled.
  #[must_use]
  pub fn take_pcap(&self) -> Option<Vec<u8>> {
    self
      .inner
      .borrow_mut()
      .pcap
      .take()
      .map(PcapWriter::into_inner)
  }

  /// Enables per-datagram header tracing for FEC/overhead assertions.
  pub fn enable_trace(&self) {
    self.inner.borrow_mut().trace = Some(Vec::new());
  }

  /// Consumes the recorded datagram traces if tracing was enabled.
  #[must_use]
  pub fn take_trace(&self) -> Vec<SimPacketTrace> {
    self.inner.borrow_mut().trace.take().unwrap_or_default()
  }
}
