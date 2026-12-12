//! End-to-end tests for the `hio` completion-I/O driver and cross-thread
//! `MpShardHandle`.

use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  fs,
  io::{self, ErrorKind},
  net::SocketAddr,
  num::NonZeroU64,
  ptr,
  rc::Rc,
  thread,
  time::{Duration, Instant},
};

use aok::{OK, Void, anyhow};
use bytes::{Bytes, BytesMut};
use hio::{
  Either, Runtime, RuntimeBuilder,
  buf::{IoBuf, IoBufMut, SetLen},
  select,
  sync::Notify,
  time::{sleep, timeout},
  yield_now,
};
use ihash::{HashSet, HashSetExt, hash64};
use mpath_core::{Chunk, MpConfig, Role, StreamClass};
use mpath_hio::{
  HioLink, HioMpConn, HioMpListener, HioUdpLink, LocalSlabPool, MpShardHandle, SLAB_CAP, SlabPage,
};
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta, OwnedBuf,
  Result as LinkResult, RxMeta,
};
use mpath_punch::PunchedPath;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

const IO_TIMEOUT: Duration = Duration::from_secs(20);
/// Reserved headroom used by the slab prepend regression test.
const OBFS_LIKE_HDR: usize = 32;

fn make_payload(total: usize, seed: u64) -> Vec<u8> {
  let mut buf = Vec::with_capacity(total);
  let mut x = seed;
  while buf.len() < total {
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    let bytes = x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
    let take = bytes.len().min(total - buf.len());
    buf.extend_from_slice(&bytes[..take]);
  }
  buf
}

async fn recv_single_stream(handle: &MpShardHandle, expected_len: usize) -> aok::Result<Vec<u8>> {
  let mut out = Vec::with_capacity(expected_len);
  let deadline = Instant::now() + IO_TIMEOUT;
  while Instant::now() < deadline {
    let chunk = tokio_like_recv(handle, Duration::from_millis(200)).await;
    if let Some(chunk) = chunk {
      out.extend_from_slice(&chunk.data);
      if chunk.fin {
        return Ok(out);
      }
    }
  }
  Err(anyhow!("timed out waiting for stream FIN"))
}

async fn tokio_like_recv(handle: &MpShardHandle, step: Duration) -> Option<Chunk> {
  if let Some(chunk) = handle.try_recv() {
    return Some(chunk);
  }
  timeout(step, handle.recv()).await.ok().flatten()
}

/// (a) 4-port `HioUdpLink` + `HioMpListener` + `HioMpConn` bulk transfer.
#[test]
fn hio_4port_udp_bulk_transfer() -> Void {
  Runtime::new()?.block_on(async {
    let block_len = 128 * 1024;
    let total_byte = 32 * block_len; // 4 MiB
    let expected = make_payload(total_byte, 0x9E37_79B9_7F4A_7C15);
    let expected_digest = hash64(&expected);

    let listen_addr: SocketAddr = "127.0.0.1:0".parse()?;
    let server = HioMpListener::plan(listen_addr, 4, MpConfig::default())
      .accept()
      .await?;
    let peer_addrs = server.local_addr_li();
    assert_eq!(peer_addrs.len(), 4);

    let client_links = HioUdpLink::bind_pool(listen_addr, 4)?;
    let client = HioMpConn::connect(client_links, peer_addrs, MpConfig::default())?;

    client.wait_established(IO_TIMEOUT).await?;
    server.wait_established(IO_TIMEOUT).await?;

    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    for chunk in expected.chunks(block_len) {
      client
        .handle()
        .send(stream, Bytes::copy_from_slice(chunk), false)
        .await?;
    }
    client.handle().send(stream, Bytes::new(), true).await?;

    let received = recv_single_stream(server.handle(), total_byte).await?;
    assert_eq!(received.len(), expected.len());
    assert_eq!(hash64(&received), expected_digest);
    assert_eq!(received, expected);

    let delivered_li = client.path_delivered_li();
    assert!(
      delivered_li.len() == 4 && delivered_li.iter().all(|&d| d > 0),
      "expected exactly 4 symmetric hio UDP paths active, got {delivered_li:?}"
    );

    client.handle().close().await?;
    server.handle().close().await?;
    OK
  })
}

async fn run_hio_asymmetric(cli_ports: usize, srv_ports: usize) -> Void {
  let block_len = 64 * 1024;
  let total_byte = 8 * block_len;
  let expected = make_payload(total_byte, 0xA5A5_5A5A_1234_5678);
  let expected_digest = hash64(&expected);

  let listen_addr: SocketAddr = "127.0.0.1:0".parse()?;
  let server = HioMpListener::plan(listen_addr, srv_ports, MpConfig::default())
    .accept()
    .await?;
  let peer_addrs = server.local_addr_li();
  assert_eq!(peer_addrs.len(), srv_ports);

  let client_links = HioUdpLink::bind_pool(listen_addr, cli_ports)?;
  let client = HioMpConn::connect(client_links, peer_addrs, MpConfig::default())?;

  client.wait_established(IO_TIMEOUT).await?;
  server.wait_established(IO_TIMEOUT).await?;

  let expect_paths = cli_ports.max(srv_ports);
  let active_deadline = Instant::now() + Duration::from_secs(5);
  while client.stats().active_path_cnt < expect_paths && Instant::now() < active_deadline {
    sleep(Duration::from_millis(5)).await;
  }

  let stream = client
    .handle()
    .open_stream(StreamClass::Highspeed, true)
    .await?;
  for chunk in expected.chunks(block_len) {
    client
      .handle()
      .send(stream, Bytes::copy_from_slice(chunk), false)
      .await?;
  }
  client.handle().send(stream, Bytes::new(), true).await?;

  let received = recv_single_stream(server.handle(), total_byte).await?;
  assert_eq!(received.len(), expected.len());
  assert_eq!(hash64(&received), expected_digest);
  assert_eq!(received, expected);

  let ack_deadline = Instant::now() + Duration::from_secs(5);
  while Instant::now() < ack_deadline {
    let stats = client.stats();
    if stats.send_queue == 0 && stats.inflight == 0 {
      break;
    }
    sleep(Duration::from_millis(2)).await;
  }

  let delivered_li = client.path_delivered_li();
  assert!(
    delivered_li.len() == expect_paths && delivered_li.iter().all(|&d| d > 0),
    "expected {expect_paths} active paths for {cli_ports}x{srv_ports}, got {delivered_li:?}"
  );

  client.handle().close().await?;
  server.handle().close().await?;
  OK
}

#[test]
fn hio_asymmetric_multiport_no_blackhole() -> Void {
  Runtime::new()?.block_on(async {
    run_hio_asymmetric(3, 3).await?;
    run_hio_asymmetric(4, 1).await?;
    run_hio_asymmetric(1, 4).await?;
    OK
  })
}

// ---- !Send bottleneck pipe implementing AsyncDatagramLink ----

const PIPE_BW_BPS: u64 = 2_000_000;
const PIPE_PROP: Duration = Duration::from_millis(20);

/// One queued pipe datagram: source, payload, and send instant.
type PipePkt = (LinkAddr, Vec<u8>, Instant);

struct PipeSide {
  addr: LinkAddr,
  next_free: Instant,
  inbox: VecDeque<PipePkt>,
  rx_err_li: VecDeque<ErrorKind>,
}

