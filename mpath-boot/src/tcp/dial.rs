use std::{
  cell::RefCell,
  hint::black_box,
  mem::take,
  net::SocketAddr,
  rc::Rc,
  time::{Duration, Instant},
};

use hio::{
  Either,
  buf::{LocalBuf, ReadRentExt, WriteRentExt},
  current_net_core, select, spawn_local,
  sync::{AbortGuard, Notify, mpsc},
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
  let stop = AbortGuard::new();
  // The first verified path owns the only slot. The last failed dial closes it.
  let (tx, mut rx) = mpsc::channel(1);
  for &sa in addr_li {
    let stop_c = stop.token();
    let tx = tx.clone();
    spawn_local(async move {
      let started = Instant::now();
      if let Either::Right(Ok(obfs)) = select(stop_c.aborted(), dial_mux_tcp(sa, key, dur)).await {
        let _ = tx.try_send(PunchedPath {
          link: obfs.map_inner(HioLink::Tcp),
          remote: LinkAddr::from_tcp_addr(sa),
          rtt: started.elapsed(),
        });
      }
    })
    .detach();
  }
  drop(tx);
  timeout(dur, rx.recv())
    .await
    .ok()
    .flatten()
    .ok_or(Error::Timeout)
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
  let stop = AbortGuard::new();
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
    let task_stop = stop.token();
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
          }
          Err(_) => {}
        }
      }
      task_notify.notify_one();
    })
    .detach();
  }
  loop {
    {
      let mut st = state.borrow_mut();
      if let Some(err) = st.err.take() {
        return Err(err);
      }
      if st.done_cnt >= tcp_cnt {
        return Ok(take(&mut st.path_li));
      }
    }
    let wait = notify.notified();
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() || timeout(rem, wait).await.is_err() {
      stop.abort();
      return Err(Error::Timeout);
    }
  }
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
  let stop = AbortGuard::new();
  // Each accepted connection publishes at most one result. Sender lifetimes
  // cover both the listener and all outstanding token checks.
  let (tx, mut rx) = mpsc::channel(MAX_TCP_ACCEPT_ATTEMPT_CNT);
  let accept_stop = stop.token();
  let accept_handle = spawn_local(async move {
    for _ in 0..MAX_TCP_ACCEPT_ATTEMPT_CNT {
      let (mut stream, peer_sa) = match select(accept_stop.aborted(), tcp_listener.accept()).await {
        Either::Left(()) | Either::Right(Err(_)) => break,
        Either::Right(Ok(pair)) => pair,
      };
      let tx = tx.clone();
      let task_stop = accept_stop.clone();
      spawn_local(async move {
        let rem = deadline.saturating_duration_since(Instant::now());
        if !rem.is_zero()
          && let Either::Right(Ok((Ok(()), got_tok))) = select(
            task_stop.aborted(),
            timeout(rem, stream.read_exact(Box::new([0u8; 32]))),
          )
          .await
          && ct_eq_32(&got_tok, &expected_tok)
        {
          let _ = tx.try_send((stream, peer_sa));
        }
      })
      .detach();
    }
  });

  let mut authed_li = Vec::with_capacity(tcp_cnt);
  let rem = deadline.saturating_duration_since(Instant::now());
  let received = timeout(rem, async {
    while authed_li.len() < tcp_cnt {
      let needed = tcp_cnt - authed_li.len();
      if rx.recv_many(&mut authed_li, needed).await == 0 {
        return Err(Error::Auth);
      }
    }
    Ok(())
  })
  .await;
  stop.abort();
  let _ = accept_handle.await;
  received.map_err(|_| Error::Timeout)??;
  let mut out = Vec::with_capacity(tcp_cnt);
  for (idx, (stream, peer_sa)) in authed_li.into_iter().enumerate() {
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
