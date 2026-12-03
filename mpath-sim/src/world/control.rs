use std::{
  cell::RefCell,
  collections::VecDeque,
  future::poll_fn,
  rc::Rc,
  task::{Poll, Waker},
  time::Duration,
};

use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint, Result as CtlResult};
use mpath_punch::{PunchSignal, Result as PunchResult};

use super::SimWorld;
use crate::dur_to_us;

/// Ordered control-message queue with a simulated send timestamp.
type MsgQueue = Rc<RefCell<VecDeque<(u64, ControlMsg)>>>;

/// Simulated peer control channel implementing both [`ControlChannel`] and [`PunchSignal`].
#[derive(Clone)]
pub struct SimControlPair {
  world: SimWorld,
  remote: PeerEndpoint,
  tx_q: MsgQueue,
  rx_q: MsgQueue,
  rx_waker: Rc<RefCell<Option<Waker>>>,
  peer_waker: Rc<RefCell<Option<Waker>>>,
  latency_us: u64,
}

impl SimControlPair {
  /// Creates a paired control signaling channel with symmetric propagation delay.
  #[must_use]
  pub fn new(
    world: &SimWorld,
    ep_a: PeerEndpoint,
    ep_b: PeerEndpoint,
    one_way: Duration,
  ) -> (Self, Self) {
    let a_to_b = Rc::new(RefCell::new(VecDeque::new()));
    let b_to_a = Rc::new(RefCell::new(VecDeque::new()));
    let w_a = Rc::new(RefCell::new(None));
    let w_b = Rc::new(RefCell::new(None));
    let latency_us = dur_to_us(one_way);
    (
      Self {
        world: world.clone(),
        remote: ep_b,
        tx_q: Rc::clone(&a_to_b),
        rx_q: Rc::clone(&b_to_a),
        rx_waker: Rc::clone(&w_a),
        peer_waker: Rc::clone(&w_b),
        latency_us,
      },
      Self {
        world: world.clone(),
        remote: ep_a,
        tx_q: b_to_a,
        rx_q: a_to_b,
        rx_waker: w_b,
        peer_waker: w_a,
        latency_us,
      },
    )
  }
}

impl ControlChannel for SimControlPair {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> CtlResult<()> {
    let wake_now = {
      let mut inner = self.world.inner.borrow_mut();
      let now_us = inner.clock.now_us();
      let deliver_us = now_us.saturating_add(self.latency_us);
      self.tx_q.borrow_mut().push_back((deliver_us, msg.clone()));
      if let Some(waker) = self.peer_waker.borrow_mut().take() {
        if deliver_us <= now_us {
          Some(waker)
        } else {
          inner.clock.schedule_wake(deliver_us, &waker);
          None
        }
      } else {
        None
      }
    };
    if let Some(waker) = wake_now {
      waker.wake();
    }
    Ok(())
  }

  async fn recv(&self) -> CtlResult<ControlMsg> {
    poll_fn(|cx| {
      let mut inner = self.world.inner.borrow_mut();
      let now_us = inner.clock.now_us();
      let ready_at = {
        let mut rx_q = self.rx_q.borrow_mut();
        match rx_q.front() {
          Some(&(ready_us, _)) if ready_us <= now_us => {
            if let Some((_, msg)) = rx_q.pop_front() {
              return Poll::Ready(Ok(msg));
            }
            None
          }
          Some(&(ready_us, _)) => Some(ready_us),
          None => None,
        }
      };
      if let Some(ready_us) = ready_at {
        inner.clock.schedule_wake(ready_us, cx.waker());
      }
      *self.rx_waker.borrow_mut() = Some(cx.waker().clone());
      Poll::Pending
    })
    .await
  }

  async fn close(&self) -> CtlResult<()> {
    Ok(())
  }
}

impl PunchSignal for SimControlPair {
  async fn send_msg(&self, msg: &ControlMsg) -> PunchResult<()> {
    Ok(self.send(msg).await?)
  }

  async fn recv_msg(&self) -> PunchResult<ControlMsg> {
    Ok(self.recv().await?)
  }
}