struct PipeBus {
  side: [PipeSide; 2],
  closed: bool,
}

/// Explicitly `!Send` link (`Rc<RefCell<PipeBus>>`) proving `AsyncLink`
/// and `HioMpConn` carry zero `Send` bounds on futures.
struct PipeLink {
  bus: Rc<RefCell<PipeBus>>,
  me: usize,
  meta: LinkMeta,
}

impl AsyncLink<SlabPage> for PipeLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, _dst: &LinkAddr, buf: SlabPage) -> (LinkResult<usize>, SlabPage) {
    let len = buf.len();
    let mut bus = self.bus.borrow_mut();
    let now = Instant::now();
    let peer = 1 - self.me;
    let src_addr = bus.side[self.me].addr;
    let start = now.max(bus.side[peer].next_free);
    let serial = Duration::from_nanos(
      (u128::try_from(len).unwrap_or(0) * 1_000_000_000u128 / u128::from(PIPE_BW_BPS)) as u64,
    );
    let finish = start + serial;
    bus.side[peer].next_free = finish;
    bus.side[peer]
      .inbox
      .push_back((src_addr, buf.as_slice().to_vec(), finish + PIPE_PROP));
    (Ok(len), buf)
  }

  async fn recv_from(&self, mut buf: SlabPage) -> (LinkResult<(usize, LinkAddr)>, SlabPage) {
    loop {
      let wait = {
        let mut bus = self.bus.borrow_mut();
        if bus.closed {
          return (Err(LinkError::Closed), buf);
        }
        if let Some(kind) = bus.side[self.me].rx_err_li.pop_front() {
          return (Err(LinkError::Io(io::Error::from(kind))), buf);
        }
        let now = Instant::now();
        if let Some(front) = bus.side[self.me].inbox.front() {
          if front.2 <= now {
            let (src, data, _) = bus.side[self.me].inbox.pop_front().expect("checked");
            let len = data.len();
            buf.copy_from(&data);
            return (Ok((len, src)), buf);
          }
          front
            .2
            .saturating_duration_since(now)
            .min(Duration::from_millis(2))
        } else {
          Duration::from_millis(1)
        }
      };
      sleep(wait).await;
    }
  }
}

/// Two connected pipe endpoints plus the client address and shared bus.
type PipePair = (PipeLink, PipeLink, LinkAddr, Rc<RefCell<PipeBus>>);

fn pipe_pair() -> PipePair {
  let now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(45001);
  let srv_addr = LinkAddr::loopback_v4(45002);
  let bus = Rc::new(RefCell::new(PipeBus {
    side: [
      PipeSide {
        addr: cli_addr,
        next_free: now,
        inbox: VecDeque::new(),
        rx_err_li: VecDeque::new(),
      },
      PipeSide {
        addr: srv_addr,
        next_free: now,
        inbox: VecDeque::new(),
        rx_err_li: VecDeque::new(),
      },
    ],
    closed: false,
  }));
  (
    PipeLink {
      bus: Rc::clone(&bus),
      me: 0,
      meta: LinkMeta {
        id: LinkId(0),
        kind: LinkKind::UdpV4,
        caps: LinkCaps::NONE,
        mtu: 1472,
        gso_max_seg: 1,
        local: cli_addr,
      },
    },
    PipeLink {
      bus: Rc::clone(&bus),
      me: 1,
      meta: LinkMeta {
        id: LinkId(1),
        kind: LinkKind::UdpV4,
        caps: LinkCaps::NONE,
        mtu: 1472,
        gso_max_seg: 1,
        local: srv_addr,
      },
    },
    srv_addr,
    bus,
  )
}

/// (b) Concurrent `Highspeed` + `Smooth` on one `HioMpConn` over a
/// bottlenecked `!Send` link, plus `Smooth` rebound and `set_stream_class`.
#[test]
fn hio_dual_lane_yield_rebound_and_hotswitch() -> Void {
  Runtime::new()?.block_on(async {
    let (cli_link, srv_link, srv_addr, bus) = pipe_pair();
    let cfg = MpConfig {
      mtu_base: 1300,
      mtu_max: 1400,
      keepalive: Duration::from_secs(60),
      idle_timeout: Duration::from_secs(60),
      ..Default::default()
    };

    let server = HioMpConn::listen(vec![srv_link], cfg.clone())?;
    let client = HioMpConn::connect(vec![cli_link], vec![srv_addr], cfg)?;

    client.wait_established(IO_TIMEOUT).await?;
    server.wait_established(IO_TIMEOUT).await?;

    let block_len = 64 * 1024;
    let high_len = 24 * block_len; // 1.5 MiB
    let smooth_len = 16 * block_len; // 1.0 MiB
    let expect_high = make_payload(high_len, 0x1111_2222_3333_4444);
    let expect_smooth = make_payload(smooth_len, 0x5555_6666_7777_8888);

    let high_id = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    let smooth_id = client
      .handle()
      .open_stream(StreamClass::Smooth, true)
      .await?;

    for chunk in expect_high.chunks(block_len) {
      client
        .handle()
        .send(high_id, Bytes::copy_from_slice(chunk), false)
        .await?;
    }
    client.handle().send(high_id, Bytes::new(), true).await?;

    for chunk in expect_smooth.chunks(block_len) {
      client
        .handle()
        .send(smooth_id, Bytes::copy_from_slice(chunk), false)
        .await?;
    }
    client.handle().send(smooth_id, Bytes::new(), true).await?;

    let mut got_high = Vec::with_capacity(high_len);
    let mut got_smooth = Vec::with_capacity(smooth_len);
    let mut high_fin = false;
    let mut smooth_fin = false;
    let mut switched = false;
    let mut marks: Vec<(usize, usize)> = Vec::new();
    let mut last_mark = Instant::now();
    let mut high_done_smooth_at: Option<usize> = None;

    let deadline = Instant::now() + IO_TIMEOUT;
    while !(high_fin && smooth_fin) {
      assert!(Instant::now() < deadline, "hio dual-lane timed out");
      if let Some(chunk) = tokio_like_recv(server.handle(), Duration::from_millis(50)).await {
        if chunk.stream == high_id {
          got_high.extend_from_slice(&chunk.data);
          if chunk.fin {
            high_fin = true;
            if high_done_smooth_at.is_none() {
              high_done_smooth_at = Some(got_smooth.len());
            }
          }
        } else if chunk.stream == smooth_id {
          got_smooth.extend_from_slice(&chunk.data);
          if chunk.fin {
            smooth_fin = true;
          }
        }
      }
      if !switched && got_high.len() >= high_len / 4 {
        switched = true;
        client
          .handle()
          .set_stream_class(smooth_id, StreamClass::Highspeed)
          .await?;
        client
          .handle()
          .set_stream_class(smooth_id, StreamClass::Smooth)
          .await?;
      }
      if last_mark.elapsed() >= Duration::from_millis(120) {
        marks.push((got_high.len(), got_smooth.len()));
        last_mark = Instant::now();
      }
    }

    assert!(switched, "set_stream_class hot-switch never triggered");
    assert_eq!(hash64(&got_high), hash64(&expect_high));
    assert_eq!(got_high, expect_high);
    assert_eq!(hash64(&got_smooth), hash64(&expect_smooth));
    assert_eq!(got_smooth, expect_smooth);

    // Highspeed dominated the concurrent phase; Smooth rebounded after Highspeed finished.
    let dominated = marks.windows(2).any(|w| {
      let dh = w[1].0.saturating_sub(w[0].0);
      let ds = w[1].1.saturating_sub(w[0].1);
      let tot = dh + ds;
      tot >= 64 * 1024 && w[1].0 < high_len && dh * 3 > tot * 2
    });
    assert!(
      dominated,
      "highspeed did not claim majority during concurrent phase: {marks:?}"
    );
    let smooth_remaining_after_high = smooth_len.saturating_sub(high_done_smooth_at.unwrap_or(0));
    assert!(
      smooth_remaining_after_high > 0,
      "smooth finished before highspeed; rebound not exercised"
    );
    let stats = client.stats();
    assert!(stats.srtt > Duration::ZERO);
    assert!(stats.delivery_rate_bps > 0);
    assert!(
      stats.queue_delay <= Duration::from_millis(100),
      "queue delay stayed excessive: {:?}",
      stats.queue_delay
    );

    bus.borrow_mut().closed = true;
    client.handle().close().await?;
    server.handle().close().await?;
    OK
  })
}

