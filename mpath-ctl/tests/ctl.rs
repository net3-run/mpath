use std::{
  cell::RefCell,
  collections::VecDeque,
  future::Future,
  pin::pin,
  rc::Rc,
  task::{Context, Poll, Waker},
};

use aok::{OK, Void};
use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Writer};
use mpath_ctl::{
  ControlChannel, ControlMsg, EndpointKind, Error, MAX_ENDPOINT_LEN, MAX_MSG_PAYLOAD, NS_CUSTOM,
  NS_PUNCH, NS_PUNCH_CONE, NS_PUNCH_SYM, NS_PUNCH_TCP, NS_SESSION, PeerEndpoint, Result,
  decode_payload, encode_payload_vec,
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = Waker::noop();
  let mut cx = Context::from_waker(waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => panic!("in-memory control future unexpectedly pending"),
  }
}

struct MemChannel {
  remote: PeerEndpoint,
  tx: Rc<RefCell<VecDeque<ControlMsg>>>,
  rx: Rc<RefCell<VecDeque<ControlMsg>>>,
}

impl ControlChannel for MemChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> Result<()> {
    self.tx.borrow_mut().push_back(msg.clone());
    Ok(())
  }

  async fn recv(&self) -> Result<ControlMsg> {
    self.rx.borrow_mut().pop_front().ok_or(Error::Closed)
  }

  async fn close(&self) -> Result<()> {
    Ok(())
  }
}

