use std::{net::SocketAddr, rc::Rc};

use hio::{
  buf::{AsyncReadRent, WriteRentExt},
  net::current_net_core,
  spawn_local,
  sync::Mutex,
  tcp::TcpStream,
};

use super::{
  MockSshBuf, MockSshReader, MockSshSession,
  ctl::{SSH_MSG_CHANNEL_CLOSE, SSH_MSG_CHANNEL_DATA, SSH_MSG_CHANNEL_EOF},
};
use crate::{Error, Result};

impl MockSshSession {
  /// Serves a `"direct-tcpip"` forwarding channel by dialing the requested target and pumping
  /// bytes in both directions until the client closes.
  pub async fn serve_direct_tcpip(mut self) -> Result<()> {
    let open = self.accept_channel_open().await?;
    let (host, port) = open
      .dst
      .ok_or_else(|| Error::Protocol("mock direct-tcpip missing target".into()))?;
    let ip = host
      .parse()
      .map_err(|_| Error::Protocol(format!("mock direct-tcpip target '{host}' is not an IP")))?;
    let peer = TcpStream::connect(current_net_core(), SocketAddr::new(ip, port)).await?;
    let (mut peer_rd, mut peer_wr) = peer.into_split();

    let MockSshSession {
      mut rd,
      wr,
      mut in_cipher,
      out_cipher,
      mut rx_seq,
      tx_seq,
      mut stash,
      ..
    } = self;
    let cli_chan = open.local_id;

    let wr_shared = Rc::new(Mutex::new((out_cipher, tx_seq, wr)));
    let up = Rc::clone(&wr_shared);
    let down_task = spawn_local(async move {
      let mut buf = vec![0u8; 16 * 1024];
      loop {
        let (res, next) = peer_rd.read(buf).await;
        buf = next;
        let Ok(n) = res else { break };
        if n == 0 {
          break;
        }
        let mut data = MockSshBuf::with_msg(SSH_MSG_CHANNEL_DATA);
        data.u32(cli_chan);
        data.bytes(&buf[..n]);
        let mut guard = up.lock().await;
        let (cipher, seq, writer) = &mut *guard;
        let frame = cipher.seal(*seq, data.as_slice());
        *seq = seq.wrapping_add(1);
        if writer.write_all(frame).await.0.is_err() {
          break;
        }
      }
      let mut eof = MockSshBuf::with_msg(SSH_MSG_CHANNEL_EOF);
      eof.u32(cli_chan);
      let mut guard = up.lock().await;
      let (cipher, seq, writer) = &mut *guard;
      let frame = cipher.seal(*seq, eof.as_slice());
      *seq = seq.wrapping_add(1);
      let _ = writer.write_all(frame).await;
    });

    while let Some(pkt) = in_cipher.read_pkt(&mut rd, &mut stash, rx_seq).await {
      rx_seq = rx_seq.wrapping_add(1);
      match pkt.first().copied() {
        Some(SSH_MSG_CHANNEL_DATA) => {
          let mut r = MockSshReader::new(&pkt[1..]);
          let _chan = r.u32()?;
          let payload = r.bytes()?;
          if peer_wr.write_all(payload.to_vec()).await.0.is_err() {
            break;
          }
        }
        Some(SSH_MSG_CHANNEL_EOF | SSH_MSG_CHANNEL_CLOSE) => break,
        _ => {}
      }
    }
    down_task.abort();
    Ok(())
  }
}