/// (c) Cross-thread `MpShardHandle` (`hio::chan`) transfer across OS threads.
#[test]
fn hio_cross_thread_shard_handle() -> Void {
  Runtime::new()?.block_on(async {
    let block_len = 64 * 1024;
    let total_byte = 32 * block_len; // 2 MiB
    let expected = make_payload(total_byte, 0xCAFE_BABE_1234_5678);
    let expected_digest = hash64(&expected);

    let listen_addr: SocketAddr = "127.0.0.1:0".parse()?;
    let server = HioMpListener::plan(listen_addr, 4, MpConfig::default())
      .accept()
      .await?;
    let peer_addrs = server.local_addr_li();
    let client_links = HioUdpLink::bind_pool(listen_addr, 4)?;
    let client = HioMpConn::connect(client_links, peer_addrs, MpConfig::default())?;

    client.wait_established(IO_TIMEOUT).await?;
    server.wait_established(IO_TIMEOUT).await?;

    // Move the shard handle onto a separate worker thread with its own runtime.
    let cli_handle = client.into_handle();
    let send_data = expected.clone();
    let worker = thread::spawn(move || -> aok::Result<MpShardHandle> {
      Runtime::new()?.block_on(async move {
        let stream = cli_handle.open_stream(StreamClass::Highspeed, true).await?;
        for chunk in send_data.chunks(block_len) {
          cli_handle
            .send(stream, Bytes::copy_from_slice(chunk), false)
            .await?;
        }
        cli_handle.send(stream, Bytes::new(), true).await?;
        Ok(cli_handle)
      })
    });

    let received = recv_single_stream(server.handle(), total_byte).await?;
    let cli_handle = worker
      .join()
      .map_err(|_| anyhow!("shard worker thread panicked"))??;

    assert_eq!(received.len(), expected.len());
    assert_eq!(hash64(&received), expected_digest);
    assert_eq!(received, expected);

    let _ = cli_handle.close().await;
    server.handle().close().await?;
    OK
  })
}

/// (e) `OwnedBuf::prepend`/`copy_from` on a full page must reject/clamp instead
/// of aborting the process (`panic = "immediate-abort"`).
#[test]
fn slab_page_prepend_overflow_is_rejected() {
  let pool = LocalSlabPool::new(2);
  let mut page = pool.take();
  let cap = page.capacity();
  let full = vec![0xA5u8; cap];
  page.copy_from(&full);
  assert_eq!(page.len(), cap);
  assert_eq!(page.as_slice(), full.as_slice());

  // No headroom left: the prefix must be refused and the payload preserved.
  assert!(!page.prepend(b"hdr"));
  assert_eq!(page.as_slice(), full.as_slice());

  // A prefix that fits the reserved headroom is applied in place.
  let mut headed = pool.take();
  headed.reserve_head(OBFS_LIKE_HDR, 16);
  headed.as_mut_slice()[..4].copy_from_slice(b"body");
  headed.truncate(4);
  assert!(headed.prepend(b"hdr"));
  assert_eq!(headed.as_slice(), b"hdrbody");

  // Oversized `copy_from` clamps to the block capacity without aborting.
  let mut clamped = pool.take();
  assert!(!clamped.try_copy_from(&vec![0x5Au8; cap + 128]));
  clamped.clear();
  clamped.copy_from(&vec![0x5Au8; cap + 128]);
  assert_eq!(clamped.len(), cap);
}

/// (d) Zero-leak `LocalSlabPool` checkout/recycle and `IoBuf`/`IoBufMut` traits.
#[test]
fn slab_pool_zero_leak_roundtrip() -> Void {
  let pool = LocalSlabPool::new(4);
  assert_eq!(pool.live_block_cnt(), 0);
  let base_mapped = pool.mapped_byte_cnt();
  assert!(base_mapped >= SLAB_CAP * 64);

  let mut checked = Vec::with_capacity(5);
  for _ in 0..5 {
    checked.push(pool.take());
  }
  assert_eq!(pool.live_block_cnt(), 5);

  // Verify `IoBufMut` + `SetLen` + `IoBuf` contract on a pooled `SlabPage`.
  {
    let page = &mut checked[0];
    assert!(page.capacity() >= SLAB_CAP);
    let sample = b"mp-slab-io-buf";
    // SAFETY: `page` owns `capacity()` writable bytes the caller may initialize.
    for (dst, src) in unsafe { IoBufMut::as_uninit(page) }
      .iter_mut()
      .zip(sample.iter().copied())
    {
      dst.write(src);
    }
    // SAFETY: `sample.len()` initialized bytes were just written to `as_uninit()`.
    unsafe { SetLen::set_len(page, sample.len()) };
    assert_eq!(IoBuf::as_init(page), sample);
    assert_eq!(page.as_slice(), sample);
  }

  for page in checked {
    drop(page);
  }
  assert_eq!(pool.live_block_cnt(), 0);

  // Recycled pages reuse existing arena mappings with zero new arena maps.
  let sample = b"mp-slab-io-buf";
  for _ in 0..64 {
    let mut p = pool.take();
    assert!(p.is_empty());
    p.copy_from(sample);
    assert_eq!(p.len(), sample.len());
    drop(p);
  }
  assert_eq!(pool.live_block_cnt(), 0);
  assert_eq!(pool.mapped_byte_cnt(), base_mapped);
  let _ = pool.trim_idle_rss(10_000_000_000);
  OK
}

