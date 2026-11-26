//! Heterogeneous-RTT multipath scheduling: ECF completes on the low-latency
//! lane, while the BLEST guard keeps an ordered stream off a slow lane's tail.

use std::time::Duration;

use aok::{OK, Void};
use mpath_core::StreamClass;

use super::sim::{Sim, Sink, expect_stream, fill_block, small_cfg};

const FAST_PROP: Duration = Duration::from_millis(5);
const SLOW_PROP: Duration = Duration::from_millis(60);
const BLOCK_LEN: usize = 16 * 1024;

fn skewed_sim() -> Sim {
  let mut sim = Sim::new(small_cfg());
  sim.set_path_loss([0, 0]);
  sim.set_path_prop([FAST_PROP, SLOW_PROP]);
  sim
}

/// ECF ranks by expected completion, so an app-limited ordered stream must ride
/// the 10 ms LAN lane while the 120 ms public lane stays at its seeding share.
#[test]
fn skewed_rtt_ecf_prefers_fast_lane() -> Void {
  let mut sim = skewed_sim();
  let mut sink = Sink::default();
  let blocks = 64u32;
  let block_len = 4 * 1024;
  let total = u64::from(blocks) * block_len as u64;
  let id = {
    let client = sim.client();
    let id = client.open_stream(StreamClass::Highspeed, true);
    client.queue_send(id, fill_block(0x5000, block_len))?;
    id
  };
  let mut queued = 1u32;
  let mut tick = 0u32;
  sim.run_until(|sim| {
    tick += 1;
    // Trickle one block per virtual 20 ms (10 steps of 2 ms) so pacing never
    // saturates either lane and ECF sees both with headroom.
    if tick % 10 == 0 && queued < blocks {
      if sim
        .client()
        .queue_send(id, fill_block(0x5000 + queued, block_len))
        .is_ok()
      {
        queued += 1;
      }
      if queued == blocks {
        let _ = sim.client().finish_stream(id);
      }
    }
    sim.drain_server(&mut sink);
    sink.fin(id) && sink.byte(id) >= total
  });
  assert_eq!(
    sink.data_of.get(&id).map(Vec::as_slice),
    Some(expect_stream(0x5000, block_len, blocks).as_slice())
  );
  let fast = sim.data_pkt(0);
  let slow = sim.data_pkt(1);
  assert!(
    fast > slow.saturating_mul(8),
    "ECF should ride the 10 ms lane: fast={fast} slow={slow}"
  );
  OK
}

/// The BLEST head-of-line guard never deadlocks an ordered stream: even with a
/// 12x RTT skew and a saturated pipe every block arrives byte-exact.
#[test]
fn skewed_rtt_ordered_stream_stays_in_order() -> Void {
  let mut sim = skewed_sim();
  let mut sink = Sink::default();
  let blocks = 192u32;
  let total = u64::from(blocks) * BLOCK_LEN as u64;
  let id = {
    let client = sim.client();
    let id = client.open_stream(StreamClass::Highspeed, true);
    for i in 0..blocks {
      client.queue_send(id, fill_block(0x6000 + i, BLOCK_LEN))?;
    }
    client.finish_stream(id)?;
    id
  };

  let end = sim.run_until(|sim| {
    sim.drain_server(&mut sink);
    sink.fin(id) && sink.byte(id) >= total
  });
  assert!(
    end - sim.t0 < Duration::from_secs(30),
    "skewed-RTT ordered stream exceeded the virtual budget"
  );
  // Byte-exact equality proves every block was reassembled and delivered in
  // order despite the two lanes' 12x RTT skew.
  assert_eq!(
    sink.data_of.get(&id).map(Vec::as_slice),
    Some(expect_stream(0x6000, BLOCK_LEN, blocks).as_slice())
  );
  assert!(
    sink.byte(id) == total,
    "ordered stream lost {} bytes",
    total - sink.byte(id)
  );
  OK
}
