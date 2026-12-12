//! Reproducible localhost comparison benchmark for mpath, TCP and QUIC.
//!
//! Measures real end-to-end transfer (8 MiB unidirectional stream) and
//! 64-byte ping-pong RTT (2000 samples) over 127.0.0.1 in a single process.
//! Warm-up 3 times, then report the median of 7 measured runs.
//!
//! Human-readable tables are printed by default. Pass `--json` to emit a
//! single-line JSON object for downstream documentation scripts.

use std::{
  cell::RefCell,
  cmp::Ordering,
  env,
  error::Error,
  io,
  net::SocketAddr,
  rc::Rc,
  sync::Arc,
  time::{Duration, Instant},
};

use bytes::Bytes;
use hio::Runtime;
use ihash::hash64;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};
use quinn::{
  ClientConfig as QuinnClientConfig, Connection as QuinnConnection, Endpoint as QuinnEndpoint,
  ServerConfig as QuinnServerConfig,
  crypto::rustls::QuicClientConfig,
  rustls::{
    ClientConfig as RustlsClientConfig, DigitallySignedStruct, Error as RustlsError,
    SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, ring},
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime},
  },
};
use rcgen::generate_simple_self_signed;
use tokio::{
  io::{AsyncReadExt, AsyncWriteExt},
  net::{TcpListener, TcpStream},
  runtime::{Builder as RuntimeBuilder, Runtime as TokioRuntime},
  spawn,
  sync::mpsc::channel,
};

/// Common error type for the benchmark harness.
type BoxError = Box<dyn Error>;
/// Aggregate result from one implementation: stream throughput, RTT P50, RTT P95, parity hash.
type BenchResult = (f64, f64, f64, u64);
/// Result of one stream run: throughput and parity hash.
type StreamResult = (f64, u64);
/// Result of one RTT batch: P50 and P95 in microseconds.
type RttResult = (f64, f64);

/// Pair of QUIC endpoints and connections used by the quinn scenarios.
struct QuinnPair {
  server_endpoint: QuinnEndpoint,
  client_endpoint: QuinnEndpoint,
  server_conn: QuinnConnection,
  client_conn: QuinnConnection,
}

/// Number of warm-up runs per scenario.
const WARMUP_CNT: usize = 3;
/// Number of measured runs per scenario.
const MEASURED_CNT: usize = 7;
/// Total bytes transferred in the stream test.
const TOTAL_BYTE: usize = 8 * 1024 * 1024;
/// Stream payload is sent in fixed 64 KiB chunks.
const CHUNK: usize = 64 * 1024;
/// Number of chunks in the stream test.
const CHUNK_CNT: usize = TOTAL_BYTE / CHUNK;
/// Number of ping-pong round trips in the RTT test.
const PING_PONG_CNT: usize = 2000;
/// Ping-pong payload size.
const PING_LEN: usize = 64;
/// Deterministic payload: every byte is 0x5A so all implementations produce the same parity.
static PAYLOAD: [u8; TOTAL_BYTE] = [0x5A; TOTAL_BYTE];

/// One scenario result.
struct Record {
  name: &'static str,
  stream_mib_s: f64,
  rtt_p50_us: f64,
  rtt_p95_us: f64,
}

/// Skips all certificate checks; used only for the localhost self-signed QUIC test.
#[derive(Debug)]
struct SkipCertVerify;