/// (e) Transient UDP RX errors (`ConnectionRefused`, `Interrupted`, `WouldBlock`)
/// must never kill the hio RX loop on an active session.
#[test]
fn hio_rx_survives_transient_io_errors() -> Void {
  Runtime::new()?.block_on(async {
    let (cli_link, srv_link, srv_addr, bus) = pipe_pair();
    {
      let mut b = bus.borrow_mut();
      for side in &mut b.side {
        side.rx_err_li.push_back(ErrorKind::ConnectionRefused);
        side.rx_err_li.push_back(ErrorKind::Interrupted);
        side.rx_err_li.push_back(ErrorKind::WouldBlock);
      }
    }
    let cfg = MpConfig {
      keepalive: Duration::from_secs(60),
      idle_timeout: Duration::from_secs(60),
      ..Default::default()
    };
    let srv = HioMpConn::listen(vec![srv_link], cfg.clone())?;
    let cli = HioMpConn::connect(vec![cli_link], vec![srv_addr], cfg)?;

    cli.wait_established(IO_TIMEOUT).await?;
    srv.wait_established(IO_TIMEOUT).await?;

    let expected = make_payload(128 * 1024, 0xA1B2_C3D4_E5F6_0718);
    let stream = cli
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    for chunk in expected.chunks(32 * 1024) {
      cli
        .handle()
        .send(stream, Bytes::copy_from_slice(chunk), false)
        .await?;
    }
    cli.handle().send(stream, Bytes::new(), true).await?;

    let got = recv_single_stream(srv.handle(), expected.len()).await?;
    assert_eq!(got, expected);

    bus.borrow_mut().closed = true;
    let _ = cli.handle().close().await;
    srv.handle().close().await?;
    OK
  })
}

/// (f) `HioMpConn::from_punched` transfers data identically over 1:1 punched UDP paths.
#[test]
fn hio_from_punched_udp_roundtrip() -> Void {
  Runtime::new()?.block_on(async {
    let bind_a: SocketAddr = "127.0.0.1:0".parse()?;
    let bind_b: SocketAddr = "127.0.0.1:0".parse()?;
    let a1 = HioUdpLink::bind(bind_a)?;
    let a2 = HioUdpLink::bind(bind_a)?;
    let b1 = HioUdpLink::bind(bind_b)?;
    let b2 = HioUdpLink::bind(bind_b)?;

    let addr_a1 = *a1.local();
    let addr_a2 = *a2.local();
    let addr_b1 = *b1.local();
    let addr_b2 = *b2.local();

    let cfg = MpConfig::default();
    let srv = HioMpConn::from_punched(
      Role::Server,
      vec![
        PunchedPath {
          link: b1,
          remote: addr_a1,
          rtt: Duration::from_millis(1),
        },
        PunchedPath {
          link: b2,
          remote: addr_a2,
          rtt: Duration::from_millis(1),
        },
      ],
      cfg.clone(),
    )?;
    let cli = HioMpConn::from_punched(
      Role::Client,
      vec![
        PunchedPath {
          link: a1,
          remote: addr_b1,
          rtt: Duration::from_millis(1),
        },
        PunchedPath {
          link: a2,
          remote: addr_b2,
          rtt: Duration::from_millis(1),
        },
      ],
      cfg,
    )?;

    cli.wait_established(IO_TIMEOUT).await?;
    srv.wait_established(IO_TIMEOUT).await?;

    let expected = make_payload(192 * 1024, 0xCAFE_BABE_1234_5678);
    let stream = cli
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    for chunk in expected.chunks(32 * 1024) {
      cli
        .handle()
        .send(stream, Bytes::copy_from_slice(chunk), false)
        .await?;
    }
    cli.handle().send(stream, Bytes::new(), true).await?;

    let got = recv_single_stream(srv.handle(), expected.len()).await?;
    assert_eq!(got, expected);

    let _ = cli.handle().close().await;
    srv.handle().close().await?;
    OK
  })
}

#[test]
fn hio_ephemeral_pool_single_entry_expansion_and_rebind_fixed() -> Void {
  Runtime::new()?.block_on(async {
    let port_cnt = 4usize;
    let cfg = MpConfig {
      path_max: port_cnt,
      ..Default::default()
    };

    let srv = HioMpListener::plan("127.0.0.1:0".parse()?, port_cnt, cfg.clone())
      .accept()
      .await?;
    let srv_addr_li = srv.local_addr_li();
    assert_eq!(srv_addr_li.len(), port_cnt);
    let srv_sa_li: Vec<SocketAddr> = srv_addr_li
      .iter()
      .map(|a| a.to_socket_addr())
      .collect::<Result<_, _>>()?;
    let mut uniq = HashSet::with_capacity(port_cnt);
    for sa in &srv_sa_li {
      assert_ne!(sa.port(), 0);
      assert!(
        uniq.insert(sa.port()),
        "duplicate OS-assigned port: {srv_sa_li:?}"
      );
    }

    // Client knows only the single entry address `srv_addr_li[0]` and expands to all 4.
    let cli_link_li = HioUdpLink::bind_pool("127.0.0.1:0".parse()?, port_cnt)?;
    let cli = HioMpConn::connect(cli_link_li, vec![srv_addr_li[0]], cfg.clone())?;
    cli.wait_established(IO_TIMEOUT).await?;
    srv.wait_established(IO_TIMEOUT).await?;

    let expected = make_payload(128 * 1024, 0xA11C_E001);
    let stream = cli
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    for chunk in expected.chunks(32 * 1024) {
      cli
        .handle()
        .send(stream, Bytes::copy_from_slice(chunk), false)
        .await?;
    }
    cli.handle().send(stream, Bytes::new(), true).await?;
    let got = recv_single_stream(srv.handle(), expected.len()).await?;
    assert_eq!(got, expected);

    // Single-entry connect expands to exactly one diagonal path per port on both
    // ends; the old same-IP fallback collapsed the server onto path 0.
    let cli_delivered_li = cli.path_delivered_li();
    assert!(
      cli_delivered_li.len() == port_cnt && cli_delivered_li.iter().all(|&d| d > 0),
      "client should use exactly {port_cnt} diagonal paths, got {cli_delivered_li:?}"
    );
    let srv_delivered_li = srv.path_delivered_li();
    assert!(
      srv_delivered_li.len() == port_cnt,
      "server should register exactly {port_cnt} diagonal paths, got {srv_delivered_li:?}"
    );

    let _ = cli.handle().close().await;
    srv.handle().close().await?;
    drop(cli);
    drop(srv);
    // Let detached RX/TX driver tasks drop `Rc<Core>` and release OS sockets.
    for _ in 0..4 {
      yield_now().await;
    }

    let srv_rebound = HioMpListener::plan_addr_li(srv_sa_li.clone(), cfg)
      .accept()
      .await?;
    let rebound_sa_li: Vec<SocketAddr> = srv_rebound
      .local_addr_li()
      .iter()
      .map(|a| a.to_socket_addr())
      .collect::<Result<_, _>>()?;
    assert_eq!(rebound_sa_li, srv_sa_li);
    srv_rebound.handle().close().await?;
    OK
  })
}

