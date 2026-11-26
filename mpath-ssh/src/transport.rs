use std::{
  cell::RefCell,
  collections::VecDeque,
  future::poll_fn,
  net::IpAddr,
  ops::{Deref, DerefMut},
  rc::Rc,
  str,
  task::{Poll, Waker},
};

use compio::{
  BufResult,
  io::{AsyncRead, AsyncWriteExt},
  net::TcpStream,
};

use crate::{Error, Result, cipher::CipherState};

pub(crate) const CLIENT_VERSION: &str = "SSH-2.0-mpath_0.1";

const MAX_BANNER_LINES: usize = 64;
const MAX_LINE_LEN: usize = 255;

/// Single-threaded cooperative async mutex for splitting read/write halves cleanly on `compio`.
pub(crate) struct LocalLock<T> {
  inner: Rc<RefCell<LockInner<T>>>,
}

struct LockInner<T> {
  val: Option<T>,
  waiter_li: VecDeque<Waker>,
}

impl<T> Clone for LocalLock<T> {
  fn clone(&self) -> Self {
    Self {
      inner: Rc::clone(&self.inner),
    }
  }
}

impl<T> LocalLock<T> {
  pub(crate) fn new(val: T) -> Self {
    Self {
      inner: Rc::new(RefCell::new(LockInner {
        val: Some(val),
        waiter_li: VecDeque::new(),
      })),
    }
  }

  pub(crate) fn is_locked(&self) -> bool {
    self.inner.borrow().val.is_none()
  }

  pub(crate) fn try_lock(&self) -> Option<LocalGuard<T>> {
    let val = self.inner.borrow_mut().val.take()?;
    Some(LocalGuard {
      inner: Rc::clone(&self.inner),
      val: Some(val),
    })
  }

  pub(crate) async fn lock(&self) -> LocalGuard<T> {
    let val = poll_fn(|cx| {
      let mut inner = self.inner.borrow_mut();
      if let Some(val) = inner.val.take() {
        return Poll::Ready(val);
      }
      let w = cx.waker();
      if !inner.waiter_li.iter().any(|old| old.will_wake(w)) {
        inner.waiter_li.push_back(w.clone());
      }
      Poll::Pending
    })
    .await;
    LocalGuard {
      inner: Rc::clone(&self.inner),
      val: Some(val),
    }
  }
}

pub(crate) struct LocalGuard<T> {
  inner: Rc<RefCell<LockInner<T>>>,
  val: Option<T>,
}

impl<T> Deref for LocalGuard<T> {
  type Target = T;
  fn deref(&self) -> &Self::Target {
    self.val.as_ref().unwrap_or_else(|| unreachable!())
  }
}

impl<T> DerefMut for LocalGuard<T> {
  fn deref_mut(&mut self) -> &mut Self::Target {
    self.val.as_mut().unwrap_or_else(|| unreachable!())
  }
}

impl<T> Drop for LocalGuard<T> {
  fn drop(&mut self) {
    if let Some(val) = self.val.take() {
      let waiter_li: Vec<Waker> = {
        let mut inner = self.inner.borrow_mut();
        inner.val = Some(val);
        inner.waiter_li.drain(..).collect()
      };
      for w in waiter_li {
        w.wake();
      }
    }
  }
}

/// Receive half owning TCP stream, byte stash, decryption cipher, and rx sequence counter.
pub(crate) struct SshRx {
  rd: TcpStream,
  stash: Vec<u8>,
  stash_off: usize,
  rx_buf: Option<Vec<u8>>,
  pub(crate) cipher: CipherState,
  pub(crate) seq: u32,
}

