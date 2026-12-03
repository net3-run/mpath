//! SSP wire-level tests: fragment framing, buffer reuse, and ACK-timer behaviour.

use std::time::{Duration, Instant};

use aok::{OK, Result};
use bbb_term::{SspClient, SspHost, UserMsg};
use ctor::ctor;
use mpath_codec::{Decode, Reader};

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

/// A frame larger than one datagram must split into sequentially indexed fragments whose headers
/// carry the frame number and the total count, and the client must reassemble them exactly.
#[test]
fn fragment_headers_carry_frame_index_and_count() -> Result<()> {
  let mut host = SspHost::new(200, 40);
  let mut cli = SspClient::new(200, 40);
  let t0 = Instant::now();
  let mut chunk = Vec::new();
  for row in 0..30u32 {
    chunk.extend_from_slice(
      format!(
        "row-{row:02} payload-{:08x}\r\n",
        row.wrapping_mul(2654435761)
      )
      .as_bytes(),
    );
  }
  host.push_pty_bytes(&chunk, t0);

  let frag_li = host.poll_frame_li(t0 + Duration::from_millis(20), 280, true);
  assert!(frag_li.len() > 1, "the frame must span several datagrams");
  let frame_num = u64::from_be_bytes(frag_li[0][..8].try_into()?);
  let frag_cnt = u16::from_be_bytes([frag_li[0][10], frag_li[0][11]]);
  assert_eq!(usize::from(frag_cnt), frag_li.len());
  for (idx, pkt) in frag_li.iter().enumerate() {
    assert_eq!(&pkt[..8], &frame_num.to_be_bytes());
    assert_eq!(u16::from_be_bytes([pkt[8], pkt[9]]), idx as u16);
    assert_eq!(u16::from_be_bytes([pkt[10], pkt[11]]), frag_cnt);
  }
  let mut updated = None;
  for pkt in &frag_li {
    updated = cli.on_wire_fragment(pkt)?.or(updated);
  }
  assert!(updated.is_some(), "reassembled frame must apply");
  OK
}

/// Consecutive frames must be split from the same fragment allocation: the second frame's first
/// fragment starts exactly where the previous one ended.
#[test]
fn fragment_allocation_is_reused_across_frames() -> Result<()> {
  let mut host = SspHost::new(40, 8);
  let t0 = Instant::now();

  host.push_pty_bytes(b"alpha", t0);
  let first = host.poll_frame_li(t0 + Duration::from_millis(20), 4096, true);
  assert_eq!(first.len(), 1);
  host.push_pty_bytes(b"\r\nbeta", t0 + Duration::from_millis(30));
  let second = host.poll_frame_li(t0 + Duration::from_millis(50), 4096, true);
  assert_eq!(second.len(), 1);
  assert_eq!(
    second[0].as_ptr(),
    first[0].as_ptr().wrapping_add(first[0].len()),
    "the next frame must reuse the tail of the fragment buffer"
  );
  OK
}

/// A heartbeat split off the user-message buffer must reuse the same allocation as the previous
/// datagram, so idle sessions do not allocate once per ACK.
#[test]
fn user_msg_buffer_is_reused_by_heartbeats() -> Result<()> {
  let mut cli = SspClient::new(40, 8);
  let _ = cli.queue_key(b"a");
  let t0 = Instant::now();
  let first = cli.build_user_msg(false, t0).expect("first");
  let second = cli
    .build_user_msg(true, t0 + Duration::from_millis(1))
    .expect("heartbeat");
  assert_eq!(
    second.as_ptr(),
    first.as_ptr().wrapping_add(first.len()),
    "heartbeat must reuse the same tail"
  );
  assert_ne!(first.as_ptr(), second.as_ptr());
  OK
}

/// `poll_frame_into` must keep the caller's `Vec<Bytes>` allocation across frames.
#[test]
fn poll_frame_into_reuses_the_output_vec() -> Result<()> {
  let mut host = SspHost::new(40, 8);
  let mut out = Vec::new();
  let t0 = Instant::now();
  host.push_pty_bytes(b"a", t0);
  host.poll_frame_into(&mut out, t0 + Duration::from_millis(20), 1024, true, 0);
  assert_eq!(out.len(), 1);
  let cap = out.capacity();
  host.push_pty_bytes(b"b", t0 + Duration::from_millis(30));
  host.poll_frame_into(&mut out, t0 + Duration::from_millis(50), 1024, true, 0);
  assert_eq!(out.len(), 1);
  assert_eq!(out.capacity(), cap);
  OK
}

/// The retransmission timer must track RTT variance (RFC 6298 style) and stay inside its clamp:
/// a jittery sample pushes the next flush further out than a quiet one, up to one second.
#[test]
fn ack_timeout_tracks_rtt_variance_and_clamps() -> Result<()> {
  let mut host = SspHost::new(40, 8);
  let t0 = Instant::now();
  host.push_pty_bytes(b"x", t0);
  let sent_at = t0 + Duration::from_millis(20);
  host.poll_frame_into(&mut Vec::new(), sent_at, 1024, true, 10_000);
  let quiet = host.next_flush_at().expect("unacked frame") - sent_at;
  assert!(
    quiet >= Duration::from_millis(40),
    "floor is 40 ms: {quiet:?}"
  );
  assert!(quiet <= Duration::from_millis(1000));

  let mut jitter = SspHost::new(40, 8);
  jitter.push_pty_bytes(b"x", t0);
  jitter.poll_frame_into(&mut Vec::new(), sent_at, 1024, true, 10_000);
  jitter.push_pty_bytes(b"y", t0 + Duration::from_millis(21));
  let jitter_sent = t0 + Duration::from_millis(40);
  jitter.poll_frame_into(&mut Vec::new(), jitter_sent, 1024, true, 1_000_000);
  let noisy = jitter.next_flush_at().expect("unacked frame") - jitter_sent;
  assert!(
    noisy > quiet,
    "a 1 s RTT sample must widen the timer: {noisy:?} vs {quiet:?}"
  );
  assert_eq!(noisy, Duration::from_millis(1000), "upper clamp");
  OK
}

/// A client heartbeat decodes back into a [`UserMsg`] with the host's current frame number, so the
/// host can advance its ACK watermark even when no keystrokes are pending.
#[test]
fn heartbeat_acknowledges_the_current_host_frame() -> Result<()> {
  let mut host = SspHost::new(40, 8);
  let mut cli = SspClient::new(40, 8);
  let t0 = Instant::now();
  host.push_pty_bytes(b"hello", t0);
  for pkt in host.poll_frame_li(t0 + Duration::from_millis(20), 1024, true) {
    assert!(cli.on_wire_fragment(&pkt)?.is_some());
  }
  let heart = cli
    .build_user_msg(true, t0 + Duration::from_millis(40))
    .expect("heartbeat");
  let msg = UserMsg::decode(&mut Reader::new(&heart))?;
  assert_eq!(msg.ack_host_num, 1);
  let _ = host.on_user_msg(&msg, t0 + Duration::from_millis(40));
  assert!(host.next_flush_at().is_none(), "fully acknowledged");
  OK
}