#[test]
fn codec_and_namespace_roundtrip() -> Void {
  for ep in [
    PeerEndpoint::direct(b"1.2.3.4:5000"),
    PeerEndpoint::relay(b"relay-a"),
    PeerEndpoint::ssh(b"root@198.51.100.1:22"),
    PeerEndpoint::new(EndpointKind::Custom(9), b"custom".to_vec()),
    PeerEndpoint::new(EndpointKind::Custom(0), Vec::new()),
  ] {
    let mut buf = [0u8; 256];
    let len = {
      let mut w = Writer::new(&mut buf);
      ep.encode(&mut w)?;
      w.position()
    };
    let mut r = Reader::new(&buf[..len]);
    let decoded = PeerEndpoint::decode(&mut r)?;
    assert_eq!(decoded, ep);
    assert!(r.is_empty());
  }

  let msg = ControlMsg::new(0x0201, 42, vec![1, 2, 3, 4]);
  assert!(msg.in_namespace(&NS_PUNCH_CONE));
  assert!(!msg.in_namespace(&NS_SESSION));
  assert!(!msg.in_namespace(&NS_PUNCH));
  assert!(!msg.in_namespace(&NS_PUNCH_SYM));
  assert!(!msg.in_namespace(&NS_PUNCH_TCP));
  assert!(!msg.in_namespace(&NS_CUSTOM));

  let mut buf = [0u8; 256];
  let len = {
    let mut w = Writer::new(&mut buf);
    msg.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(ControlMsg::decode(&mut r)?, msg);
  OK
}

#[test]
fn mem_channel_exchanges_control_msg() -> Void {
  let a_to_b = Rc::new(RefCell::new(VecDeque::new()));
  let b_to_a = Rc::new(RefCell::new(VecDeque::new()));
  let peer = PeerEndpoint::new(EndpointKind::Custom(7), b"peer-b".to_vec());
  let cli = MemChannel {
    remote: peer.clone(),
    tx: Rc::clone(&a_to_b),
    rx: Rc::clone(&b_to_a),
  };
  let srv = MemChannel {
    remote: PeerEndpoint::new(EndpointKind::Custom(8), b"node-a".to_vec()),
    tx: b_to_a,
    rx: a_to_b,
  };

  assert_eq!(cli.remote_endpoint(), &peer);
  let outbound = ControlMsg::new(0x0101, 7, vec![0xAA, 0xBB]);
  block_ready(cli.send(&outbound))?;
  let inbound = block_ready(srv.recv())?;
  assert_eq!(inbound, outbound);
  block_ready(cli.close())?;
  block_ready(srv.close())?;
  OK
}

#[test]
fn endpoint_and_msg_bound_and_err() -> Void {
  // Exact MAX_ENDPOINT_LEN roundtrips; MAX_ENDPOINT_LEN + 1 fails encode and decode.
  let max_ep = PeerEndpoint::direct(&vec![0x5A; MAX_ENDPOINT_LEN]);
  let mut ep_buf = [0u8; MAX_ENDPOINT_LEN + 16];
  let ep_len = {
    let mut w = Writer::new(&mut ep_buf);
    max_ep.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&ep_buf[..ep_len]);
  assert_eq!(PeerEndpoint::decode(&mut r)?, max_ep);
  assert!(r.is_empty());

  let over_ep = PeerEndpoint::relay(&vec![0x5A; MAX_ENDPOINT_LEN + 1]);
  let mut w = Writer::new(&mut ep_buf);
  assert_eq!(over_ep.encode(&mut w), Err(CodecError::BufferFull));

  let mut crafted_ep = Vec::new();
  let mut cw = Writer::new(&mut ep_buf);
  EndpointKind::Direct.encode(&mut cw)?;
  cw.varint((MAX_ENDPOINT_LEN + 1) as u64)?;
  crafted_ep.extend_from_slice(cw.as_slice());
  crafted_ep.resize(crafted_ep.len() + MAX_ENDPOINT_LEN + 1, 0);
  assert_eq!(
    PeerEndpoint::decode(&mut Reader::new(&crafted_ep)),
    Err(CodecError::Truncated)
  );

  assert_eq!(
    EndpointKind::decode(&mut Reader::new(&[4])),
    Err(CodecError::Enum)
  );

  // Exact MAX_MSG_PAYLOAD roundtrips; MAX_MSG_PAYLOAD + 1 fails encode and decode.
  let max_msg = ControlMsg::new(0x8001, 99, vec![0x33; MAX_MSG_PAYLOAD]);
  let mut msg_buf = vec![0u8; MAX_MSG_PAYLOAD + 32];
  let msg_len = {
    let mut w = Writer::new(&mut msg_buf);
    max_msg.encode(&mut w)?;
    w.position()
  };
  let mut mr = Reader::new(&msg_buf[..msg_len]);
  assert_eq!(ControlMsg::decode(&mut mr)?, max_msg);
  assert!(mr.is_empty());

  let over_msg = ControlMsg::new(0x8001, 99, vec![0x33; MAX_MSG_PAYLOAD + 1]);
  assert_eq!(
    over_msg.encode(&mut Writer::new(&mut msg_buf)),
    Err(CodecError::BufferFull)
  );

  let mut hdr_buf = [0u8; 32];
  let hdr_len = {
    let mut hw = Writer::new(&mut hdr_buf);
    hw.u16_be(0x8001)?;
    hw.u32_be(1)?;
    hw.varint((MAX_MSG_PAYLOAD + 1) as u64)?;
    hw.position()
  };
  let mut crafted_msg = hdr_buf[..hdr_len].to_vec();
  crafted_msg.resize(hdr_len + MAX_MSG_PAYLOAD + 1, 0);
  assert_eq!(
    ControlMsg::decode(&mut Reader::new(&crafted_msg)),
    Err(CodecError::Truncated)
  );

  OK
}

#[test]
fn payload_vec_bound_and_trailing_check() -> Void {
  let encoded = encode_payload_vec(&(42u32, "hello"))?;
  let decoded: (u32, String) = decode_payload(&encoded)?;
  assert_eq!(decoded, (42, "hello".to_owned()));

  let mut with_trailing = encoded;
  with_trailing.push(0xFF);
  assert!(matches!(
    decode_payload::<(u32, String)>(&with_trailing),
    Err(Error::Codec(CodecError::Trailing))
  ));

  // Fixed-size array of MAX_MSG_PAYLOAD bytes encodes without length prefix and fits exactly.
  let exact_payload = vec![0x7Eu8; MAX_MSG_PAYLOAD];
  let exact_arr: &[u8; MAX_MSG_PAYLOAD] = exact_payload.as_slice().try_into()?;
  let out = encode_payload_vec(exact_arr)?;
  assert_eq!(out.len(), MAX_MSG_PAYLOAD);

  // Exceeding MAX_MSG_PAYLOAD (64 KiB + varint prefix) returns Error::TooLarge.
  assert!(matches!(
    encode_payload_vec(&exact_payload),
    Err(Error::TooLarge)
  ));

  // Inner codec limit error surfaces as Error::Codec(BufferFull), not TooLarge.
  let bad_ep = PeerEndpoint::direct(&vec![0x11; MAX_ENDPOINT_LEN + 1]);
  assert!(matches!(
    encode_payload_vec(&bad_ep),
    Err(Error::Codec(CodecError::BufferFull))
  ));

  OK
}
