use std::{
  hint::black_box,
  net::{Ipv4Addr, SocketAddr},
  time::{Duration, Instant},
};

use bytes::Bytes;
use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use hio::Runtime;
use mpath_hio::{
  HioUdpLink, LocalSlabPool, MuxTimerWheel, SLAB_CAP, SlabPage, TcpLink, TcpListener,
};
use mpath_link::{AsyncLink, LinkId, RxMeta};
use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

/// Datagram size used by every UDP/TCP baseline (one Ethernet-MTU payload).
const PKT_LEN: usize = 1380;
/// Datagrams per batch send/receive (the mux's GSO burst shape).
const BATCH: usize = 64;
/// Segments in one GRO super-packet (Linux `UDP_GRO` upper bound).
const GRO_SEG_CNT: usize = 44;

fn loopback() -> SocketAddr {
  SocketAddr::from((Ipv4Addr::LOCALHOST, 0))
}

/// Timer-wheel tick cost at the session counts the mux actually sees: a single
/// session, a small shared port, a busy shard, and the 10k-session target.
fn bench_mux_timer_wheel(c: &mut Criterion) {
  for session_cnt in [1usize, 64, 1024, 10_000] {
    let mut group = c.benchmark_group(format!("hio_mux_timer_{session_cnt}"));
    group.throughput(Throughput::Elements(session_cnt as u64));
    group.bench_function("upsert_and_expire", |b| {
      let base = Instant::now();
      let mut wheel = MuxTimerWheel::new(base);
      let slot_li: Vec<u32> = (0..session_cnt)
        .map(|idx| wheel.alloc_slot(idx as u64))
        .collect();
      let mut expired = Vec::with_capacity(session_cnt);
      let mut tick = 0u64;
      b.iter(|| {
        tick += 1;
        let now = base + Duration::from_millis(tick * 50);
        for (idx, &slot) in slot_li.iter().enumerate() {
          let off_us = 200 + ((idx as u64 * 131 + tick * 17) % 15_000);
          wheel.upsert(slot, Some(now + Duration::from_micros(off_us)), now);
        }
        black_box(wheel.next_deadline());
        expired.clear();
        wheel.pop_expired(now + Duration::from_millis(20), &mut expired);
        black_box(expired.len());
      });
    });
    group.finish();
  }
}

/// UDP batch path: one `sendmmsg` burst of `BATCH` datagrams, then a
/// `recvmmsg` drain. Reports the accepted datagram count per iteration.
fn bench_udp_batch(c: &mut Criterion) {
  let Ok(rt) = Runtime::new() else {
    return;
  };
  let (cli, srv) = rt.block_on(async {
    let cli = HioUdpLink::bind(loopback()).expect("udp bind");
    let srv = HioUdpLink::bind(loopback()).expect("udp bind");
    (cli, srv)
  });
  let dst = *srv.local();
  let payload = [0x5Au8; PKT_LEN];
  let seg_li: Vec<&[u8]> = (0..BATCH).map(|_| payload.as_slice()).collect();
  let mut buf_li: Vec<Vec<u8>> = (0..BATCH).map(|_| vec![0u8; PKT_LEN]).collect();
  let mut out_li = [RxMeta::DEFAULT; BATCH];

  let mut group = c.benchmark_group("hio_udp_batch");
  group.throughput(Throughput::Bytes((PKT_LEN * BATCH) as u64));
  group.bench_function("send_recv_64x1380", |b| {
    b.iter(|| {
      let mut sent = 0usize;
      while sent < BATCH {
        match AsyncLink::<SlabPage>::try_send_mmsg(&cli, &dst, &seg_li[sent..]) {
          Some(Ok(n)) if n > 0 => sent += n,
          _ => break,
        }
      }
      let mut got = 0usize;
      // The loopback socket can coalesce or reorder, so drain until the burst
      // is accounted for or the kernel reports it empty.
      for _ in 0..BATCH {
        let mut slot_li: Vec<&mut [u8]> = buf_li.iter_mut().map(Vec::as_mut_slice).collect();
        match AsyncLink::<SlabPage>::try_recv_mmsg(&srv, &mut slot_li, &mut out_li) {
          Some(Ok(n)) if n > 0 => {
            got += n;
            if got >= sent {
              break;
            }
          }
          _ => break,
        }
      }
      black_box((sent, got));
    });
  });
  group.finish();

  // GSO/GRO offload is Linux-only; on other targets `gso_enabled()` is false
  // and the benchmark is skipped instead of measuring an instant `None`.
  if !AsyncLink::<SlabPage>::gso_enabled(&cli) {
    eprintln!("hio_gso: skipped, kernel/host does not expose UDP_SEGMENT offload");
    return;
  }
  let mut gso_group = c.benchmark_group("hio_gso");
  gso_group.throughput(Throughput::Bytes((PKT_LEN * BATCH) as u64));
  gso_group.bench_function("send_64x1380_recv_coalesced", |b| {
    let mut rx_buf = vec![0u8; PKT_LEN * BATCH];
    b.iter(|| {
      let sent = AsyncLink::<SlabPage>::try_send_gso_vectored(&cli, &dst, &seg_li, PKT_LEN as u16);
      let mut got = 0usize;
      for _ in 0..4 {
        match AsyncLink::<SlabPage>::try_recv_from(&srv, &mut rx_buf) {
          Some(Ok((len, _))) if len > 0 => {
            got += len;
            if got >= PKT_LEN * BATCH {
              break;
            }
          }
          _ => break,
        }
      }
      black_box((sent, got));
    });
  });
  gso_group.finish();
}

