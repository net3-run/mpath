use std::{
  io::{self, Read, Write},
  net::{TcpListener as StdTcpListener, TcpStream as StdTcpStream},
  sync::mpsc::{self, Receiver, Sender},
  thread,
  time::{Duration, Instant},
};

use aok::{OK, Void};
use hio::{Runtime, time::timeout};
use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint};
use mpath_ssh::StdioControlChannel;

/// Writer that parks inside its first frame `write` until released, and flips
/// `closed` when the writer thread drops it.
struct GateWriter {
  seen_prelude: bool,
  gate_open: bool,
  entered_tx: Sender<()>,
  gate_rx: Receiver<()>,
  closed_tx: Sender<()>,
}

impl Write for GateWriter {
  fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
    // Write 0 is the `MPCTL1\n` prelude emitted by the constructor; frame
    // writes start at 1 and park here until the test releases the gate.
    if self.seen_prelude {
      if !self.gate_open {
        let _ = self.entered_tx.send(());
        // A closed gate channel also opens the gate so a panicking test
        // cannot wedge this thread forever.
        self.gate_open = true;
        let _ = self.gate_rx.recv();
      }
    } else {
      self.seen_prelude = true;
    }
    Ok(buf.len())
  }

  fn flush(&mut self) -> io::Result<()> {
    Ok(())
  }
}

impl Drop for GateWriter {
  fn drop(&mut self) {
    let _ = self.closed_tx.send(());
  }
}

/// `close` must return without joining a writer parked in `write_all`; the
/// detached thread can only exit after the blocked write finally returns.
#[test]
fn stdio_pipe_close_does_not_join_stuck_writer() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (gate_tx, gate_rx) = mpsc::channel();
    let (closed_tx, closed_rx) = mpsc::channel();
    let writer = GateWriter {
      seen_prelude: false,
      gate_open: false,
      entered_tx,
      gate_rx,
      closed_tx,
    };
    let ctl = StdioControlChannel::from_pipes(PeerEndpoint::ssh(b"close"), io::empty(), writer)?;
    for req_id in 0..64u32 {
      ctl
        .send(&ControlMsg::new(0x0101, req_id, b"payload".to_vec()))
        .await?;
    }
    entered_rx
      .recv_timeout(Duration::from_secs(2))
      .expect("writer never entered write_all");

    let started = Instant::now();
    let res = timeout(Duration::from_secs(1), ctl.close()).await;
    let waited = started.elapsed();
    let _ = gate_tx.send(());
    res.expect("close must not wait for a writer stuck in write_all")?;
    assert!(
      waited < Duration::from_millis(500),
      "close must be non-blocking (took {waited:?})"
    );
    closed_rx
      .recv_timeout(Duration::from_secs(2))
      .expect("writer thread must exit after the blocked write returns");
    drop(ctl);
    OK
  })
}

/// `drop` must never join the writer thread: with a full queue and a writer
/// parked inside `write_all`, the old `try_send(None)` + `join` path hung.
#[test]
fn stdio_pipe_drop_cancels_stuck_writer() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (gate_tx, gate_rx) = mpsc::channel();
    let (closed_tx, closed_rx) = mpsc::channel();
    let writer = GateWriter {
      seen_prelude: false,
      gate_open: false,
      entered_tx,
      gate_rx,
      closed_tx,
    };
    let ctl = StdioControlChannel::from_pipes(PeerEndpoint::ssh(b"drop"), io::empty(), writer)?;

    // Fill the bounded queue; the writer thread pulls the first frame and parks.
    for req_id in 0..64u32 {
      ctl
        .send(&ControlMsg::new(0x0101, req_id, b"payload".to_vec()))
        .await?;
    }
    entered_rx
      .recv_timeout(Duration::from_secs(2))
      .expect("writer never entered write_all");

    // Watchdog: if `drop` regresses to joining the parked writer, release the
    // gate on timeout so `drop` returns and the assertion below fails instead
    // of hanging the test process.
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let gate_tx_watchdog = gate_tx.clone();
    let watchdog = thread::spawn(move || {
      if done_rx.recv_timeout(Duration::from_secs(2)).is_err() {
        let _ = gate_tx_watchdog.send(());
      }
    });
    let started = Instant::now();
    drop(ctl);
    let elapsed = started.elapsed();
    let _ = done_tx.send(());
    let _ = gate_tx.send(());
    watchdog.join().unwrap();
    assert!(
      elapsed < Duration::from_millis(500),
      "drop must not join a writer stuck in write_all (took {elapsed:?})"
    );
    closed_rx
      .recv_timeout(Duration::from_secs(2))
      .expect("writer thread must exit after the blocked write returns");
    OK
  })
}

#[test]
fn stdio_over_tcp_pipes() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let std_listener = StdTcpListener::bind("127.0.0.1:0")?;
    let p_addr = std_listener.local_addr()?;
    let cli_sock = StdTcpStream::connect(p_addr)?;
    let (mut srv_sock, _) = std_listener.accept()?;
    let mut prelude = [0u8; 7];
    let rd_sock = cli_sock.try_clone()?;
    let wr_sock = cli_sock;
    let stdio_ctl = StdioControlChannel::from_pipes(PeerEndpoint::ssh(b"pipe"), rd_sock, wr_sock)?;
    srv_sock.read_exact(&mut prelude)?;
    assert_eq!(&prelude, mpath_ssh::CTL_PRELUDE);
    let msg = ControlMsg::new(0x0101, 42, b"stdio".to_vec());
    stdio_ctl.send(&msg).await?;
    let mut lb = [0u8; 4];
    srv_sock.read_exact(&mut lb)?;
    let flen = u32::from_be_bytes(lb) as usize;
    let mut fbody = vec![0u8; flen];
    srv_sock.read_exact(&mut fbody)?;
    srv_sock.write_all(&lb)?;
    srv_sock.write_all(&fbody)?;
    let got = stdio_ctl.recv().await?;
    assert_eq!(got, msg);
    OK
  })
}
