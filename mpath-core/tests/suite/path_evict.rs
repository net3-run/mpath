//! Bounded path-table recycling: a roaming endpoint must be able to replace
//! dead path slots forever without growing the table, losing unacked bytes or
//! stranding the peer's cumulative `una`.
//!
//! A replacement continues the retired slot's wire identity (same slot id and
//! sequence space), so the peer's `una`/SACK state and any in-flight copies
//! stay valid — the same guarantee `rebind_path` gives for a NAT move.

use std::time::{Duration, Instant};

use aok::{OK, Void};
use ihash::{HashSet, HashSetExt};
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkAddr, LinkCaps};

use super::sim::{BUDGET, STEP_MS, Sim, Sink, expect_stream, fill_block, small_cfg};

const PATH_MAX: usize = 8;
/// Roams the table must survive; `PATH_MAX` is only 8 here so this is 6x over.
const ROAM_CNT: u32 = 48;
fn roam_cfg() -> MpConfig {
  MpConfig {
    path_max: PATH_MAX,
    ..small_cfg()
  }
}

/// Asserts every live path owns a distinct 7-bit wire slot.
fn assert_unique_slots(sess: &MpSession) {
  let mut seen = HashSet::new();
  for id in 0..sess.path_cnt() {
    let Some((_, remote)) = sess.path_bind(id) else {
      continue;
    };
    // A retired path is inert; only slots of real paths must be unique.
    if sess.debug_path_retired(id) {
      continue;
    }
    let slot = sess.debug_path_slot(id).expect("live path has a slot");
    assert!(
      seen.insert(slot),
      "slot {slot} reused by live path {id} ({remote:?})"
    );
  }
}

#[test]
fn path_table_recycles_past_its_capacity() -> Void {
  let now = Instant::now();
  let mut sess = MpSession::new(Role::Client, roam_cfg(), vec![40_000], now)?;
  for id in 0..PATH_MAX {
    let link_idx = u16::try_from(id).expect("fits");
    let port = 41_000 + u16::try_from(id).expect("fits");
    sess.register_peer_addr(LinkAddr::loopback_v4(port));
    assert_eq!(
      sess.add_path(link_idx, LinkAddr::loopback_v4(port), now)?,
      id
    );
  }
  assert_eq!(sess.path_cnt(), PATH_MAX);
  assert_eq!(sess.free_path_slot_cnt(), 0);
  // A full table refuses to append even when a retired slot exists: taking a
  // slot over is explicit so callers can re-bind their per-path handles.
  assert!(
    sess
      .add_path(0, LinkAddr::loopback_v4(40_999), now)
      .is_err()
  );

  // Replace one dead slot per roam. The table never grows, the replacement
  // lands in the freed index, and it inherits the retired slot's wire identity.
  for roam in 0..ROAM_CNT {
    let victim = 1 + usize::try_from(roam).expect("fits") % (PATH_MAX - 1);
    sess.on_path_lost(victim, now);
    let old_slot = sess.debug_path_slot(victim).expect("slot");
    let retired = sess
      .retire_path(victim, now)
      .expect("dead path is retirable");
    assert_eq!(retired.path_id, victim);
    assert_eq!(retired.slot, old_slot);
    assert!(sess.debug_path_retired(victim), "slot stayed live");
    assert_eq!(sess.free_path_slot_cnt(), 1);
    let port = 42_000 + u16::try_from(roam).expect("fits");
    sess.add_path_at(
      retired.path_id,
      u16::try_from(roam).expect("fits"),
      LinkAddr::loopback_v4(port),
      LinkCaps::NONE,
      0,
      now,
    )?;
    assert!(!sess.debug_path_retired(victim), "slot was not taken over");
    assert_eq!(sess.path_cnt(), PATH_MAX, "table grew past path_max");
    assert_eq!(
      sess.debug_path_slot(victim),
      Some(old_slot),
      "replacement must continue the retired slot's wire identity"
    );
    assert_eq!(sess.free_path_slot_cnt(), 0);
    assert_unique_slots(&sess);
  }

  OK
}

