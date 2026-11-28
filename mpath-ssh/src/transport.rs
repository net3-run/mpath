use std::{cell::RefCell, collections::VecDeque, net::IpAddr, rc::Rc, str, time::Duration};

use qio::{
  JoinHandle,
  buf::{AsyncReadRent, WriteRentExt},
  chan::{AsyncRx, MAsyncTx, OneshotTx, mpsc, oneshot},
  spawn_local,
  sync::{Mutex, Notify},
  tcp::{OwnedReadHalf, OwnedWriteHalf, TcpStream},
  time::timeout,
};
use ssh_key::PublicKey;

use crate::{Error, Result, auth::DEFAULT_REKEY_PKT, cipher::CipherState, client::SshExecChannel};

pub(crate) const CLIENT_VERSION: &str = "SSH-2.0-mpath_0.1";

const MAX_BANNER_LINES: usize = 64;
const MAX_LINE_LEN: usize = 255;
const DIRECT_PIPE_CAP: usize = 32;
const DIRECT_CLOSE_GRACE: Duration = Duration::from_millis(200);

/// Channel-decoupled read half for an SSHv2 session layered inside `"direct-tcpip"` without
/// recursive async futures or a local loopback socket bridge.
pub(crate) struct DirectPipeRead {
  rx: AsyncRx<mpsc::Ring<Result<Vec<u8>>>>,
  task: Option<JoinHandle<()>>,
}

impl Drop for DirectPipeRead {
  fn drop(&mut self) {
    if let Some(task) = self.task.take() {
      task.abort();
    }
  }
}

type DirectTxItem = (Vec<u8>, OneshotTx<Result<()>>);
type DirectTxQueue = MAsyncTx<mpsc::Ring<DirectTxItem>>;

/// Channel-decoupled write half for an SSHv2 session layered inside `"direct-tcpip"`.
pub(crate) struct DirectPipeWrite {
  tx: DirectTxQueue,
  task: Option<JoinHandle<()>>,
}

impl Drop for DirectPipeWrite {
  fn drop(&mut self) {
    // The writer task owns the last reference to the jump transport. Abort it
    // when the nested session is dropped: waiting for the graceful channel
    // close keeps a detached task (and the proxy connection) alive, because
    // the task's sender is only released during unwinding.
    if let Some(task) = self.task.take() {
      task.abort();
    }
  }
}

/// Underlying readable byte stream for an SSHv2 transport.
pub(crate) enum SshByteRead {
  Tcp(OwnedReadHalf),
  Direct(DirectPipeRead),
}

/// Underlying writable byte stream for an SSHv2 transport.
pub(crate) enum SshByteWrite {
  Tcp(OwnedWriteHalf),
  Direct(DirectPipeWrite),
}

/// Unsplit byte stream accepted by [`SshTransport`].
pub(crate) enum SshByteStream {
  Tcp(TcpStream),
  Direct(SshExecChannel),
}

impl SshByteStream {
  fn into_split(self) -> (SshByteRead, SshByteWrite) {
    match self {
      Self::Tcp(stream) => {
        let _ = stream.set_nodelay(true);
        let (rd, wr) = stream.into_split();
        (SshByteRead::Tcp(rd), SshByteWrite::Tcp(wr))
      }
      Self::Direct(chan) => {
        let (mut chan_rd, mut chan_wr) = chan.split();
        let (in_tx, in_rx) = mpsc::bounded_async::<Result<Vec<u8>>>(DIRECT_PIPE_CAP);
        let (out_tx, out_rx) =
          mpsc::bounded_async::<(Vec<u8>, OneshotTx<Result<()>>)>(DIRECT_PIPE_CAP);

        let rx_task = spawn_local(async move {
          loop {
            match chan_rd.read_stdout_chunk().await {
              Ok(Some(chunk)) => {
                if in_tx.send(Ok(chunk)).await.is_err() {
                  break;
                }
              }
              Ok(None) => break,
              Err(err) => {
                let _ = in_tx.send(Err(err)).await;
                break;
              }
            }
          }
        });

        let tx_task = spawn_local(async move {
          while let Ok((chunk, ack)) = out_rx.recv().await {
            let res = chan_wr.write_stdin(&chunk).await;
            let stop = res.is_err();
            let _ = ack.send(res);
            if stop {
              break;
            }
          }
          let _ = timeout(DIRECT_CLOSE_GRACE, async {
            let _ = chan_wr.send_eof().await;
            let _ = chan_wr.close().await;
          })
          .await;
        });

        (
          SshByteRead::Direct(DirectPipeRead {
            rx: in_rx,
            task: Some(rx_task),
          }),
          SshByteWrite::Direct(DirectPipeWrite {
            tx: out_tx,
            task: Some(tx_task),
          }),
        )
      }
    }
  }
}