impl SshRx {
  pub(crate) fn new(rd: TcpStream) -> Self {
    Self {
      rd,
      stash: Vec::with_capacity(8192),
      stash_off: 0,
      rx_buf: Some(Vec::with_capacity(4096)),
      cipher: CipherState::None,
      seq: 0,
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
    let mut chunk = self
      .rx_buf
      .take()
      .unwrap_or_else(|| Vec::with_capacity(4096));
    chunk.clear();
    let BufResult(res, chunk) = self.rd.read(chunk).await;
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

  /// Reads and authenticates one SSH packet payload.
  pub(crate) async fn recv_packet(&mut self) -> Result<Vec<u8>> {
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
    self.seq = self
      .seq
      .checked_add(1)
      .ok_or_else(|| Error::Protocol("ssh rx sequence overflow (rekey required)".into()))?;
    Ok(payload)
  }
}

/// Transmit half owning TCP write stream, encryption cipher, and tx sequence counter.
pub(crate) struct SshTx {
  wr: TcpStream,
  pub(crate) cipher: CipherState,
  pub(crate) seq: u32,
}

impl SshTx {
  pub(crate) fn new(wr: TcpStream) -> Self {
    Self {
      wr,
      cipher: CipherState::None,
      seq: 0,
    }
  }

  /// Writes an owned buffer without an extra copy into the compio write path.
  pub(crate) async fn write_raw_owned(&mut self, data: Vec<u8>) -> Result<()> {
    let BufResult(res, _) = self.wr.write_all(data).await;
    res?;
    Ok(())
  }

  pub(crate) async fn write_raw(&mut self, data: &[u8]) -> Result<()> {
    self.write_raw_owned(data.to_vec()).await
  }

  pub(crate) async fn send_packet(&mut self, payload: &[u8]) -> Result<()> {
    let wire = self.cipher.seal_packet(self.seq, payload)?;
    self.seq = self
      .seq
      .checked_add(1)
      .ok_or_else(|| Error::Protocol("ssh tx sequence overflow (rekey required)".into()))?;
    self.write_raw_owned(wire).await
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
  pub(crate) fn new(stream: TcpStream) -> Result<Self> {
    let _ = stream.set_nodelay(true);
    let remote_ip = stream.peer_addr()?.ip();
    let (rd, wr) = stream.into_split();
    Ok(Self {
      rx: SshRx::new(rd),
      tx: SshTx::new(wr),
      remote_ip,
      session_id: Vec::new(),
    })
  }

  pub(crate) async fn send_packet(&mut self, payload: &[u8]) -> Result<()> {
    self.tx.send_packet(payload).await
  }

  /// Reads one raw KEX-phase packet, rejecting pre-NEWKEYS `IGNORE`/`DEBUG`/`EXT_INFO`
  /// to satisfy `kex-strict-c-v00@openssh.com` (Terrapin mitigation).
  pub(crate) async fn recv_kex_packet(&mut self) -> Result<Vec<u8>> {
    let pkt = self.rx.recv_packet().await?;
    if pkt.is_empty() {
      return Err(Error::Protocol("empty ssh payload".into()));
    }
    match pkt[0] {
      1 => Err(Error::Protocol("peer disconnected".into())),
      2 | 4 | 7 => Err(Error::Protocol(format!(
        "unexpected pre-NEWKEYS packet type {} (strict kex violation)",
        pkt[0]
      ))),
      _ => Ok(pkt),
    }
  }

  /// Reads the next non-diagnostic SSH transport packet, silently skipping
  /// `IGNORE (2)` and `DEBUG (4)` notifications.
  pub(crate) async fn recv_packet(&mut self) -> Result<Vec<u8>> {
    loop {
      let pkt = self.rx.recv_packet().await?;
      if pkt.is_empty() {
        return Err(Error::Protocol("empty ssh payload".into()));
      }
      match pkt[0] {
        2 | 4 | 7 => continue,
        1 => {
          return Err(Error::Protocol("peer disconnected".into()));
        }
        _ => return Ok(pkt),
      }
    }
  }

  pub(crate) fn split(self) -> (LocalLock<SshRx>, LocalLock<SshTx>, IpAddr, Vec<u8>) {
    (
      LocalLock::new(self.rx),
      LocalLock::new(self.tx),
      self.remote_ip,
      self.session_id,
    )
  }
}