#[test]
fn hio_dynamic_hot_add_punched_path() -> Void {
  Runtime::new()?.block_on(async {
    let lo: SocketAddr = "127.0.0.1:0".parse()?;
    let cfg = MpConfig::default();

    let mut srv_li1 = HioUdpLink::bind_pool(lo, 1)?;
    let mut cli_li1 = HioUdpLink::bind_pool(lo, 1)?;
    let srv_link1 = srv_li1.pop().unwrap();
    let cli_link1 = cli_li1.pop().unwrap();
    let srv_addr1 = *srv_link1.local();
    let cli_addr1 = *cli_link1.local();

    let srv = HioMpConn::from_punched(
      Role::Server,
      vec![PunchedPath {
        link: srv_link1,
        remote: cli_addr1,
        rtt: Duration::from_millis(1),
      }],
      cfg.clone(),
    )?;
    let cli = HioMpConn::from_punched(
      Role::Client,
      vec![PunchedPath {
        link: cli_link1,
        remote: srv_addr1,
        rtt: Duration::from_millis(1),
      }],
      cfg,
    )?;

    cli.wait_established(IO_TIMEOUT).await?;
    srv.wait_established(IO_TIMEOUT).await?;
    assert_eq!(cli.path_delivered_li().len(), 1);
    assert_eq!(srv.path_delivered_li().len(), 1);

    let first_payload = make_payload(64 * 1024, 0x1111_2222_3333_4444);
    let s1 = cli
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    cli
      .handle()
      .send(s1, Bytes::copy_from_slice(&first_payload), true)
      .await?;
    let got1 = recv_single_stream(srv.handle(), first_payload.len()).await?;
    assert_eq!(got1, first_payload);

    // Hot-add a second UDP 5-tuple path dynamically while the session is active.
    let mut srv_li2 = HioUdpLink::bind_pool(lo, 1)?;
    let mut cli_li2 = HioUdpLink::bind_pool(lo, 1)?;
    let srv_link2 = srv_li2.pop().unwrap().with_mtu(1200);
    let cli_link2 = cli_li2.pop().unwrap().with_mtu(1200);
    assert_eq!(cli_link2.meta().mtu, 1200);
    let srv_addr2 = *srv_link2.local();
    let cli_addr2 = *cli_link2.local();

    let srv_id2 = srv.add_punched_path(PunchedPath {
      link: srv_link2,
      remote: cli_addr2,
      rtt: Duration::from_millis(1),
    })?;
    let cli_adder = cli.path_adder();
    assert!(cli_adder.is_alive());
    let cli_id2 = cli_adder.add_punched_path(PunchedPath {
      link: cli_link2,
      remote: srv_addr2,
      rtt: Duration::from_millis(1),
    })?;
    assert_eq!(srv_id2, 1);
    assert_eq!(cli_id2, 1);
    assert_eq!(cli.path_delivered_li().len(), 2);
    assert_eq!(srv.path_delivered_li().len(), 2);
    assert_eq!(cli.local_addr_li().len(), 2);

    let second_payload = make_payload(256 * 1024, 0x5555_6666_7777_8888);
    let s2 = cli
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    for chunk in second_payload.chunks(32 * 1024) {
      cli
        .handle()
        .send(s2, Bytes::copy_from_slice(chunk), false)
        .await?;
    }
    cli.handle().send(s2, Bytes::new(), true).await?;
    let got2 = recv_single_stream(srv.handle(), second_payload.len()).await?;
    assert_eq!(got2, second_payload);

    let _ = cli.handle().close().await;
    srv.handle().close().await?;
    OK
  })
}

/// (h) `HioUdpLink::with_mtu` advertises a conservative overlay MTU and the
/// link reports batch/ECN/GSO capabilities for the bound socket.
#[test]
fn hio_udp_link_mtu_and_caps() -> Void {
  Runtime::new()?.block_on(async {
    let link = HioUdpLink::bind("127.0.0.1:0".parse()?)?.with_mtu(1200);
    assert_eq!(link.meta().mtu, 1200);
    if cfg!(unix) {
      assert!(link.meta().caps.contains(LinkCaps::BATCH_SEND));
      assert!(link.meta().caps.contains(LinkCaps::BATCH_RECV));
    }
    assert!(!link.meta().caps.contains(LinkCaps::IPV6));

    // A zero MTU keeps the previously advertised hint.
    let link = link.with_mtu(0);
    assert_eq!(link.meta().mtu, 1200);
    OK
  })
}

/// An oversized datagram in a `recvmmsg` batch must not discard the valid
/// datagrams the kernel already consumed with it.
///
/// The probe first proves the backend reports batch truncation at all; Darwin
/// `recvmsg_x` never raises `MSG_TRUNC`, so the case is skipped there instead of
/// passing vacuously.
#[test]
fn hio_udp_mmsg_truncation_keeps_valid_batch() -> Void {
  if !cfg!(unix) {
    return OK;
  }
  Runtime::new()?.block_on(async {
    const PAGE: usize = 32;
    let recv = HioUdpLink::bind("127.0.0.1:0".parse()?)?;
    let send = HioUdpLink::bind("127.0.0.1:0".parse()?)?;
    let peer = recv.meta().local;
    let valid = b"keep-me";
    let placeholder = RxMeta::plain(0, peer, 0, 0);
    let deadline = Instant::now() + IO_TIMEOUT;

    // Capability probe: a lone oversized datagram must surface as `MsgTooLarge`.
    send
      .try_send_to(&peer, &[0xAAu8; 64])
      .expect("UDP send is non-blocking")?;
    let mut observable = false;
    let mut seen = false;
    while Instant::now() < deadline && !seen {
      let mut page = [0u8; PAGE];
      let mut meta = [placeholder; 1];
      let res = {
        let mut buf_li: [&mut [u8]; 1] = [&mut page];
        recv.try_recv_mmsg(&mut buf_li, &mut meta)
      };
      match res {
        Some(Ok(0)) | None => {}
        Some(Err(LinkError::MsgTooLarge { .. })) => {
          observable = true;
          seen = true;
        }
        Some(_) => seen = true,
      }
      if !seen {
        sleep(Duration::from_millis(1)).await;
      }
    }
    assert!(seen, "probe datagram never arrived");
    if !observable {
      return OK;
    }

    // The oversized datagram is queued first so the batch starts truncated.
    send
      .try_send_to(&peer, &[0xAAu8; 64])
      .expect("UDP send is non-blocking")?;
    send
      .try_send_to(&peer, valid)
      .expect("UDP send is non-blocking")?;

    let mut got = None;
    while Instant::now() < deadline && got.is_none() {
      let mut page_li = [0u8; PAGE * 2];
      let mut meta_li = [placeholder; 2];
      let mmsg = {
        let (lo, hi) = page_li.split_at_mut(PAGE);
        let mut buf_li: [&mut [u8]; 2] = [lo, hi];
        recv.try_recv_mmsg(&mut buf_li, &mut meta_li)
      };
      if let Some(Ok(n)) = mmsg {
        for meta in meta_li.iter().take(n) {
          let start = usize::from(meta.buf_idx) * PAGE;
          if start + meta.len <= page_li.len() && &page_li[start..start + meta.len] == valid {
            got = Some(valid.to_vec());
          }
        }
      }
      if got.is_none() {
        sleep(Duration::from_millis(1)).await;
      }
    }
    assert_eq!(
      got.as_deref(),
      Some(&valid[..]),
      "valid datagram lost with truncated peer"
    );
    OK
  })
}

/// `HioLink::Udp` must forward `recv_meta_bytes` so punched paths keep the
/// zero-copy and batch receive pipeline.
#[test]
fn hio_link_forwards_bytes_receive() -> Void {
  Runtime::new()?.block_on(async {
    let recv = HioLink::Udp(HioUdpLink::bind("127.0.0.1:0".parse()?)?);
    let send = HioLink::Udp(HioUdpLink::bind("127.0.0.1:0".parse()?)?);
    let payload = b"hio-link-bytes-receive";
    let peer = recv.meta().local;
    let sent = send
      .try_send_to(&peer, payload)
      .expect("UDP send is non-blocking")?;
    assert_eq!(sent, payload.len());

    let (res, buf) = recv
      .recv_meta_bytes(BytesMut::with_capacity(payload.len() + 64))
      .await;
    let meta = res?;
    assert_eq!(meta.len, payload.len());
    assert_eq!(&buf[..], payload);
    OK
  })
}

