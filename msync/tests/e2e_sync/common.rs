//! Shared fixtures for the `msync` end-to-end tests: temp dirs, serve
//! processes, port reservation and stdio control-channel bridging.

use std::{
  cell::Cell,
  env::temp_dir,
  fs,
  io::{BufRead, BufReader, Error as IoError, ErrorKind, Read, Write},
  net::{Shutdown, SocketAddr, TcpStream as StdTcpStream, UdpSocket},
  path::{Path, PathBuf},
  process::{Child, ChildStderr, Command as ProcessCommand, Output, Stdio, id as process_id},
  result::Result as StdResult,
  sync::mpsc::{Receiver, channel},
  thread::{self, JoinHandle},
  time::{Duration, SystemTime, UNIX_EPOCH},
};

use aok::anyhow;
use hio::{
  chan::{AsyncRx, MAsyncTx, mpsc},
  sync::Mutex,
};
use mpath_cc::CongestionMode;
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_ctl::{ControlChannel, ControlMsg, Error as CtlError, PeerEndpoint, Result as CtlResult};
use mpath_ssh::CTL_PRELUDE;
use msync::{
  ConflictPolicy, Result as MsyncResult, SyncStats,
  cli::{CommonOpt, CompressMode, ServeOpt},
  runner::run_serve_notify,
};

thread_local! {
  static TMP_SEQ: Cell<u64> = const { Cell::new(0) };
  static E2E_PORT_CURSOR: Cell<u16> = const { Cell::new(0) };
}

pub(super) struct TempDir(PathBuf);

impl TempDir {
  pub(super) fn new(label: &str) -> aok::Result<Self> {
    let seq = TMP_SEQ.with(|c| {
      let cur = c.get();
      let next = if cur == 0 {
        let mut buf = [0u8; 4];
        let _ = getrandom::fill(&mut buf);
        (u64::from(u32::from_le_bytes(buf)) << 16) | 1
      } else {
        cur.wrapping_add(1)
      };
      c.set(next);
      next
    });
    let nanos = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap_or_default()
      .as_nanos();
    let pid = process_id();
    let path = temp_dir().join(format!("msync-e2e-{label}-{pid}-{nanos}-{seq}"));
    fs::create_dir_all(&path)?;
    Ok(Self(path))
  }

  pub(super) fn path(&self) -> &Path {
    &self.0
  }
}

impl Drop for TempDir {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.0);
  }
}

pub(super) struct ChildGuard {
  child: Option<Child>,
  stderr_handle: Option<JoinHandle<String>>,
}

impl ChildGuard {
  pub(super) fn wait_output(mut self) -> aok::Result<(Output, String)> {
    let child = self.child.take().ok_or_else(|| anyhow!("child missing"))?;
    let out = child.wait_with_output()?;
    let stderr_text = self
      .stderr_handle
      .take()
      .and_then(|h| h.join().ok())
      .unwrap_or_default();
    Ok((out, stderr_text))
  }
}

impl Drop for ChildGuard {
  fn drop(&mut self) {
    if let Some(mut child) = self.child.take() {
      let _ = child.kill();
      let _ = child.wait();
    }
    if let Some(handle) = self.stderr_handle.take() {
      let _ = handle.join();
    }
  }
}

pub(super) struct RunningServer {
  pub(super) guard: ChildGuard,
  pub(super) port: u16,
}

pub(super) fn pick_udp_port_base(port_cnt: usize) -> aok::Result<u16> {
  let step = u16::try_from(port_cnt.max(1)).unwrap_or(4);
  let mut rand_buf = [0u8; 2];
  let _ = getrandom::fill(&mut rand_buf);
  let jitter = (u16::from_le_bytes(rand_buf) % 450) * 16;
  let seed = 20_000 + (u16::try_from(process_id() % 400).unwrap_or(0) * 16 + jitter) % 7_500;
  for _ in 0..128 {
    let base = E2E_PORT_CURSOR.with(|c| {
      let cur = c.get();
      let start = if (20_000..=27_800).contains(&cur) {
        cur
      } else {
        seed
      };
      c.set(start + step);
      start
    });
    let mut held = Vec::with_capacity(port_cnt);
    let mut all_ok = true;
    for offset in 0..port_cnt {
      let port = base + u16::try_from(offset).unwrap_or(0);
      match UdpSocket::bind(("127.0.0.1", port)) {
        Ok(sock) => held.push(sock),
        Err(_) => {
          all_ok = false;
          break;
        }
      }
    }
    if all_ok {
      return Ok(base);
    }
  }
  Err(anyhow!(
    "failed to reserve {port_cnt} consecutive UDP ports"
  ))
}