/// Shared session state governing RFC 4253 key re-exchange thresholds and synchronization.
pub(crate) struct RekeyState {
  pub(crate) server_banner: String,
  pub(crate) session_id: Vec<u8>,
  pub(crate) host_key: Option<PublicKey>,
  pub(crate) byte_limit: u64,
  pub(crate) pkt_limit: u32,
  pub(crate) io_timeout: Duration,
  pub(crate) tx_byte: u64,
  pub(crate) tx_pkt: u32,
  pub(crate) rx_byte: u64,
  pub(crate) rx_pkt: u32,
  pub(crate) rekey_cnt: u32,
  pub(crate) in_progress: bool,
  pub(crate) failed: bool,
  pub(crate) pending_client_kex: Option<Vec<u8>>,
  pub(crate) done_notify: Rc<Notify>,
}

impl RekeyState {
  fn new(byte_limit: u64, io_timeout: Duration) -> Self {
    Self {
      server_banner: String::new(),
      session_id: Vec::new(),
      host_key: None,
      byte_limit: byte_limit.max(1),
      pkt_limit: DEFAULT_REKEY_PKT,
      io_timeout,
      tx_byte: 0,
      tx_pkt: 0,
      rx_byte: 0,
      rx_pkt: 0,
      rekey_cnt: 0,
      in_progress: false,
      failed: false,
      pending_client_kex: None,
      done_notify: Rc::new(Notify::new()),
    }
  }

  #[must_use]
  pub(crate) fn needs_rekey(&self) -> bool {
    self.tx_byte >= self.byte_limit
      || self.tx_pkt >= self.pkt_limit
      || self.rx_byte >= self.byte_limit
      || self.rx_pkt >= self.pkt_limit
  }

  pub(crate) fn reset_traffic_cnt(&mut self) {
    self.tx_byte = 0;
    self.tx_pkt = 0;
    self.rx_byte = 0;
    self.rx_pkt = 0;
  }

  pub(crate) fn finish_rekey(&mut self) {
    self.reset_traffic_cnt();
    self.rekey_cnt = self.rekey_cnt.saturating_add(1);
    self.in_progress = false;
    self.pending_client_kex = None;
    self.done_notify.notify_waiter_li();
  }
}

/// Receive half owning the byte read stream, stash, decryption cipher, sequence, and buffered packets.
pub(crate) struct SshRx {
  rd: SshByteRead,
  stash: Vec<u8>,
  stash_off: usize,
  rx_buf: Option<Vec<u8>>,
  pub(crate) cipher: CipherState,
  pub(crate) seq: u32,
  pub(crate) pending_rx: VecDeque<Vec<u8>>,
  pub(crate) rekey: Rc<RefCell<RekeyState>>,
}

impl SshRx {
  fn new(rd: SshByteRead, rekey: Rc<RefCell<RekeyState>>) -> Self {
    Self {
      rd,
      stash: Vec::with_capacity(8192),
      stash_off: 0,
      rx_buf: Some(Vec::with_capacity(4096)),
      cipher: CipherState::none(),
      seq: 0,
      pending_rx: VecDeque::new(),
      rekey,
    }
  }

  async fn read_more(&mut self) -> Result<()> {
    if self.stash_off == self.stash.len() {
      self.stash.clear();
      self.stash_off = 0;
    } else if self.stash_off > 4096 {
      self.stash.drain(..self.stash_off);
      self.stash_off = 0;
    }
    match &mut self.rd {
      SshByteRead::Tcp(rd) => {
        let mut chunk = self
          .rx_buf
          .take()
          .unwrap_or_else(|| Vec::with_capacity(4096));
        chunk.clear();
        let (res, chunk) = rd.read(chunk).await;
        let n = match res {
          Ok(n) => n,
          Err(err) => {
            self.rx_buf = Some(chunk);
            return Err(err.into());
          }
        };
        if n == 0 {
          self.rx_buf = Some(chunk);
          return Err(Error::Closed);
        }
        self.stash.extend_from_slice(&chunk[..n]);
        self.rx_buf = Some(chunk);
      }
      SshByteRead::Direct(pipe) => {
        let chunk = pipe.rx.recv().await.map_err(|_| Error::Closed)??;
        if chunk.is_empty() {
          return Err(Error::Closed);
        }
        if self.stash.is_empty() {
          self.stash = chunk;
          self.stash_off = 0;
        } else {
          self.stash.extend_from_slice(&chunk);
        }
      }
    }
    Ok(())
  }