#[derive(Clone)]
struct GroWireQueue {
  cli_to_srv: Rc<RefCell<VecDeque<Vec<u8>>>>,
  srv_to_cli: Rc<RefCell<VecDeque<Vec<u8>>>>,
}

struct MockGroLink {
  meta: LinkMeta,
  peer: LinkAddr,
  rx: Rc<RefCell<VecDeque<Vec<u8>>>>,
  tx: Rc<RefCell<VecDeque<Vec<u8>>>>,
  coalesce_gro: bool,
}

impl MockGroLink {
  fn pair(coalesce_srv_rx: bool) -> (Self, Self, GroWireQueue) {
    let a = LinkAddr::from_socket_addr("127.0.0.1:41001".parse().unwrap());
    let b = LinkAddr::from_socket_addr("127.0.0.1:41002".parse().unwrap());
    let q = GroWireQueue {
      cli_to_srv: Rc::new(RefCell::new(VecDeque::new())),
      srv_to_cli: Rc::new(RefCell::new(VecDeque::new())),
    };
    let cli = Self {
      meta: LinkMeta {
        id: LinkId(1),
        kind: LinkKind::UdpV4,
        caps: LinkCaps::LOCAL_ONLY,
        mtu: 1472,
        gso_max_seg: 1,
        local: a,
      },
      peer: b,
      rx: Rc::clone(&q.srv_to_cli),
      tx: Rc::clone(&q.cli_to_srv),
      coalesce_gro: false,
    };
    let srv = Self {
      meta: LinkMeta {
        id: LinkId(2),
        kind: LinkKind::UdpV4,
        caps: LinkCaps::LOCAL_ONLY | LinkCaps::GRO,
        mtu: 1472,
        gso_max_seg: 1,
        local: b,
      },
      peer: a,
      rx: Rc::clone(&q.cli_to_srv),
      tx: Rc::clone(&q.srv_to_cli),
      coalesce_gro: coalesce_srv_rx,
    };
    (cli, srv, q)
  }
}

impl AsyncLink<SlabPage> for MockGroLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, _dst: &LinkAddr, buf: SlabPage) -> (LinkResult<usize>, SlabPage) {
    let len = buf.len();
    self.tx.borrow_mut().push_back(buf.as_slice().to_vec());
    (Ok(len), buf)
  }

  async fn recv_from(&self, buf: SlabPage) -> (LinkResult<(usize, LinkAddr)>, SlabPage) {
    let (res, page) = self.recv_meta_from(buf).await;
    (res.map(|meta| (meta.len, meta.src)), page)
  }

  async fn recv_meta_from(&self, mut buf: SlabPage) -> (LinkResult<RxMeta>, SlabPage) {
    loop {
      let popped = {
        let mut q = self.rx.borrow_mut();
        if let Some(first) = q.pop_front() {
          if self.coalesce_gro
            && let Some(second) = q.front()
            && !first.is_empty()
            && !second.is_empty()
            && second.len() <= first.len()
            && first.len() + second.len() <= buf.capacity()
          {
            let second = q.pop_front().expect("checked");
            let gso_seg = u16::try_from(first.len()).unwrap_or(u16::MAX);
            let mut merged = first;
            merged.extend_from_slice(&second);
            Some((merged, gso_seg))
          } else {
            Some((first, 0))
          }
        } else {
          None
        }
      };
      if let Some((data, gso_seg)) = popped {
        buf.copy_from(&data);
        return (Ok(RxMeta::plain(data.len(), self.peer, gso_seg, 0)), buf);
      }
      sleep(Duration::from_micros(200)).await;
    }
  }
}

/// (i) `UDP_GRO` coalesced frames are split by `gso_seg` inside `drain_inbox`,
/// and `RuntimeBuilder::tick_ns(125_000)` drives sub-millisecond transfers cleanly.
#[test]
fn hio_gro_split_and_subms_runtime() -> Void {
  RuntimeBuilder::new()
    .tick_ns(NonZeroU64::new(125_000).expect("tick is nonzero"))
    .build()?
    .block_on(async {
      let lo: SocketAddr = "127.0.0.1:0".parse()?;
      let mut udp_li = HioUdpLink::bind_pool(lo, 2)?;
      let a = udp_li.pop().unwrap();
      let b = udp_li.pop().unwrap();
      let addr_a = *a.local();
      let addr_b = *b.local();

      let cfg = MpConfig::default();
      let srv = HioMpConn::from_punched(
        Role::Server,
        vec![PunchedPath {
          link: a,
          remote: addr_b,
          rtt: Duration::from_micros(500),
        }],
        cfg.clone(),
      )?;
      let cli = HioMpConn::from_punched(
        Role::Client,
        vec![PunchedPath {
          link: b,
          remote: addr_a,
          rtt: Duration::from_micros(500),
        }],
        cfg.clone(),
      )?;
      cli.wait_established(IO_TIMEOUT).await?;
      srv.wait_established(IO_TIMEOUT).await?;

      let payload = make_payload(128 * 1024, 0x05_00_99_11);
      let s = cli
        .handle()
        .open_stream(StreamClass::Highspeed, true)
        .await?;
      cli
        .handle()
        .send(s, Bytes::copy_from_slice(&payload), true)
        .await?;
      let got = recv_single_stream(srv.handle(), payload.len()).await?;
      assert_eq!(got, payload);
      let _ = cli.handle().close().await;
      srv.handle().close().await?;

      // End-to-end GRO coalesced RX split through `HioMpConn::drain_inbox`.
      let (cli_gro, srv_gro, _wire) = MockGroLink::pair(true);
      let peer_cli = cli_gro.meta().local;
      let peer_srv = srv_gro.meta().local;
      let srv_conn = HioMpConn::from_punched(
        Role::Server,
        vec![PunchedPath {
          link: srv_gro,
          remote: peer_cli,
          rtt: Duration::from_millis(1),
        }],
        cfg.clone(),
      )?;
      let cli_conn = HioMpConn::from_punched(
        Role::Client,
        vec![PunchedPath {
          link: cli_gro,
          remote: peer_srv,
          rtt: Duration::from_millis(1),
        }],
        cfg,
      )?;
      cli_conn.wait_established(IO_TIMEOUT).await?;
      srv_conn.wait_established(IO_TIMEOUT).await?;

      let gro_payload = make_payload(64 * 1024, 0xA1_B2_C3_D4);
      let sg = cli_conn
        .handle()
        .open_stream(StreamClass::Highspeed, true)
        .await?;
      cli_conn
        .handle()
        .send(sg, Bytes::copy_from_slice(&gro_payload), true)
        .await?;
      let got_gro = recv_single_stream(srv_conn.handle(), gro_payload.len()).await?;
      assert_eq!(got_gro, gro_payload);
      let _ = cli_conn.handle().close().await;
      let _ = srv_conn.handle().close().await;
      OK
    })
}