pub(super) fn default_common() -> CommonOpt {
  CommonOpt {
    port_cnt: 4,
    tcp_conn_cnt: 3,
    worker_cnt: 1,
    pin_cpu: false,
    cc_mode: CongestionMode::Highspeed,
    compress: CompressMode::Auto,
    subdir: None,
    respect_gitignore: true,
    ignore_file: None,
    exclude_li: Vec::new(),
    delete: false,
    dry_run: false,
    verbose: false,
    quiet: false,
    progress: false,
    stall_timeout_secs: 60,
    conflict: ConflictPolicy::Newest,
    watch: false,
    secret: Some("e2e-test-secret".to_owned()),
    secret_ro: false,
    secret_file: None,
    insecure_dev_secret: false,
    json: false,
  }
}

type ReadyLine = (Receiver<StdResult<String, String>>, JoinHandle<String>);

fn wait_for_ready_line(stderr: ChildStderr) -> ReadyLine {
  let (tx, rx) = channel();
  let handle = thread::spawn(move || {
    let mut reader = BufReader::new(stderr);
    let mut all = String::new();
    let mut line = String::new();
    let mut sent = false;
    loop {
      line.clear();
      match reader.read_line(&mut line) {
        Ok(0) => break,
        Ok(_) => {
          all.push_str(&line);
          if !sent && line.contains("msync serve listening on") {
            sent = true;
            let _ = tx.send(Ok(line.clone()));
          }
        }
        Err(err) => {
          if !sent {
            sent = true;
            let _ = tx.send(Err(err.to_string()));
          }
          break;
        }
      }
    }
    if !sent {
      let _ = tx.send(Err(format!(
        "server exited before ready line; stderr={all}"
      )));
    }
    all
  });
  (rx, handle)
}

pub(super) fn spawn_serve_once(
  bin: &str,
  dir: &Path,
  extra_arg_li: &[&str],
  port_cnt: usize,
) -> aok::Result<RunningServer> {
  let dir_str = dir.to_str().ok_or_else(|| anyhow!("non-utf8 dir"))?;
  let port_cnt_str = port_cnt.to_string();
  let mut last_err = anyhow!("failed to spawn serve");
  for _ in 0..8 {
    let port = pick_udp_port_base(port_cnt)?;
    let listen = format!("127.0.0.1:{port}");
    let mut child = ProcessCommand::new(bin)
      .args([
        "serve",
        dir_str,
        "--listen",
        &listen,
        "--once",
        "--ports",
        &port_cnt_str,
        "--no-pin",
      ])
      .args(extra_arg_li)
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()?;
    let stderr = child
      .stderr
      .take()
      .ok_or_else(|| anyhow!("missing child stderr"))?;
    let (rx, stderr_handle) = wait_for_ready_line(stderr);
    let guard = ChildGuard {
      child: Some(child),
      stderr_handle: Some(stderr_handle),
    };
    match rx.recv_timeout(Duration::from_secs(10)) {
      Ok(Ok(_)) => return Ok(RunningServer { guard, port }),
      Ok(Err(msg)) => last_err = anyhow!("{msg}"),
      Err(err) => last_err = anyhow!("ready wait failed: {err}"),
    }
  }
  Err(last_err)
}

type ServeThread = (
  JoinHandle<MsyncResult<Option<SyncStats>>>,
  Receiver<SocketAddr>,
);

pub(super) fn spawn_serve_thread(opt: ServeOpt) -> ServeThread {
  let (ready_tx, ready_rx) = channel();
  let handle = thread::spawn(move || run_serve_notify(opt, Some(ready_tx)));
  (handle, ready_rx)
}