  async fn ensure_buffered(&mut self, len: usize) -> Result<()> {
    while self.stash.len() - self.stash_off < len {
      self.read_more().await?;
    }
    Ok(())
  }

  async fn read_line_bytes(&mut self) -> Result<Vec<u8>> {
    loop {
      if let Some(pos) = self.stash[self.stash_off..]
        .iter()
        .position(|&b| b == b'\n')
      {
        let end = self.stash_off + pos + 1;
        let line = self.stash[self.stash_off..end].to_vec();
        self.stash_off = end;
        return Ok(line);
      }
      if self.stash.len() - self.stash_off > MAX_LINE_LEN {
        return Err(Error::Protocol("ssh banner line exceeds 255 bytes".into()));
      }
      self.read_more().await?;
    }
  }

  /// Reads the peer's `SSH-2.0-...` identification string per RFC 4253 §4.2.
  pub(crate) async fn read_banner(&mut self) -> Result<String> {
    for _ in 0..MAX_BANNER_LINES {
      let line = self.read_line_bytes().await?;
      let trimmed = line
        .strip_suffix(b"\r\n")
        .or_else(|| line.strip_suffix(b"\n"))
        .unwrap_or(&line);
      let s = str::from_utf8(trimmed).map_err(|_| Error::Protocol("non-utf8 ssh banner".into()))?;
      if s.starts_with("SSH-2.0-") || s.starts_with("SSH-1.99-") {
        return Ok(s.to_string());
      }
      if s.starts_with("SSH-") {
        return Err(Error::Protocol(format!("unsupported ssh banner: {s}")));
      }
    }
    Err(Error::Protocol("too many pre-banner lines".into()))
  }

  /// Reads and authenticates the next packet directly from the wire, bypassing `pending_rx`.
  pub(crate) async fn recv_packet_raw(&mut self) -> Result<Vec<u8>> {
    self.ensure_buffered(4).await?;
    let off = self.stash_off;
    let hdr_arr: [u8; 4] = [
      self.stash[off],
      self.stash[off + 1],
      self.stash[off + 2],
      self.stash[off + 3],
    ];
    let body_len = self.cipher.peek_packet_len(self.seq, hdr_arr)?;
    let tag_len = self.cipher.kind().tag_len();
    let total = 4 + body_len + tag_len;
    self.ensure_buffered(total).await?;
    // Re-read `self.stash_off` because `read_more` inside `ensure_buffered` may compact `stash`.
    let start = self.stash_off;
    let payload = self
      .cipher
      .open_packet(self.seq, &mut self.stash[start..start + total])?;
    self.stash_off = start + total;
    self.seq = self.seq.wrapping_add(1);
    {
      let mut st = self.rekey.borrow_mut();
      st.rx_byte = st.rx_byte.saturating_add(total as u64);
      st.rx_pkt = st.rx_pkt.saturating_add(1);
    }
    Ok(payload)
  }

  /// Returns the next buffered in-flight packet if present, otherwise reads from wire.
  pub(crate) async fn recv_packet(&mut self) -> Result<Vec<u8>> {
    if let Some(pkt) = self.pending_rx.pop_front() {
      return Ok(pkt);
    }
    self.recv_packet_raw().await
  }
}

/// Transmit half owning the write stream, encryption cipher, sequence, and rekey counters.
pub(crate) struct SshTx {
  wr: SshByteWrite,
  pub(crate) cipher: CipherState,
  pub(crate) seq: u32,
  pub(crate) rekey: Rc<RefCell<RekeyState>>,
}

impl SshTx {
  fn new(wr: SshByteWrite, rekey: Rc<RefCell<RekeyState>>) -> Self {
    Self {
      wr,
      cipher: CipherState::none(),
      seq: 0,
      rekey,
    }
  }

  /// Writes an owned buffer without an extra copy into the qio or direct-tcpip write path.
  pub(crate) async fn write_raw_owned(&mut self, data: Vec<u8>) -> Result<()> {
    match &mut self.wr {
      SshByteWrite::Tcp(wr) => {
        let (res, _) = wr.write_all(data).await;
        res?;
        Ok(())
      }
      SshByteWrite::Direct(pipe) => {
        let (ack_tx, ack_rx) = oneshot::channel();
        pipe
          .tx
          .send((data, ack_tx))
          .await
          .map_err(|_| Error::Closed)?;
        ack_rx.await.map_err(|_| Error::Closed)?
      }
    }
  }

  pub(crate) async fn write_raw(&mut self, data: &[u8]) -> Result<()> {
    self.write_raw_owned(data.to_vec()).await
  }