/// (j) A starved receive handle fills `chunk_tx`, parks `pending_chunk`, and
/// must resume at full speed once draining starts instead of ratcheting on the
/// 50 ms driver tick.
#[test]
fn hio_rx_backpressure_drains_without_tick_stall() -> Void {
  Runtime::new()?.block_on(async {
    let block_len = 64 * 1024;
    let total_byte = 4 * 1024 * 1024;
    let expected = make_payload(total_byte, 0x0BAD_F00D_1234_5678);

    let listen_addr: SocketAddr = "127.0.0.1:0".parse()?;
    let port_cnt = 4usize;
    let srv = HioMpListener::plan(listen_addr, port_cnt, MpConfig::default())
      .accept()
      .await?;
    let cli = HioMpConn::connect(
      HioUdpLink::bind_pool(listen_addr, port_cnt)?,
      srv.local_addr_li(),
      MpConfig::default(),
    )?;
    cli.wait_established(IO_TIMEOUT).await?;
    srv.wait_established(IO_TIMEOUT).await?;

    let stream = cli
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    for chunk in expected.chunks(block_len) {
      cli
        .handle()
        .send(stream, Bytes::copy_from_slice(chunk), false)
        .await?;
    }
    cli.handle().send(stream, Bytes::new(), true).await?;

    // Intentionally starve the receiver, then withhold reads until the whole
    // transfer is acked: the session keeps ACKing from its own receive path, so
    // this saturates `chunk_tx` and parks `pending_chunk` while the sender still
    // reports no backlog.
    sleep(Duration::from_millis(25)).await;
    let deadline = Instant::now() + IO_TIMEOUT;
    loop {
      let stats = cli.stats();
      if stats.send_queue == 0 && stats.inflight == 0 {
        break;
      }
      assert!(
        Instant::now() < deadline,
        "client backlog never drained: {stats:?}"
      );
      sleep(Duration::from_millis(1)).await;
    }
    // Drain the already-buffered chunks; only the shard-channel refill path is
    // exercised, so a wedged wakeup stalls until `IO_TIMEOUT` (20s). Bound with
    // enough margin for unoptimized debug execution under parallel `nextest`.
    let start = Instant::now();
    let received = recv_single_stream(srv.handle(), total_byte).await?;
    let elapsed = start.elapsed();
    assert_eq!(received, expected);
    assert!(
      elapsed < Duration::from_millis(1500),
      "backpressure drain stalled for {elapsed:?} (50 ms tick ratchet regression)"
    );

    let _ = cli.handle().close().await;
    srv.handle().close().await?;
    OK
  })
}

/// Safe `Core::route` rejects forged `conv_id` datagrams before allocating path state,
/// and migrates same-IP NAT port changes in place on the existing path index.
#[test]
fn hio_route_rejects_forged_conv_and_rebinds_nat() -> Void {
  Runtime::new()?.block_on(async {
    let (cli_link, srv_link, srv_addr, bus) = pipe_pair();
    let cfg = MpConfig {
      keepalive: Duration::from_secs(60),
      idle_timeout: Duration::from_secs(60),
      ..Default::default()
    };
    let srv = HioMpConn::listen(vec![srv_link], cfg.clone())?;
    let cli = HioMpConn::connect(vec![cli_link], vec![srv_addr], cfg)?;

    cli.wait_established(IO_TIMEOUT).await?;
    srv.wait_established(IO_TIMEOUT).await?;
    assert_eq!(srv.stats().path_cnt, 1);

    // Inject a forged datagram with an unknown conv_id from a rogue port.
    let mut forged = [0u8; 21];
    forged[0] = 0x91;
    forged[1] = 8; // PacketKind::Ping
    forged[4..8].copy_from_slice(&0xDEAD_BEEFu32.to_be_bytes());
    bus.borrow_mut().side[1].inbox.push_back((
      LinkAddr::loopback_v4(59999),
      forged.to_vec(),
      Instant::now(),
    ));
    sleep(Duration::from_millis(20)).await;
    assert_eq!(srv.stats().path_cnt, 1);

    // Rebind client source port on the same IPv4 address mid-connection.
    bus.borrow_mut().side[0].addr = LinkAddr::loopback_v4(49999);
    let expected = make_payload(32 * 1024, 0xCAFE_BABE_1234_5678);
    let sid = cli
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    cli
      .handle()
      .send(sid, Bytes::copy_from_slice(&expected), true)
      .await?;
    let got = recv_single_stream(srv.handle(), expected.len()).await?;
    assert_eq!(got, expected);
    assert_eq!(srv.stats().path_cnt, 1);

    bus.borrow_mut().closed = true;
    let _ = cli.handle().close().await;
    let _ = srv.handle().close().await;
    OK
  })
}

/// `HioUdpLink` binds with `LinkCaps::ECN` enabled and supports toggling ECT(0)/Not-ECT.
#[test]
fn hio_udp_ecn_cap_and_toggle() -> Void {
  Runtime::new()?.block_on(async {
    let recv = HioUdpLink::bind("127.0.0.1:0".parse()?)?;
    let send = HioUdpLink::bind("127.0.0.1:0".parse()?)?;
    assert!(recv.meta().caps.contains(LinkCaps::ECN));
    assert!(send.meta().caps.contains(LinkCaps::ECN));

    let peer = *recv.local();
    for enabled in [true, false, true] {
      send.set_ecn(enabled)?;
      let payload = if enabled {
        b"ecn-enabled"
      } else {
        b"ecn-cleared"
      };
      send
        .try_send_to(&peer, payload)
        .expect("UDP send is non-blocking")?;
      let (res, buf) = timeout(
        IO_TIMEOUT,
        recv.recv_meta_bytes(BytesMut::with_capacity(128)),
      )
      .await
      .expect("ECN datagram timed out");
      let meta = res?;
      assert_eq!(meta.len, payload.len());
      assert_eq!(&buf[..], payload);
    }
    OK
  })
}

#[derive(Clone)]
struct RoamCloseHandle {
  closed: Rc<Cell<bool>>,
  wake: Rc<Notify>,
}

impl RoamCloseHandle {
  fn close(&self) {
    self.closed.set(true);
    self.wake.notify_waiter_li();
  }
}

struct RoamUdpLink {
  inner: HioUdpLink,
  closed: Rc<Cell<bool>>,
  wake: Rc<Notify>,
}

impl RoamUdpLink {
  fn bind(addr: SocketAddr, id: LinkId) -> aok::Result<(Self, RoamCloseHandle)> {
    let inner = HioUdpLink::bind_with_id(addr, id)?;
    let closed = Rc::new(Cell::new(false));
    let wake = Rc::new(Notify::new());
    let handle = RoamCloseHandle {
      closed: Rc::clone(&closed),
      wake: Rc::clone(&wake),
    };
    Ok((
      Self {
        inner,
        closed,
        wake,
      },
      handle,
    ))
  }
}

impl AsyncLink<SlabPage> for RoamUdpLink {
  fn meta(&self) -> &LinkMeta {
    self.inner.meta()
  }

  fn try_send_to(&self, dst: &LinkAddr, buf: &[u8]) -> Option<LinkResult<usize>> {
    if self.closed.get() {
      return Some(Err(LinkError::Closed));
    }
    AsyncLink::<SlabPage>::try_send_to(&self.inner, dst, buf)
  }

