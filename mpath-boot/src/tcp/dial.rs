use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  hint::black_box,
  mem::take,
  net::SocketAddr,
  rc::Rc,
  time::{Duration, Instant},
};

use hio::{
  Either,
  buf::{LocalBuf, ReadRentExt, WriteRentExt},
  net::current_net_core,
  select, spawn_local,
  sync::{AbortSource, Notify},
  tcp::{TcpListener, TcpStream},
  time::timeout,
};
use mpath_hio::{HioLink, SlabPage, TcpLink, dial_mux_tcp};
use mpath_link::{AsyncLink, LinkAddr, LinkId};
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::PunchedPath;

use super::TCP_DIRECT_CONNECT_MAX;
use crate::{Error, Result, carrier::BootCarrier, deadline_after};

const MAX_TCP_ACCEPT_ATTEMPT_CNT: usize = 16;

struct AbortOnDrop(Rc<AbortSource>);

impl Drop for AbortOnDrop {
  fn drop(&mut self) {
    self.0.abort();
  }
}

type ObfsPunchedSlot = Rc<RefCell<Option<PunchedPath<ObfsLink<HioLink, SlabPage>>>>>;

/// Races direct `dial_mux_tcp` across all candidate server TCP addresses (public IPv4,
/// IPv6, overlay, LAN) and returns the first verified connection immediately.
pub async fn dial_mux_tcp_any(
  addr_li: &[SocketAddr],
  key: ObfsKey,
  dur: Duration,
) -> Result<PunchedPath<ObfsLink<HioLink, SlabPage>>> {
  if addr_li.is_empty() {
    return Err(Error::Timeout);
  }
  let stop = Rc::new(AbortSource::new());
  let _guard = AbortOnDrop(Rc::clone(&stop));
  let winner: ObfsPunchedSlot = Rc::new(RefCell::new(None));
  let pending = Rc::new(Cell::new(addr_li.len()));
  let notify = Rc::new(Notify::new());

  for &sa in addr_li {
    let stop_c = Rc::clone(&stop);
    let win_c = Rc::clone(&winner);
    let pend_c = Rc::clone(&pending);
    let wake_c = Rc::clone(&notify);
    spawn_local(async move {
      let started = Instant::now();
      let fut = dial_mux_tcp(sa, key, dur);
      if let Either::Right(Ok(obfs)) = select(stop_c.aborted(), fut).await {
        let mut w = win_c.borrow_mut();
        if w.is_none() {
          let wrapped = obfs.map_inner(HioLink::Tcp);
          *w = Some(PunchedPath {
            link: wrapped,
            remote: LinkAddr::from_tcp_addr(sa),
            rtt: started.elapsed(),
          });
          stop_c.abort();
        }
      }
      pend_c.set(pend_c.get().saturating_sub(1));
      wake_c.notify_one();
    })
    .detach();
  }

  let deadline = deadline_after(dur);
  loop {
    if let Some(hit) = winner.borrow_mut().take() {
      return Ok(hit);
    }
    if pending.get() == 0 {
      return Err(Error::Timeout);
    }
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() || timeout(rem, notify.notified()).await.is_err() {
      return Err(Error::Timeout);
    }
  }
}

/// Dials the server's advertised TCP listener with an authenticated token (for 1-to-1 P2P servers).
pub(crate) async fn dial_server_tcp<C: BootCarrier>(
  carrier: &C,
  remote_sa: SocketAddr,
  tcp_cnt: usize,
  io_timeout: Duration,
  expected_tok: [u8; 32],
) -> Result<Vec<PunchedPath<C::Link>>> {
  let remote_addr = LinkAddr::from_tcp_addr(remote_sa);
  let connect_budget = io_timeout.min(TCP_DIRECT_CONNECT_MAX);
  struct TcpDialState<L: AsyncLink<SlabPage>> {
    done_cnt: usize,
    path_li: Vec<PunchedPath<L>>,
    err: Option<Error>,
  }

  let deadline = deadline_after(io_timeout);
  let stop = Rc::new(AbortSource::new());
  let _stop_guard = AbortOnDrop(Rc::clone(&stop));
  let state = Rc::new(RefCell::new(TcpDialState {
    done_cnt: 0,
    path_li: Vec::with_capacity(tcp_cnt),
    err: None,
  }));
  let notify = Rc::new(Notify::new());
  let tok_buf = LocalBuf::copy_from_slice(&expected_tok);
  for idx in 0..tcp_cnt {
    let id = LinkId(u32::try_from(idx + 1).unwrap_or(u32::MAX));
    let tok = tok_buf.clone();
    let carrier_c = carrier.clone();
    let task_stop = Rc::clone(&stop);
    let task_state = Rc::clone(&state);
    let task_notify = Rc::clone(&notify);
    spawn_local(async move {
      let outcome: Result<PunchedPath<C::Link>> = async {
        let started = Instant::now();
        let rem = deadline.saturating_duration_since(started);
        if rem.is_zero() {
          return Err(Error::Timeout);
        }
        let mut stream = match select(
          task_stop.aborted(),
          timeout(
            rem.min(connect_budget),
            TcpStream::connect(current_net_core(), remote_sa),
          ),
        )
        .await
        {
          Either::Left(()) => return Err(Error::ChannelClosed),
          Either::Right(res) => res.map_err(|_| Error::Timeout)??,
        };
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
          return Err(Error::Timeout);
        }
        let write_res = match select(task_stop.aborted(), timeout(rem, stream.write_all(tok))).await
        {
          Either::Left(()) => return Err(Error::ChannelClosed),
          Either::Right(res) => res.map_err(|_| Error::Timeout)?,
        };
        write_res.0?;
        let link = TcpLink::from_stream(stream, id)?;
        Ok(PunchedPath {
          link: carrier_c.wrap_tcp(link),
          remote: remote_addr,
          rtt: started.elapsed().max(Duration::from_millis(1)),
        })
      }
      .await;
      {
        let mut st = task_state.borrow_mut();
        st.done_cnt += 1;
        match outcome {
          Ok(path) => st.path_li.push(path),
          Err(err) if st.err.is_none() => {
            st.err = Some(err);
            task_stop.abort();
          }
          Err(_) => {}
        }
      }
      task_notify.notify_one();
    })
    .detach();
  }
  let mut out = Vec::with_capacity(tcp_cnt);
  loop {
    {
      let mut st = state.borrow_mut();
      if let Some(err) = st.err.take() {
        return Err(err);
      }
      if st.done_cnt >= tcp_cnt {
        out.append(&mut st.path_li);
        break;
      }
    }
    let wait = notify.notified();
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() || timeout(rem, wait).await.is_err() {
      stop.abort();
      return Err(Error::Timeout);
    }
  }
  Ok(out)
}