/// Shared-buffer slicing: the GRO path hands 44 segment views to the session by
/// refcounted `Bytes::slice`; the copy baseline allocates one `Bytes` per
/// segment. This is the zero-copy vs copy delta the driver pays per super-packet.
fn bench_gro_shared_slice(c: &mut Criterion) {
  let super_pkt = Bytes::from(vec![0x5Au8; PKT_LEN * GRO_SEG_CNT]);
  let mut group = c.benchmark_group("hio_gro_slice");
  group.throughput(Throughput::Bytes(super_pkt.len() as u64));
  group.bench_function("shared_zero_copy_44seg", |b| {
    b.iter(|| {
      let mut byte_cnt = 0usize;
      for idx in 0..GRO_SEG_CNT {
        let seg = super_pkt.slice(idx * PKT_LEN..(idx + 1) * PKT_LEN);
        byte_cnt += seg.len();
      }
      black_box(byte_cnt);
    });
  });
  group.bench_function("copy_44seg", |b| {
    b.iter(|| {
      let mut byte_cnt = 0usize;
      for idx in 0..GRO_SEG_CNT {
        let seg = Bytes::copy_from_slice(&super_pkt[idx * PKT_LEN..(idx + 1) * PKT_LEN]);
        byte_cnt += seg.len();
      }
      black_box(byte_cnt);
    });
  });
  group.finish();
}

/// Zero-copy slab seal/open with front headroom against the heap copy path.
fn bench_slab_obfs_zero_copy_tx_rx(c: &mut Criterion) {
  let payload = vec![0x5Au8; PKT_LEN];
  let pool = LocalSlabPool::new(64);
  let key = ObfsKey::from_uuid([0x42; 16]);
  let mut group = c.benchmark_group("hio_slab_obfs");
  group.throughput(Throughput::Bytes(payload.len() as u64));

  group.bench_function("slab_reserve_seal_open_head_1380b", |b| {
    let mut ctr = 0u64;
    b.iter(|| {
      ctr = ctr.wrapping_add(1);
      let mut page = pool.take_for(SLAB_CAP).expect("slab page");
      page.reserve_head(OBFS_HDR_LEN, payload.len());
      page.as_mut_slice().copy_from_slice(&payload);
      assert!(page.unadvance(OBFS_HDR_LEN));
      let wire_len = key
        .seal_in_place(true, ctr, page.as_mut_slice(), payload.len())
        .expect("seal");
      page.truncate(wire_len);
      let plain_len = key.open_in_place(page.as_mut_slice()).expect("open").len();
      let view = &page.as_slice()[OBFS_HDR_LEN..OBFS_HDR_LEN + plain_len];
      black_box(view[0]);
      drop(page);
    });
  });

  group.bench_function("heap_copy_seal_open_1380b", |b| {
    let mut ctr = 0u64;
    b.iter(|| {
      ctr = ctr.wrapping_add(1);
      let mut buf = vec![0u8; OBFS_HDR_LEN + payload.len()];
      buf[OBFS_HDR_LEN..].copy_from_slice(&payload);
      let wire_len = key
        .seal_in_place(true, ctr, &mut buf, payload.len())
        .expect("seal");
      buf.truncate(wire_len);
      let plain_len = key.open_in_place(&mut buf).expect("open").len();
      black_box(buf[OBFS_HDR_LEN]);
      black_box(plain_len);
    });
  });
  group.finish();
}

/// TCP loopback round trip through the framed `TcpLink` carrier. Each iteration
/// sends one 1380 B frame and receives it, reporting both directions as bytes.
fn bench_tcp_loopback(c: &mut Criterion) {
  let Ok(rt) = Runtime::new() else {
    return;
  };
  let (cli, srv) = rt.block_on(async {
    let listener = TcpListener::bind(loopback()).await.expect("tcp bind");
    let target = listener
      .local_addr()
      .to_socket_addr()
      .expect("loopback addr");
    let dial = TcpLink::connect(target, LinkId(1));
    let accept = listener.accept(LinkId(2));
    (
      dial.await.expect("tcp connect"),
      accept.await.expect("tcp accept"),
    )
  });
  let dst = *cli.remote_addr();
  let pool = LocalSlabPool::new(8);
  let mut tx_opt = Some(pool.take_for(SLAB_CAP).expect("slab page"));
  let mut rx_opt = Some(pool.take_for(SLAB_CAP).expect("slab page"));
  if let Some(page) = tx_opt.as_mut() {
    page.prepare_len(PKT_LEN);
  }

  let mut group = c.benchmark_group("hio_tcp_loopback");
  group.throughput(Throughput::Bytes((PKT_LEN * 2) as u64));
  group.bench_function("roundtrip_1380b", |b| {
    b.iter(|| {
      let tx = tx_opt.take().expect("tx page");
      let (sent, tx) = rt.block_on(cli.send_to(&dst, tx));
      black_box(sent.expect("tcp send"));
      tx_opt = Some(tx);
      let rx = rx_opt.take().expect("rx page");
      let (res, rx) = rt.block_on(srv.recv_from(rx));
      let (len, _src) = res.expect("tcp recv");
      black_box(len);
      rx_opt = Some(rx);
    });
  });
  group.finish();
}

criterion_group!(
  benches,
  bench_mux_timer_wheel,
  bench_udp_batch,
  bench_gro_shared_slice,
  bench_slab_obfs_zero_copy_tx_rx,
  bench_tcp_loopback
);
criterion_main!(benches);