  fn try_recv_mmsg(
    &self,
    buf_li: &mut [&mut [u8]],
    out_li: &mut [RxMeta],
  ) -> Option<LinkResult<usize>> {
    if self.closed.get() {
      return Some(Err(LinkError::Closed));
    }
    AsyncLink::<SlabPage>::try_recv_mmsg(&self.inner, buf_li, out_li)
  }

  fn gso_enabled(&self) -> bool {
    self.inner.gso_enabled()
  }

  async fn send_to(&self, dst: &LinkAddr, buf: SlabPage) -> (LinkResult<usize>, SlabPage) {
    if self.closed.get() {
      return (Err(LinkError::Closed), buf);
    }
    self.inner.send_to(dst, buf).await
  }

  async fn recv_from(&self, buf: SlabPage) -> (LinkResult<(usize, LinkAddr)>, SlabPage) {
    let (res, buf) = self.recv_meta_from(buf).await;
    (res.map(|meta| (meta.len, meta.src)), buf)
  }

  async fn recv_meta_from(&self, buf: SlabPage) -> (LinkResult<RxMeta>, SlabPage) {
    if self.closed.get() {
      return (Err(LinkError::Closed), buf);
    }
    match select(self.wake.notified(), self.inner.recv_meta_from(buf)).await {
      Either::Left(()) => (
        Err(LinkError::Closed),
        LocalSlabPool::new(1).take_for(64).expect("slab page"),
      ),
      Either::Right(pair) => pair,
    }
  }

  async fn recv_meta_bytes(&self, buf: BytesMut) -> (LinkResult<RxMeta>, BytesMut) {
    if self.closed.get() {
      return (Err(LinkError::Closed), buf);
    }
    match select(self.wake.notified(), self.inner.recv_meta_bytes(buf)).await {
      Either::Left(()) => (Err(LinkError::Closed), buf_empty()),
      Either::Right(pair) => pair,
    }
  }
}

fn buf_empty() -> BytesMut {
  BytesMut::new()
}

fn open_fd_cnt() -> Option<usize> {
  #[cfg(target_os = "macos")]
  let path = "/dev/fd";
  #[cfg(target_os = "linux")]
  let path = "/proc/self/fd";
  #[cfg(not(any(target_os = "macos", target_os = "linux")))]
  return None;
  fs::read_dir(path).ok().map(|iter| iter.count())
}

/// 40+ consecutive `add_punched_path` roams past `PATH_MAX` (`32`) retire stale
/// slots, reclaim OS fds, and deliver 100% of live stream bytes without stalls.
#[test]
fn hio_roam_past_path_max_retires_fds_and_slots() -> Void {
  Runtime::new()?.block_on(async {
    let listen_addr: SocketAddr = "127.0.0.1:0".parse()?;
    let cfg = MpConfig::default();
    let path_max = cfg.path_max;
    assert_eq!(path_max, 32);

    let server = HioMpListener::plan(listen_addr, 1, cfg.clone())
      .accept()
      .await?;
    let srv_addr = server.local_addr_li()[0];

    let (primary_link, _keep_alive) = RoamUdpLink::bind(listen_addr, LinkId(0))?;
    let client = HioMpConn::connect(vec![primary_link], vec![srv_addr], cfg)?;

    client.wait_established(IO_TIMEOUT).await?;
    server.wait_established(IO_TIMEOUT).await?;

    let chunk_cnt = 42usize;
    let chunk_len = 16 * 1024;
    let expected = make_payload(chunk_cnt * chunk_len, 0x3141_5926_5358_9793);
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;

    let mut close_q: VecDeque<RoamCloseHandle> = VecDeque::new();
    let mut fd_at_cap = None;

    for roam_idx in 0..chunk_cnt {
      let start = roam_idx * chunk_len;
      let is_last = roam_idx + 1 == chunk_cnt;
      client
        .handle()
        .send(
          stream,
          Bytes::copy_from_slice(&expected[start..start + chunk_len]),
          is_last,
        )
        .await?;

      if roam_idx + 1 >= path_max
        && let Some(prev) = close_q.pop_front()
      {
        prev.close();
        yield_now().await;
        sleep(Duration::from_millis(2)).await;
      }

      let id = LinkId(u32::try_from(roam_idx + 1).unwrap_or(u32::MAX));
      let (new_link, close_handle) = RoamUdpLink::bind(listen_addr, id)?;
      close_q.push_back(close_handle);
      let path_id = client.add_punched_path(PunchedPath {
        link: new_link,
        remote: srv_addr,
        rtt: Duration::from_millis(5),
      })?;
      assert!(path_id < path_max);
      yield_now().await;

      if roam_idx + 2 == path_max && fd_at_cap.is_none() {
        sleep(Duration::from_millis(5)).await;
        fd_at_cap = open_fd_cnt();
      }
    }

    sleep(Duration::from_millis(20)).await;
    yield_now().await;
    if let Some(base_fd) = fd_at_cap {
      let final_fd = open_fd_cnt().expect("fd count readable");
      assert!(
        final_fd <= base_fd + 2,
        "socket fds leaked across {chunk_cnt} roams: base_fd={base_fd}, final_fd={final_fd}"
      );
    }
    assert!(client.local_addr_li().len() <= path_max);
    assert!(client.path_delivered_li().len() <= path_max);

    let received = recv_single_stream(server.handle(), expected.len()).await?;
    assert_eq!(received, expected);

    for close in close_q {
      close.close();
    }
    let _ = client.handle().close().await;
    let _ = server.handle().close().await;
    OK
  })
}

#[test]
fn slab_page_open_mut_after_uninit_taint() {
  let pool = LocalSlabPool::new(2);
  let mut tainted = pool.take();
  let cap = tainted.capacity();
  // SAFETY: `tainted` owns `cap` writable bytes the caller may initialize.
  for slot in unsafe { IoBufMut::as_uninit(&mut tainted) }.iter_mut() {
    slot.write(0x7E);
  }
  // SAFETY: all `cap` bytes were initialized above.
  unsafe { SetLen::set_len(&mut tainted, cap) };
  drop(tainted);

  // Recycled block tainted by `as_uninit` must re-initialize via `open_mut`
  // and keep `buf_mut_ptr`, `reserve_head`, `copy_from`, and `prepend` consistent.
  let mut page = pool.take();
  page.prepare_len(64);
  assert_eq!(page.len(), 64);
  assert_eq!(page.as_slice(), &[0u8; 64]);

  page.copy_from(b"abcd");
  assert_eq!(page.as_slice(), b"abcd");

  page.reserve_head(16, 8);
  assert_eq!(page.headroom(), 16);
  let raw_ptr = IoBufMut::buf_mut_ptr(&mut page);
  // SAFETY: `reserve_head(16, 8)` exposed 8 writable bytes starting at `buf_mut_ptr()`.
  unsafe { ptr::copy_nonoverlapping(b"payload!".as_ptr(), raw_ptr, 8) };
  assert_eq!(page.as_slice(), b"payload!");
  assert!(page.prepend(b"hdr:"));
  assert_eq!(page.as_slice(), b"hdr:payload!");
  drop(page);
  assert_eq!(pool.live_block_cnt(), 0);
}