impl ServerCertVerifier for SkipCertVerify {
  fn verify_server_cert(
    &self,
    _end_entity: &CertificateDer<'_>,
    _intermediates: &[CertificateDer<'_>],
    _server_name: &ServerName<'_>,
    _ocsp_response: &[u8],
    _now: UnixTime,
  ) -> Result<ServerCertVerified, RustlsError> {
    Ok(ServerCertVerified::assertion())
  }

  fn verify_tls12_signature(
    &self,
    _message: &[u8],
    _cert: &CertificateDer<'_>,
    _dss: &DigitallySignedStruct,
  ) -> Result<HandshakeSignatureValid, RustlsError> {
    Ok(HandshakeSignatureValid::assertion())
  }

  fn verify_tls13_signature(
    &self,
    _message: &[u8],
    _cert: &CertificateDer<'_>,
    _dss: &DigitallySignedStruct,
  ) -> Result<HandshakeSignatureValid, RustlsError> {
    Ok(HandshakeSignatureValid::assertion())
  }

  fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
    vec![
      SignatureScheme::ECDSA_NISTP256_SHA256,
      SignatureScheme::ECDSA_NISTP384_SHA384,
      SignatureScheme::ECDSA_NISTP521_SHA512,
      SignatureScheme::ED25519,
      SignatureScheme::RSA_PSS_SHA256,
      SignatureScheme::RSA_PSS_SHA384,
      SignatureScheme::RSA_PSS_SHA512,
      SignatureScheme::RSA_PKCS1_SHA256,
      SignatureScheme::RSA_PKCS1_SHA384,
      SignatureScheme::RSA_PKCS1_SHA512,
    ]
  }
}

/// Wraps a value in `Arc` for APIs that require shared ownership.
/// Centralizes the `Arc` usage so the disallowed-type lint can be suppressed in one place.
#[expect(
  clippy::disallowed_types,
  reason = "rustls/quinn crypto APIs require Arc"
)]
fn crypto_arc<T>(value: T) -> Arc<T> {
  Arc::new(value)
}

/// Ring-backed provider for the quinn client; quinn enables only `rustls-ring`.
#[expect(
  deprecated,
  reason = "rustls only deprecates the ring provider for lacking post-quantum groups"
)]
fn ring_provider() -> CryptoProvider {
  ring::default_provider()
}

fn main() -> Result<(), BoxError> {
  // rustls resolves the process-level provider from its crate features. quinn is built
  // with `rustls-ring` only, so the ring-backed provider is installed automatically and
  // no explicit `install_default` call is needed here.
  let json_mode = env::args().any(|a| a == "--json");

  let (mpath_stream, mpath_p50, mpath_p95, mpath_parity) = bench_mpath()?;
  let (tcp_stream, tcp_p50, tcp_p95, tcp_parity) = bench_tcp()?;
  let (quinn_stream, quinn_p50, quinn_p95, quinn_parity) = bench_quinn()?;

  if mpath_parity != tcp_parity || tcp_parity != quinn_parity {
    return Err(io::Error::other("parity mismatch").into());
  }

  let record_li = [
    Record {
      name: "mpath",
      stream_mib_s: mpath_stream,
      rtt_p50_us: mpath_p50,
      rtt_p95_us: mpath_p95,
    },
    Record {
      name: "tcp",
      stream_mib_s: tcp_stream,
      rtt_p50_us: tcp_p50,
      rtt_p95_us: tcp_p95,
    },
    Record {
      name: "quinn",
      stream_mib_s: quinn_stream,
      rtt_p50_us: quinn_p50,
      rtt_p95_us: quinn_p95,
    },
  ];

  if json_mode {
    print_json(&record_li, mpath_parity);
  } else {
    print_table(&record_li, mpath_parity);
  }
  Ok(())
}

/// Benchmarks mpath-hio over one UDP path on the hio single-thread runtime.
fn bench_mpath() -> Result<BenchResult, BoxError> {
  let rt = Runtime::new()?;
  let bind: SocketAddr = "127.0.0.1:0".parse()?;
  let (client, server) = rt.block_on(async {
    let server = HioMpListener::plan(bind, 1, MpConfig::default())
      .accept()
      .await?;
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 1)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;
    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;
    Ok::<_, BoxError>((client, server))
  })?;

  let client = Rc::new(client);
  let server = Rc::new(server);
  let payload = Bytes::from_static(PAYLOAD.as_slice());

  let mut stream_li = Vec::with_capacity(WARMUP_CNT + MEASURED_CNT);
  let mut parity = 0u64;
  for i in 0..(WARMUP_CNT + MEASURED_CNT) {
    let (mib_s, h) = run_mpath_stream(&rt, Rc::clone(&client), Rc::clone(&server), &payload)?;
    stream_li.push(mib_s);
    if i >= WARMUP_CNT {
      parity = h;
    }
  }
  let stream_median = median(&mut stream_li[WARMUP_CNT..]);

  let mut rtt_li = Vec::with_capacity((WARMUP_CNT + MEASURED_CNT) * PING_PONG_CNT);
  for _ in 0..(WARMUP_CNT + MEASURED_CNT) {
    run_mpath_rtt(&rt, Rc::clone(&client), Rc::clone(&server), &mut rtt_li)?;
  }
  let (p50, p95) = percentile_pair(&mut rtt_li[WARMUP_CNT * PING_PONG_CNT..], 50, 95);

  Ok((stream_median, p50, p95, parity))
}

