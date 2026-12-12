use std::time::Duration;

use hio::{
  JoinHandle,
  buf::WriteRentExt,
  chan::{AsyncRx, MAsyncTx, OneshotTx, mpsc, oneshot},
  spawn_local,
  tcp::{OwnedReadHalf, OwnedWriteHalf, TcpStream},
  time::timeout,
};

use crate::{Error, Result, client::SshExecChannel};

const DIRECT_PIPE_CAP: usize = 32;
const DIRECT_CLOSE_GRACE: Duration = Duration::from_millis(200);

/// Channel-decoupled read half for an SSHv2 session layered inside `"direct-tcpip"` without
/// recursive async futures or a local loopback socket bridge.
pub(crate) struct DirectPipeRead {
  rx: AsyncRx<mpsc::Ring<Result<Vec<u8>>>>,
  task: Option<JoinHandle<()>>,
}

impl DirectPipeRead {
  pub(super) async fn recv(&mut self) -> Result<Vec<u8>> {
    self.rx.recv().await.map_err(|_| Error::Closed)?
  }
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

impl SshByteWrite {
  pub(super) async fn write_owned(&mut self, data: Vec<u8>) -> Result<()> {
    match self {
      Self::Tcp(wr) => {
        let (res, _) = wr.write_all(data).await;
        res?;
        Ok(())
      }
      Self::Direct(pipe) => {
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
}

/// Unsplit byte stream accepted by [`super::SshTransport`].
pub(crate) enum SshByteStream {
  Tcp(TcpStream),
  Direct(SshExecChannel),
}

impl SshByteStream {
  pub(super) fn into_split(self) -> (SshByteRead, SshByteWrite) {
    match self {
      Self::Tcp(stream) => {
        let _ = stream.set_nodelay(true);
        let (rd, wr) = stream.into_split();
        (SshByteRead::Tcp(rd), SshByteWrite::Tcp(wr))
      }
      Self::Direct(chan) => {
        let (mut chan_rd, mut chan_wr) = chan.split();
        let (in_tx, in_rx) = mpsc::bounded_async::<Result<Vec<u8>>>(DIRECT_PIPE_CAP);
        let (out_tx, mut out_rx) =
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
