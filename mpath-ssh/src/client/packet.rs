use std::{cell::RefCell, rc::Rc};

use super::{
  SSH_MSG_DEBUG, SSH_MSG_DISCONNECT, SSH_MSG_EXT_INFO, SSH_MSG_GLOBAL_REQUEST, SSH_MSG_IGNORE,
  SSH_MSG_REQUEST_FAILURE,
};
use crate::{
  Error, Result,
  kex::{SSH_MSG_KEXINIT, build_kex_init, perform_rekey},
  transport::{RekeyFailGuard, RekeyState, SshRx, SshRxLock, SshTxLock},
  wire::SshReader,
};

/// Sends a queued client `KEXINIT` and drives any in-flight rekey before an application send.
pub(crate) async fn maybe_rekey_before_send(
  rx: &SshRxLock,
  tx: &SshTxLock,
  rekey: &Rc<RefCell<RekeyState>>,
) -> Result<()> {
  {
    let st = rekey.borrow();
    if st.failed {
      return Err(Error::Closed);
    }
    if !st.in_progress && !st.needs_rekey() {
      return Ok(());
    }
  }

  if !rekey.borrow().in_progress {
    if let Ok(mut rx_guard) = rx.try_lock() {
      let mut tx_guard = tx.lock().await;
      let run = {
        let st = rekey.borrow();
        if st.failed {
          return Err(Error::Closed);
        }
        !st.in_progress && st.needs_rekey()
      };
      if run {
        return perform_rekey(&mut rx_guard, &mut tx_guard, None).await;
      }
    } else {
      let mut tx_guard = tx.lock().await;
      let send_kex = {
        let mut st = rekey.borrow_mut();
        if st.failed {
          return Err(Error::Closed);
        }
        if !st.in_progress && st.needs_rekey() {
          let client_kex = build_kex_init()?;
          st.pending_client_kex = Some(client_kex.clone());
          st.in_progress = true;
          Some(client_kex)
        } else {
          None
        }
      };
      if let Some(pkt) = send_kex {
        let mut guard = RekeyFailGuard::new(Rc::clone(rekey));
        tx_guard.send_packet(&pkt).await?;
        guard.disarm();
      }
    }
  }

  while rekey.borrow().in_progress {
    if rekey.borrow().failed {
      return Err(Error::Closed);
    }
    if let Ok(mut rx_guard) = rx.try_lock() {
      let mut tx_guard = tx.lock().await;
      if rekey.borrow().in_progress {
        perform_rekey(&mut rx_guard, &mut tx_guard, None).await?;
      }
      break;
    }
    let notify = Rc::clone(&rekey.borrow().done_notify);
    notify.notified().await;
  }

  if rekey.borrow().failed {
    return Err(Error::Closed);
  }
  Ok(())
}

struct RxRekeyWake(Option<Rc<RefCell<RekeyState>>>);

impl Drop for RxRekeyWake {
  fn drop(&mut self) {
    if let Some(rekey) = &self.0
      && let Ok(st) = rekey.try_borrow()
      && st.in_progress
    {
      st.done_notify.notify_waiter_li();
    }
  }
}

pub(crate) async fn recv_non_conn_packet(rx: &SshRxLock, tx: &SshTxLock) -> Result<Vec<u8>> {
  // Declared before `rx_guard` so cancellation drops the mutex guard before waking waiters.
  let mut wake = RxRekeyWake(None);
  let mut rx_guard = rx.lock().await;
  wake.0 = Some(Rc::clone(&rx_guard.rekey));
  recv_non_conn_packet_locked(&mut rx_guard, tx).await
}

pub(crate) async fn recv_non_conn_packet_locked(
  rx_guard: &mut SshRx,
  tx: &SshTxLock,
) -> Result<Vec<u8>> {
  loop {
    let start_rekey = {
      let st = rx_guard.rekey.borrow();
      if st.failed {
        return Err(Error::Closed);
      }
      !st.in_progress && rx_guard.pending_rx.is_empty() && st.needs_rekey()
    };
    if start_rekey {
      let mut tx_guard = tx.lock().await;
      perform_rekey(rx_guard, &mut tx_guard, None).await?;
      continue;
    }

    let in_rekey = rx_guard.rekey.borrow().in_progress;
    let pkt = if in_rekey {
      rx_guard.recv_packet_raw().await?
    } else {
      rx_guard.recv_packet().await?
    };

    if pkt.first().copied() == Some(SSH_MSG_KEXINIT) {
      let mut tx_guard = tx.lock().await;
      perform_rekey(rx_guard, &mut tx_guard, Some(pkt)).await?;
      continue;
    }

    if in_rekey {
      match pkt.first().copied() {
        Some(SSH_MSG_DISCONNECT) => return Err(Error::Closed),
        Some(SSH_MSG_IGNORE | SSH_MSG_DEBUG | SSH_MSG_EXT_INFO) => continue,
        Some(_) => {
          rx_guard.push_pending_rx(pkt)?;
          continue;
        }
        None => return Err(Error::Protocol("empty ssh payload".into())),
      }
    }

    if let Some(pkt) = handle_global_ssh_pkt(pkt, tx).await? {
      return Ok(pkt);
    }
  }
}

async fn handle_global_ssh_pkt(pkt: Vec<u8>, tx: &SshTxLock) -> Result<Option<Vec<u8>>> {
  if pkt.is_empty() {
    return Err(Error::Protocol("empty ssh payload".into()));
  }
  match pkt[0] {
    SSH_MSG_IGNORE | SSH_MSG_DEBUG | SSH_MSG_EXT_INFO => Ok(None),
    SSH_MSG_DISCONNECT => Err(Error::Closed),
    SSH_MSG_GLOBAL_REQUEST => {
      let mut r = SshReader::new(&pkt[1..]);
      let _name = r.str().unwrap_or("");
      let want_reply = r.bool().unwrap_or(false);
      if want_reply {
        let mut tx_guard = tx.lock().await;
        tx_guard.send_packet(&[SSH_MSG_REQUEST_FAILURE]).await?;
      }
      Ok(None)
    }
    _ => Ok(Some(pkt)),
  }
}