pub(super) fn assert_json_metrics(line: &str) {
  let trimmed = line.trim();
  assert!(
    trimmed.starts_with('{') && trimmed.ends_with('}'),
    "bad json: {trimmed}"
  );
  for key in [
    "\"elapsed_ms\":",
    "\"total_files\":",
    "\"logical_bytes\":",
    "\"wire_bytes\":",
    "\"compressed_bytes\":",
    "\"reused_bytes\":",
    "\"throughput_mbps\":",
    "\"cc_mode\":",
    "\"ports_used\":",
    "\"loss_retransmits\":",
    "\"loss_ppm\":",
    "\"root_digest\":\"",
  ] {
    assert!(trimmed.contains(key), "missing {key} in {trimmed}");
  }
}

pub(super) fn make_varied_payload(total: usize, seed: u64) -> Vec<u8> {
  let mut buf = Vec::with_capacity(total);
  let mut x = seed;
  while buf.len() < total {
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    let byte_li = x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
    let take = byte_li.len().min(total - buf.len());
    buf.extend_from_slice(&byte_li[..take]);
  }
  buf
}

pub(super) type BridgedRx = Mutex<AsyncRx<mpsc::Ring<StdResult<ControlMsg, CtlError>>>>;

pub(super) struct BridgedCtl {
  remote: PeerEndpoint,
  tx: MAsyncTx<mpsc::Ring<Option<ControlMsg>>>,
  rx: BridgedRx,
}

impl ControlChannel for BridgedCtl {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> CtlResult<()> {
    self
      .tx
      .send(Some(msg.clone()))
      .await
      .map_err(|_| CtlError::Closed)
  }

  async fn recv(&self) -> CtlResult<ControlMsg> {
    self
      .rx
      .lock()
      .await
      .recv()
      .await
      .map_err(|_| CtlError::Closed)?
  }

  async fn close(&self) -> CtlResult<()> {
    let _ = self.tx.try_send(None);
    Ok(())
  }
}

pub(super) fn open_client_pipe_ctl(
  reader: StdTcpStream,
  writer: StdTcpStream,
) -> aok::Result<BridgedCtl> {
  let (in_tx, in_rx) = mpsc::bounded_block_async::<StdResult<ControlMsg, CtlError>>(64);
  thread::spawn(move || {
    let mut rd = reader;
    let mut pre = [0u8; 7];
    if let Err(err) = rd.read_exact(&mut pre) {
      let _ = in_tx.send(Err(CtlError::Io(err)));
      return;
    }
    if pre != CTL_PRELUDE {
      let _ = in_tx.send(Err(CtlError::Io(IoError::new(
        ErrorKind::InvalidData,
        "invalid client pipe prelude",
      ))));
      return;
    }
    loop {
      let mut len_buf = [0u8; 4];
      if let Err(err) = rd.read_exact(&mut len_buf) {
        let mapped = if err.kind() == ErrorKind::UnexpectedEof {
          CtlError::Closed
        } else {
          CtlError::Io(err)
        };
        let _ = in_tx.send(Err(mapped));
        break;
      }
      let len = usize::try_from(u32::from_be_bytes(len_buf)).unwrap_or(0);
      let mut body = vec![0u8; len];
      if let Err(err) = rd.read_exact(&mut body) {
        let _ = in_tx.send(Err(CtlError::Io(err)));
        break;
      }
      let mut r = Reader::new(&body);
      match ControlMsg::decode(&mut r) {
        Ok(msg) => {
          if in_tx.send(Ok(msg)).is_err() {
            break;
          }
        }
        Err(err) => {
          let _ = in_tx.send(Err(CtlError::Codec(err)));
          break;
        }
      }
    }
  });

  let (out_tx, out_rx) = mpsc::bounded_async_block::<Option<ControlMsg>>(64);
  thread::spawn(move || {
    let mut wr = writer;
    let mut scratch = vec![0u8; 4096];
    while let Ok(Some(msg)) = out_rx.recv() {
      let mut w = Writer::new(&mut scratch);
      if msg.encode(&mut w).is_err() {
        break;
      }
      let len = w.position();
      let len_be = u32::try_from(len).unwrap_or(0).to_be_bytes();
      if wr.write_all(&len_be).is_err()
        || wr.write_all(&scratch[..len]).is_err()
        || wr.flush().is_err()
      {
        break;
      }
    }
    let _ = wr.shutdown(Shutdown::Write);
  });

  Ok(BridgedCtl {
    remote: PeerEndpoint::ssh(b"srv"),
    rx: Mutex::new(in_rx),
    tx: out_tx,
  })
}