/// Accepts and authenticates direct TCP connections on a 1-to-1 P2P server listener.
pub(crate) async fn accept_server_tcp<C: BootCarrier>(
  carrier: &C,
  tcp_listener: TcpListener,
  tcp_cnt: usize,
  io_timeout: Duration,
  expected_tok: [u8; 32],
) -> Result<Vec<PunchedPath<C::Link>>> {
  let deadline = deadline_after(io_timeout);
  struct TcpAuthState {
    queue: VecDeque<Option<(TcpStream, SocketAddr)>>,
    in_flight: usize,
    listener_done: bool,
  }

  let stop = Rc::new(AbortSource::new());
  let _stop_guard = AbortOnDrop(Rc::clone(&stop));
  let state = Rc::new(RefCell::new(TcpAuthState {
    queue: VecDeque::with_capacity(MAX_TCP_ACCEPT_ATTEMPT_CNT),
    in_flight: 0,
    listener_done: false,
  }));
  let ready_notify = Rc::new(Notify::new());
  let accept_stop = Rc::clone(&stop);
  let accept_state = Rc::clone(&state);
  let accept_notify = Rc::clone(&ready_notify);
  let accept_handle = spawn_local(async move {
    let mut spawned = 0usize;
    while spawned < MAX_TCP_ACCEPT_ATTEMPT_CNT {
      let accepted = match select(accept_stop.aborted(), tcp_listener.accept()).await {
        Either::Left(()) | Either::Right(Err(_)) => break,
        Either::Right(Ok(pair)) => pair,
      };
      spawned += 1;
      accept_state.borrow_mut().in_flight += 1;
      let (mut stream, peer_sa) = accepted;
      let task_state = Rc::clone(&accept_state);
      let task_notify = Rc::clone(&accept_notify);
      let task_stop = Rc::clone(&accept_stop);
      spawn_local(async move {
        let rem = deadline.saturating_duration_since(Instant::now());
        let authed = if rem.is_zero() {
          None
        } else {
          match select(
            task_stop.aborted(),
            timeout(rem, stream.read_exact(Box::new([0u8; 32]))),
          )
          .await
          {
            Either::Right(Ok((Ok(()), got_tok))) if ct_eq_32(&got_tok, &expected_tok) => {
              Some((stream, peer_sa))
            }
            _ => None,
          }
        };
        {
          let mut st = task_state.borrow_mut();
          st.in_flight = st.in_flight.saturating_sub(1);
          st.queue.push_back(authed);
        }
        task_notify.notify_one();
      })
      .detach();
    }
    accept_state.borrow_mut().listener_done = true;
    accept_notify.notify_one();
  });

  let mut authed_li = Vec::with_capacity(tcp_cnt);
  while authed_li.len() < tcp_cnt {
    let item = loop {
      {
        let mut st = state.borrow_mut();
        if let Some(entry) = st.queue.pop_front() {
          break Some(entry);
        }
        if st.listener_done && st.in_flight == 0 {
          break None;
        }
      }
      let wait = ready_notify.notified();
      let rem = deadline.saturating_duration_since(Instant::now());
      if rem.is_zero() || timeout(rem, wait).await.is_err() {
        stop.abort();
        let _ = accept_handle.await;
        return Err(Error::Timeout);
      }
    };
    let Some(entry) = item else {
      break;
    };
    if let Some(pair) = entry {
      authed_li.push(pair);
    }
  }
  stop.abort();
  let _ = accept_handle.await;
  if authed_li.len() < tcp_cnt {
    return Err(Error::Auth);
  }
  let mut out = Vec::with_capacity(tcp_cnt);
  for (idx, (stream, peer_sa)) in take(&mut authed_li).into_iter().enumerate() {
    let id = LinkId(u32::try_from(idx + 1).unwrap_or(u32::MAX));
    let link = TcpLink::from_stream(stream, id)?;
    out.push(PunchedPath {
      link: carrier.wrap_tcp(link),
      remote: LinkAddr::from_tcp_addr(peer_sa),
      rtt: Duration::from_millis(1),
    });
  }
  Ok(out)
}

fn ct_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
  let diff = a
    .iter()
    .zip(b.iter())
    .fold(0u8, |acc, (&x, &y)| acc | (x ^ y));
  black_box(diff) == 0
}
