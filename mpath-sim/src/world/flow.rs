use std::{
  future::Future,
  pin::pin,
  task::{Context, Poll, Waker},
  time::{Duration, Instant},
};

use mpath_core::{MpSession, Role};
use mpath_link::{LinkAddr, LinkCaps};

use super::{SimLink, SimWorld};
use crate::{
  dur_to_us,
  error::{Error, Result},
};

const BIND_CACHE_MAX: usize = 32;
const MIN_STEP_US: u64 = 100;
const MIN_STEP: Duration = Duration::from_micros(MIN_STEP_US);

/// Settled outputs of the two futures driven by [`run_pair`].
pub type PairOutput<A, B> = (<A as Future>::Output, <B as Future>::Output);

/// Executes two single-threaded async futures over a [`SimWorld`] until both settle.
pub fn run_pair<A: Future, B: Future>(
  world: &SimWorld,
  a: A,
  b: B,
  max_sim_dur: Duration,
) -> Result<PairOutput<A, B>> {
  let waker = Waker::noop();
  let mut cx = Context::from_waker(waker);
  let mut a = pin!(a);
  let mut b = pin!(b);
  let mut out_a = None;
  let mut out_b = None;
  let max_us = dur_to_us(max_sim_dur);
  let start_us = world.inner.borrow().clock.now_us();

  for _ in 0..20_000 {
    if out_a.is_none()
      && let Poll::Ready(res) = a.as_mut().poll(&mut cx)
    {
      out_a = Some(res);
    }
    if out_b.is_none()
      && let Poll::Ready(res) = b.as_mut().poll(&mut cx)
    {
      out_b = Some(res);
    }
    if let (Some(_), Some(_)) = (&out_a, &out_b)
      && let (Some(a_res), Some(b_res)) = (out_a.take(), out_b.take())
    {
      return Ok((a_res, b_res));
    }
    if world.inner.borrow().clock.now_us().saturating_sub(start_us) > max_us {
      return Err(Error::Stalled);
    }
    if !world.step(5_000) {
      world
        .inner
        .borrow_mut()
        .clock
        .advance_by(Duration::from_millis(1));
    }
  }
  Err(Error::Stalled)
}

fn route_or_add_path(
  session: &mut MpSession,
  link_idx: usize,
  caps: LinkCaps,
  src: LinkAddr,
  now: Instant,
) -> Option<usize> {
  let idx16 = u16::try_from(link_idx).ok()?;
  for path_id in 0..session.path_li_len() {
    if session.path_bind(path_id) == Some((idx16, src)) {
      return Some(path_id);
    }
  }
  if session.path_li_len() < session.path_max()
    && (session.role() == Role::Server || session.is_known_peer(src))
  {
    return session.add_path_with_caps(idx16, src, caps, now).ok();
  }
  None
}

/// One client/server [`MpSession`] pair plus the links carrying its paths.
/// Several flows can share one [`SimWorld`] node (and thus one bottleneck
/// shaper) to model a dumbbell cross-traffic scenario.
pub struct SimFlow<'a> {
  pub cli: &'a mut MpSession,
  pub srv: &'a mut MpSession,
  pub cli_link_li: &'a [SimLink],
  pub srv_link_li: &'a [SimLink],
}

/// Pumps two sans-I/O [`MpSession`] endpoints over paired [`SimLink`] arrays in virtual time.
pub fn drive_session_pair(
  world: &SimWorld,
  cli: &mut MpSession,
  srv: &mut MpSession,
  cli_link_li: &[SimLink],
  srv_link_li: &[SimLink],
  step: Duration,
) {
  let now = world.now();
  let wake_dur = pump_pair(
    world,
    &mut SimFlow {
      cli,
      srv,
      cli_link_li,
      srv_link_li,
    },
    now,
    step,
  );
  advance(world, wake_dur);
}

/// Pumps several session pairs that may share one bottleneck node, advancing
/// virtual time once per round so the queue is shared in arrival order.
pub fn drive_flow_li(world: &SimWorld, flow_li: &mut [SimFlow<'_>], step: Duration) {
  let now = world.now();
  let mut wake_dur = step;
  for flow in flow_li.iter_mut() {
    let pair_dur = pump_pair(world, flow, now, step);
    wake_dur = wake_dur.min(pair_dur);
  }
  advance(world, wake_dur);
}

fn pump_rx(world: &SimWorld, sess: &mut MpSession, link_li: &[SimLink], now: Instant) {
  for (link_idx, link) in link_li.iter().enumerate() {
    while let Some((src, data, ecn)) = world.try_recv_meta(link) {
      if let Some(path_id) = route_or_add_path(sess, link_idx, link.meta.caps, src, now) {
        let _ = sess.on_datagram_bytes_ecn(path_id, data, ecn, now);
      }
    }
  }
}

fn pump_tx(world: &SimWorld, sess: &mut MpSession, link_li: &[SimLink], now: Instant) {
  let mut bind_li: [Option<(u16, LinkAddr)>; BIND_CACHE_MAX] = [None; BIND_CACHE_MAX];
  let cnt = sess.path_li_len().min(BIND_CACHE_MAX);
  for (id, slot) in bind_li.iter_mut().enumerate().take(cnt) {
    *slot = sess.path_bind(id);
  }
  sess.poll_transmit(now, &mut |path_id, buf| {
    if let Some(Some((link_idx, remote))) = bind_li.get(path_id)
      && let Some(link) = link_li.get(usize::from(*link_idx))
    {
      let _ = world.send_packet(link.sock_id, remote, buf);
      buf.len()
    } else {
      0
    }
  });
}

/// Drains inbound datagrams and emits one transmit round for a session pair,
/// returning the earliest timer interval either endpoint wants to wake on.
fn pump_pair(world: &SimWorld, flow: &mut SimFlow<'_>, now: Instant, step: Duration) -> Duration {
  pump_rx(world, flow.cli, flow.cli_link_li, now);
  pump_rx(world, flow.srv, flow.srv_link_li, now);
  pump_tx(world, flow.cli, flow.cli_link_li, now);
  pump_tx(world, flow.srv, flow.srv_link_li, now);

  let next_wake = [flow.cli.next_timer(now), flow.srv.next_timer(now)]
    .into_iter()
    .flatten()
    .min();
  next_wake.map_or(step, |t| {
    t.saturating_duration_since(now).max(MIN_STEP).min(step)
  })
}

fn advance(world: &SimWorld, step_dur: Duration) {
  let step_us = dur_to_us(step_dur).max(MIN_STEP_US);
  if !world.step(step_us) {
    world.inner.borrow_mut().clock.advance_by(step_dur);
  }
}