/// Runs one 8 MiB stream transfer over mpath and returns throughput plus parity hash.
fn run_mpath_stream(
  rt: &Runtime,
  client: Rc<HioMpConn<HioUdpLink>>,
  server: Rc<HioMpConn<HioUdpLink>>,
  payload: &Bytes,
) -> Result<StreamResult, BoxError> {
  let (elapsed, hash) = rt.block_on(async {
    let buf = Rc::new(RefCell::new(vec![0u8; TOTAL_BYTE]));
    let recv_task = rt.spawn({
      let server = Rc::clone(&server);
      let buf = Rc::clone(&buf);
      async move {
        let mut got = 0usize;
        while got < TOTAL_BYTE {
          let chunk = server
            .recv()
            .await
            .ok_or_else(|| io::Error::other("mpath stream recv closed"))?;
          let take = chunk.data.len().min(TOTAL_BYTE - got);
          buf.borrow_mut()[got..got + take].copy_from_slice(&chunk.data[..take]);
          got += take;
          if chunk.fin {
            break;
          }
        }
        Ok::<_, io::Error>(())
      }
    });

    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    let start = Instant::now();
    for i in 0..CHUNK_CNT {
      let fin = i == CHUNK_CNT - 1;
      let off = i * CHUNK;
      client
        .handle()
        .send(stream, payload.slice(off..off + CHUNK), fin)
        .await?;
    }
    recv_task
      .await
      .map_err(|e| io::Error::other(format!("mpath recv task join: {e}")))?
      .map_err(|e| io::Error::other(format!("mpath recv task: {e}")))?;
    let elapsed = start.elapsed();
    let hash = hash64(&buf.borrow());
    Ok::<_, BoxError>((elapsed, hash))
  })?;
  let mib_s = (TOTAL_BYTE as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64();
  Ok((mib_s, hash))
}

/// Runs one RTT measurement batch over mpath unreliable datagrams.
fn run_mpath_rtt(
  rt: &Runtime,
  client: Rc<HioMpConn<HioUdpLink>>,
  server: Rc<HioMpConn<HioUdpLink>>,
  rtt_li: &mut Vec<f64>,
) -> Result<(), BoxError> {
  rt.block_on(async {
    let echo_task = rt.spawn({
      let server = Rc::clone(&server);
      async move {
        for _ in 0..PING_PONG_CNT {
          let dgram = server
            .recv_datagram()
            .await
            .ok_or_else(|| io::Error::other("mpath datagram recv closed"))?;
          server
            .send_datagram(Bytes::copy_from_slice(&dgram))
            .await
            .map_err(|e| io::Error::other(format!("mpath datagram send: {e}")))?;
        }
        Ok::<_, io::Error>(())
      }
    });

    let ping = Bytes::copy_from_slice(&PAYLOAD[..PING_LEN]);
    let mut pong_buf = [0u8; PING_LEN];
    for _ in 0..PING_PONG_CNT {
      let start = Instant::now();
      client
        .send_datagram(Bytes::copy_from_slice(&ping))
        .await
        .map_err(|e| io::Error::other(format!("mpath datagram send: {e}")))?;
      let pong = client
        .recv_datagram()
        .await
        .ok_or_else(|| io::Error::other("mpath datagram recv closed"))?;
      let take = pong.len().min(PING_LEN);
      pong_buf[..take].copy_from_slice(&pong[..take]);
      let us = start.elapsed().as_micros() as f64;
      rtt_li.push(us);
    }
    echo_task
      .await
      .map_err(|e| io::Error::other(format!("mpath echo task join: {e}")))?
      .map_err(|e| io::Error::other(format!("mpath echo task: {e}")))?;
    Ok::<_, BoxError>(())
  })?;
  Ok(())
}

/// Benchmarks tokio TCP loopback on a current_thread runtime.
fn bench_tcp() -> Result<BenchResult, BoxError> {
  let rt = RuntimeBuilder::new_current_thread().enable_all().build()?;
  let bind: SocketAddr = "127.0.0.1:0".parse()?;
  let (stream_median, parity) = run_tcp_stream_batch(&rt, bind)?;
  let (p50, p95) = run_tcp_rtt_batch(&rt, bind)?;
  Ok((stream_median, p50, p95, parity))
}

/// Runs warm-up + measured 8 MiB stream transfers over fresh TCP connections.
fn run_tcp_stream_batch(rt: &TokioRuntime, bind: SocketAddr) -> Result<StreamResult, BoxError> {
  let (mut client, mut server) = rt.block_on(async {
    let listener = TcpListener::bind(bind).await?;
    let local_addr = listener.local_addr()?;
    let client = TcpStream::connect(local_addr).await?;
    let (server, _) = listener.accept().await?;
    Ok::<_, io::Error>((client, server))
  })?;

  let (cmd_tx, mut cmd_rx) = channel::<()>(1);
  let (res_tx, mut res_rx) = channel::<Vec<u8>>(1);
  let server_task = rt.spawn(async move {
    loop {
      match cmd_rx.recv().await {
        Some(()) => {
          let mut buf = vec![0u8; TOTAL_BYTE];
          let mut got = 0usize;
          while got < TOTAL_BYTE {
            let n = server.read(&mut buf[got..]).await?;
            if n == 0 {
              return Err(io::Error::other("tcp server read closed"));
            }
            got += n;
          }
          res_tx.send(buf).await.ok();
        }
        None => break Ok::<_, io::Error>(()),
      }
    }
  });

  let mut stream_li = Vec::with_capacity(WARMUP_CNT + MEASURED_CNT);
  let mut parity = 0u64;
  for i in 0..(WARMUP_CNT + MEASURED_CNT) {
    let (elapsed, h) = rt.block_on(async {
      cmd_tx.send(()).await.ok();
      let start = Instant::now();
      for c in 0..CHUNK_CNT {
        let off = c * CHUNK;
        client.write_all(&PAYLOAD[off..off + CHUNK]).await?;
      }
      client.flush().await?;
      let buf = res_rx
        .recv()
        .await
        .ok_or_else(|| io::Error::other("tcp stream result channel closed"))?;
      let elapsed = start.elapsed();
      let hash = hash64(&buf);
      Ok::<_, BoxError>((elapsed, hash))
    })?;
    let mib_s = (TOTAL_BYTE as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64();
    stream_li.push(mib_s);
    if i >= WARMUP_CNT {
      parity = h;
    }
  }
  drop(cmd_tx);
  rt.block_on(server_task)
    .map_err(|e| io::Error::other(format!("tcp stream server task join: {e}")))?
    .map_err(|e| io::Error::other(format!("tcp stream server task: {e}")))?;

  let stream_median = median(&mut stream_li[WARMUP_CNT..]);
  Ok((stream_median, parity))
}

/// Runs warm-up + measured RTT batches over fresh TCP connections.
fn run_tcp_rtt_batch(rt: &TokioRuntime, bind: SocketAddr) -> Result<RttResult, BoxError> {
  let (mut client, mut server) = rt.block_on(async {
    let listener = TcpListener::bind(bind).await?;
    let local_addr = listener.local_addr()?;
    let client = TcpStream::connect(local_addr).await?;
    let (server, _) = listener.accept().await?;
    Ok::<_, io::Error>((client, server))
  })?;

  let (cmd_tx, mut cmd_rx) = channel::<()>(1);
  let (done_tx, mut done_rx) = channel::<()>(1);
  let server_task = rt.spawn(async move {
    loop {
      match cmd_rx.recv().await {
        Some(()) => {
          let mut buf = [0u8; PING_LEN];
          for _ in 0..PING_PONG_CNT {
            server.read_exact(&mut buf).await?;
            server.write_all(&buf).await?;
          }
          done_tx.send(()).await.ok();
        }
        None => break Ok::<_, io::Error>(()),
      }
    }
  });

  let mut rtt_li = Vec::with_capacity((WARMUP_CNT + MEASURED_CNT) * PING_PONG_CNT);
  let ping = &PAYLOAD[..PING_LEN];
  let mut pong = [0u8; PING_LEN];
  for _ in 0..(WARMUP_CNT + MEASURED_CNT) {
    rt.block_on(async {
      cmd_tx.send(()).await.ok();
      for _ in 0..PING_PONG_CNT {
        let start = Instant::now();
        client.write_all(ping).await?;
        client.read_exact(&mut pong).await?;
        let us = start.elapsed().as_micros() as f64;
        rtt_li.push(us);
      }
      done_rx
        .recv()
        .await
        .ok_or_else(|| io::Error::other("tcp rtt done channel closed"))?;
      Ok::<_, BoxError>(())
    })?;
  }
  drop(cmd_tx);
  rt.block_on(server_task)
    .map_err(|e| io::Error::other(format!("tcp rtt server task join: {e}")))?
    .map_err(|e| io::Error::other(format!("tcp rtt server task: {e}")))?;

  let (p50, p95) = percentile_pair(&mut rtt_li[WARMUP_CNT * PING_PONG_CNT..], 50, 95);
  Ok((p50, p95))
}

/// Benchmarks quinn 0.11 loopback QUIC on a current_thread tokio runtime.
fn bench_quinn() -> Result<BenchResult, BoxError> {
  let rt = RuntimeBuilder::new_current_thread().enable_all().build()?;
  let bind: SocketAddr = "127.0.0.1:0".parse()?;
  let (stream_median, parity) = run_quinn_stream_batch(&rt, bind)?;
  let (p50, p95) = run_quinn_rtt_batch(&rt, bind)?;
  Ok((stream_median, p50, p95, parity))
}

/// Builds a fresh QUIC connection pair and returns both endpoint and connection handles.
/// Endpoints must be kept alive while the connection is used.
async fn build_quinn_pair(bind: SocketAddr) -> Result<QuinnPair, BoxError> {
  let cert = generate_simple_self_signed(vec!["localhost".into()])?;
  let cert_der = cert.cert.der().clone();
  let key_der = PrivateKeyDer::try_from(cert.signing_key.serialize_der())
    .map_err(|_| io::Error::other("invalid quinn server key"))?;
  let server_config = QuinnServerConfig::with_single_cert(vec![cert_der], key_der)?;
  let server_endpoint = QuinnEndpoint::server(server_config, bind)?;
  let server_addr = server_endpoint.local_addr()?;

  let rustls_cfg = RustlsClientConfig::builder_with_provider(crypto_arc(ring_provider()))
    .with_safe_default_protocol_versions()?
    .dangerous()
    .with_custom_certificate_verifier(crypto_arc(SkipCertVerify))
    .with_no_client_auth();
  let quic_cfg = QuicClientConfig::try_from(rustls_cfg)?;
  let client_config = QuinnClientConfig::new(crypto_arc(quic_cfg));
  let client_endpoint = QuinnEndpoint::client(bind)?;
  let client_connecting = client_endpoint.connect_with(client_config, server_addr, "localhost")?;

  let incoming = server_endpoint
    .accept()
    .await
    .ok_or_else(|| io::Error::other("quinn server endpoint closed"))?;
  let server_task = spawn(async move {
    incoming
      .accept()
      .map_err(|e| io::Error::other(format!("quinn incoming accept: {e}")))?
      .await
      .map_err(|e| io::Error::other(format!("quinn server connecting: {e}")))
  });
  let client_conn = client_connecting
    .await
    .map_err(|e| io::Error::other(format!("quinn client connecting: {e}")))?;
  let server_conn = server_task
    .await
    .map_err(|e| io::Error::other(format!("quinn server task join: {e}")))?
    .map_err(|e| io::Error::other(format!("quinn server task: {e}")))?;
  Ok(QuinnPair {
    server_endpoint,
    client_endpoint,
    server_conn,
    client_conn,
  })
}

/// Runs warm-up + measured 8 MiB stream transfers over fresh QUIC connections.
fn run_quinn_stream_batch(rt: &TokioRuntime, bind: SocketAddr) -> Result<StreamResult, BoxError> {
  let QuinnPair {
    server_endpoint,
    client_endpoint,
    server_conn,
    client_conn,
  } = rt.block_on(build_quinn_pair(bind))?;

  let (cmd_tx, mut cmd_rx) = channel::<()>(1);
  let (res_tx, mut res_rx) = channel::<Vec<u8>>(1);
  let server_task = rt.spawn(async move {
    loop {
      match cmd_rx.recv().await {
        Some(()) => {
          let (mut send, mut recv) = server_conn.accept_bi().await?;
          let mut buf = vec![0u8; TOTAL_BYTE];
          let mut got = 0usize;
          while got < TOTAL_BYTE {
            let n = recv.read(&mut buf[got..]).await?;
            match n {
              Some(n) => got += n,
              None => return Err(io::Error::other("quinn server stream closed early")),
            }
          }
          send.finish()?;
          res_tx.send(buf).await.ok();
        }
        None => break Ok::<_, io::Error>(()),
      }
    }
  });

  let mut stream_li = Vec::with_capacity(WARMUP_CNT + MEASURED_CNT);
  let mut parity = 0u64;
  for i in 0..(WARMUP_CNT + MEASURED_CNT) {
    let (elapsed, h) = rt.block_on(async {
      cmd_tx.send(()).await.ok();
      let (mut send, _recv) = client_conn.open_bi().await?;
      let start = Instant::now();
      for c in 0..CHUNK_CNT {
        let off = c * CHUNK;
        send.write_all(&PAYLOAD[off..off + CHUNK]).await?;
      }
      send.finish()?;
      let buf = res_rx
        .recv()
        .await
        .ok_or_else(|| io::Error::other("quinn stream result channel closed"))?;
      let elapsed = start.elapsed();
      let hash = hash64(&buf);
      Ok::<_, BoxError>((elapsed, hash))
    })?;
    let mib_s = (TOTAL_BYTE as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64();
    stream_li.push(mib_s);
    if i >= WARMUP_CNT {
      parity = h;
    }
  }
  drop(cmd_tx);
  rt.block_on(server_task)
    .map_err(|e| io::Error::other(format!("quinn stream server task join: {e}")))?
    .map_err(|e| io::Error::other(format!("quinn stream server task: {e}")))?;

  drop(server_endpoint);
  drop(client_endpoint);
  let stream_median = median(&mut stream_li[WARMUP_CNT..]);
  Ok((stream_median, parity))
}

/// Runs warm-up + measured RTT batches over fresh QUIC connections.
fn run_quinn_rtt_batch(rt: &TokioRuntime, bind: SocketAddr) -> Result<RttResult, BoxError> {
  let QuinnPair {
    server_endpoint,
    client_endpoint,
    server_conn,
    client_conn,
  } = rt.block_on(build_quinn_pair(bind))?;

  let (cmd_tx, mut cmd_rx) = channel::<()>(1);
  let (done_tx, mut done_rx) = channel::<()>(1);
  let server_task = rt.spawn(async move {
    loop {
      match cmd_rx.recv().await {
        Some(()) => {
          let (mut send, mut recv) = server_conn.accept_bi().await?;
          let mut buf = [0u8; PING_LEN];
          for _ in 0..PING_PONG_CNT {
            recv
              .read_exact(&mut buf)
              .await
              .map_err(|e| io::Error::other(format!("quinn rtt recv: {e}")))?;
            send.write_all(&buf).await?;
          }
          send.finish()?;
          done_tx.send(()).await.ok();
        }
        None => break Ok::<_, io::Error>(()),
      }
    }
  });

  let mut rtt_li = Vec::with_capacity((WARMUP_CNT + MEASURED_CNT) * PING_PONG_CNT);
  let ping = &PAYLOAD[..PING_LEN];
  let mut pong = [0u8; PING_LEN];
  for _ in 0..(WARMUP_CNT + MEASURED_CNT) {
    rt.block_on(async {
      cmd_tx.send(()).await.ok();
      let (mut send, mut recv) = client_conn.open_bi().await?;
      for _ in 0..PING_PONG_CNT {
        let start = Instant::now();
        send.write_all(ping).await?;
        recv.read_exact(&mut pong).await?;
        let us = start.elapsed().as_micros() as f64;
        rtt_li.push(us);
      }
      send.finish()?;
      done_rx
        .recv()
        .await
        .ok_or_else(|| io::Error::other("quinn rtt done channel closed"))?;
      Ok::<_, BoxError>(())
    })?;
  }
  drop(cmd_tx);
  rt.block_on(server_task)
    .map_err(|e| io::Error::other(format!("quinn rtt server task join: {e}")))?
    .map_err(|e| io::Error::other(format!("quinn rtt server task: {e}")))?;

  drop(server_endpoint);
  drop(client_endpoint);
  let (p50, p95) = percentile_pair(&mut rtt_li[WARMUP_CNT * PING_PONG_CNT..], 50, 95);
  Ok((p50, p95))
}

/// Returns the median of a slice (sorted in place).
fn median(li: &mut [f64]) -> f64 {
  li.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
  li[li.len() / 2]
}

/// Returns the requested percentiles of a slice (sorted in place).
fn percentile_pair(li: &mut [f64], p_a: usize, p_b: usize) -> (f64, f64) {
  li.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
  (percentile_sorted(li, p_a), percentile_sorted(li, p_b))
}

fn percentile_sorted(li: &[f64], p: usize) -> f64 {
  if li.is_empty() {
    return 0.0;
  }
  let idx = ((li.len() - 1) * p) / 100;
  li[idx.min(li.len() - 1)]
}

/// Prints the human-readable Markdown table.
fn print_table(record_li: &[Record], parity: u64) {
  println!("# mpath-hio localhost comparison");
  println!();
  println!("| name  | stream (MiB/s) | RTT P50 (us) | RTT P95 (us) |");
  println!("|-------|----------------:|-------------:|-------------:|");
  for r in record_li {
    println!(
      "| {:5} | {:14.1} | {:12.1} | {:12.1} |",
      r.name, r.stream_mib_s, r.rtt_p50_us, r.rtt_p95_us
    );
  }
  println!();
  println!("parity: `0x{parity:x}`");
}

/// Prints the single-line JSON object consumed by documentation scripts.
fn print_json(record_li: &[Record], parity: u64) {
  let arch = env::consts::ARCH;
  let os = env::consts::OS;
  let stream_json = record_li
    .iter()
    .map(|r| {
      format!(
        "{{\"name\":\"{}\",\"mib_s\":{:.1}}}",
        r.name, r.stream_mib_s
      )
    })
    .collect::<Vec<_>>()
    .join(",");
  let rtt_json = record_li
    .iter()
    .map(|r| {
      format!(
        "{{\"name\":\"{}\",\"p50_us\":{:.1},\"p95_us\":{:.1}}}",
        r.name, r.rtt_p50_us, r.rtt_p95_us
      )
    })
    .collect::<Vec<_>>()
    .join(",");
  println!(
    "{{\"arch\":\"{arch}\",\"os\":\"{os}\",\"parity\":\"0x{parity:x}\",\"stream_li\":[{stream_json}],\"rtt_li\":[{rtt_json}]}}"
  );
}