  pub(crate) async fn send_packet(&mut self, payload: &[u8]) -> Result<()> {
    let wire = self.cipher.seal_packet(self.seq, payload)?;
    let wire_len = wire.len() as u64;
    self.seq = self.seq.wrapping_add(1);
    self.write_raw_owned(wire).await?;
    let mut st = self.rekey.borrow_mut();
    st.tx_byte = st.tx_byte.saturating_add(wire_len);
    st.tx_pkt = st.tx_pkt.saturating_add(1);
    Ok(())
  }
}

/// Shared receive-half lock cloned by the client and every open channel.
pub(crate) type SshRxLock = Rc<Mutex<SshRx>>;

/// Shared transmit-half lock cloned by the client and every open channel.
pub(crate) type SshTxLock = Rc<Mutex<SshTx>>;

impl SshRx {
  /// Wraps the receive half in the single-core async lock shared by channel clones.
  pub(crate) fn into_lock(self) -> SshRxLock {
    Rc::new(Mutex::new(self))
  }
}

impl SshTx {
  /// Wraps the transmit half in the single-core async lock shared by channel clones.
  pub(crate) fn into_lock(self) -> SshTxLock {
    Rc::new(Mutex::new(self))
  }
}

/// Connected SSHv2 transport session prior to splitting into channel halves.
pub(crate) struct SshTransport {
  pub(crate) rx: SshRx,
  pub(crate) tx: SshTx,
  pub(crate) remote_ip: IpAddr,
  pub(crate) session_id: Vec<u8>,
}

impl SshTransport {
  pub(crate) fn new(
    stream: TcpStream,
    rekey_byte_limit: u64,
    io_timeout: Duration,
  ) -> Result<Self> {
    let remote_ip = stream.peer_addr()?.ip();
    Ok(Self::from_stream(
      SshByteStream::Tcp(stream),
      remote_ip,
      rekey_byte_limit,
      io_timeout,
    ))
  }

  pub(crate) fn from_stream(
    stream: SshByteStream,
    remote_ip: IpAddr,
    rekey_byte_limit: u64,
    io_timeout: Duration,
  ) -> Self {
    let (rd, wr) = stream.into_split();
    let rekey = Rc::new(RefCell::new(RekeyState::new(rekey_byte_limit, io_timeout)));
    Self {
      rx: SshRx::new(rd, Rc::clone(&rekey)),
      tx: SshTx::new(wr, rekey),
      remote_ip,
      session_id: Vec::new(),
    }
  }

  pub(crate) async fn send_packet(&mut self, payload: &[u8]) -> Result<()> {
    self.tx.send_packet(payload).await
  }

  /// Reads one raw KEX-phase packet, rejecting pre-NEWKEYS `IGNORE`/`DEBUG`/`EXT_INFO`
  /// to satisfy `kex-strict-c-v00@openssh.com` (Terrapin mitigation).
  pub(crate) async fn recv_kex_packet(&mut self) -> Result<Vec<u8>> {
    recv_kex_phase_packet(&mut self.rx, true).await
  }

  /// Reads the next non-diagnostic SSH transport packet, silently skipping
  /// `IGNORE (2)`, `DEBUG (4)`, and `EXT_INFO (7)` notifications.
  pub(crate) async fn recv_packet(&mut self) -> Result<Vec<u8>> {
    loop {
      let pkt = self.rx.recv_packet().await?;
      if pkt.is_empty() {
        return Err(Error::Protocol("empty ssh payload".into()));
      }
      match pkt[0] {
        2 | 4 | 7 => continue,
        1 => return Err(Error::Protocol("peer disconnected".into())),
        _ => return Ok(pkt),
      }
    }
  }

  pub(crate) fn split(self) -> (SshRxLock, SshTxLock, IpAddr, Rc<RefCell<RekeyState>>) {
    let rekey = Rc::clone(&self.rx.rekey);
    (
      self.rx.into_lock(),
      self.tx.into_lock(),
      self.remote_ip,
      rekey,
    )
  }
}

/// Reads the next transport KEX packet directly from wire (`strict_kex` rejects diagnostic packets).
pub(crate) async fn recv_kex_phase_packet(rx: &mut SshRx, strict: bool) -> Result<Vec<u8>> {
  loop {
    let pkt = rx.recv_packet_raw().await?;
    if pkt.is_empty() {
      return Err(Error::Protocol("empty ssh payload".into()));
    }
    match pkt[0] {
      1 => return Err(Error::Protocol("peer disconnected".into())),
      2 | 4 | 7 if strict => {
        return Err(Error::Protocol(format!(
          "unexpected pre-NEWKEYS packet type {} (strict kex violation)",
          pkt[0]
        )));
      }
      2 | 4 | 7 => continue,
      _ => return Ok(pkt),
    }
  }
}