#[test]
fn stale_selection_prefers_the_longest_dead_path_and_keeps_the_last_live() -> Void {
  let now = Instant::now();
  let mut sess = MpSession::new(Role::Client, roam_cfg(), vec![40_000], now)?;
  for id in 0..PATH_MAX {
    let port = 44_000 + u16::try_from(id).expect("fits");
    sess.add_path(
      u16::try_from(id).expect("fits"),
      LinkAddr::loopback_v4(port),
      now,
    )?;
  }
  // Nothing is live yet, so every path is a dead candidate and the oldest one
  // is picked first.
  let first = sess.retire_stale_path(now).expect("dead path");
  assert_eq!(first.path_id, 0);
  // Retiring a slot twice is a no-op rather than a second candidate.
  assert!(sess.retire_path(first.path_id, now).is_none());

  // The last remaining slot is never a candidate: a session must always keep
  // one path, so a replacement has somewhere to land.
  for _ in 1..PATH_MAX - 1 {
    sess.retire_stale_path(now).expect("dead path");
  }
  let last = (0..sess.path_cnt())
    .find(|&id| !sess.debug_path_retired(id))
    .expect("one path survives");
  assert_eq!(sess.retire_stale_path(now), None);
  assert!(sess.retire_path(last, now).is_none());
  OK
}

/// 48 consecutive roams during a live transfer: the table stays bounded, every
/// byte is delivered in order, and the server's cumulative `una` keeps moving.
///
/// A roam marks the old link lost on both ends (which reinjects its unacked
/// bytes onto the siblings), reclaims the slot, and punches a replacement path
/// into the same index with a fresh wire identity.
#[test]
fn forty_eight_roams_deliver_every_byte() -> Void {
  let mut sim = Sim::new(roam_cfg());
  let block_len = 32 * 1024;
  let blocks: u32 = 64; // 2 MiB
  let expect_byte = u64::from(blocks) * block_len as u64;
  let stream = sim.client().open_stream(StreamClass::Highspeed, true);
  for i in 0..blocks {
    sim.client().queue_send(stream, fill_block(i, block_len))?;
  }
  sim.client().finish_stream(stream)?;

  let mut sink = Sink::default();
  let mut roams = 0u32;
  let mut steps = 0u64;
  let mut port_off = 10u16;
  let mut max_una = 0u32;
  let end = sim.run_until(|sim| {
    sim.drain_server(&mut sink);
    max_una = max_una.max(sim.server().debug_una(0));
    steps += 1;
    let now = sim.t0 + Duration::from_millis(steps * STEP_MS);
    if roams < ROAM_CNT && steps % 20 == 0 {
      if sim.client().path_cnt() < PATH_MAX {
        sim.add_pair(port_off, now).expect("grow the path table");
        roams += 1;
      } else {
        // Roam: the old link dies on both ends, then its slot is reclaimed.
        let victim = 1 + usize::try_from(roams).expect("fits") % (PATH_MAX - 1);
        for path in (0..PATH_MAX - 1).map(|k| 1 + (victim + k) % (PATH_MAX - 1)) {
          sim.client().on_path_lost(path, now);
          sim.server().on_path_lost(path, now);
          if sim.retire_pair(path, now) {
            assert!(
              sim.replace_pair(path, port_off, now),
              "roam must take the retired slot over"
            );
            roams += 1;
            break;
          }
        }
      }
      port_off += 1;
      assert!(sim.client().path_cnt() <= PATH_MAX, "table overflow");
    }
    sink.fin(stream)
  });

  assert_eq!(
    roams, ROAM_CNT,
    "not every roam ran before the budget ended"
  );
  let got = sink.byte(stream);
  assert_eq!(got, expect_byte, "stream bytes missing after roaming");
  assert_eq!(
    sink.data_of.get(&stream).map(Vec::as_slice),
    Some(expect_stream(0, block_len, blocks).as_slice()),
    "roaming corrupted the delivered byte stream"
  );
  assert!(max_una > 0, "peer una never advanced across the roams");
  assert!(
    end - sim.t0 < BUDGET,
    "roaming transfer exceeded the virtual budget"
  );
  assert_eq!(
    sim.client().path_cnt(),
    PATH_MAX,
    "table did not stay capped"
  );
  OK
}
