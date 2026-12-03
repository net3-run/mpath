use std::time::Duration;

use aok::anyhow;
use bytes::Bytes;
use ihash::hash64;
use mpath_core::StreamClass;
use mpath_sim::{SimLink, SimWorld, drive_session_pair};

use crate::common::{SimPair, pump_handshake};

/// Runs handshake plus one ordered transfer, invoking `trigger` once the
/// receiver has observed `trigger_at` bytes, and verifies byte-exact delivery.
pub fn run_pair_transfer(
  world: &SimWorld,
  pair: &mut SimPair,
  payload: &[u8],
  max_sim: Duration,
  trigger_at: usize,
  mut trigger: impl FnMut(&SimWorld, &SimLink, &SimLink),
) -> aok::Result<Duration> {
  pump_handshake(world, pair, max_sim)?;
  let step = Duration::from_millis(2);

  let start = world.elapsed();
  let stream = pair.cli.open_stream(StreamClass::Highspeed, true);
  let chunk_sz = 64 * 1024;
  let mut sent_off = 0usize;
  let mut rx_buf = Vec::with_capacity(payload.len());
  let mut fin = false;
  let mut fired = false;

  while !fin {
    if world.elapsed() > max_sim {
      return Err(anyhow!(
        "transfer timed out at {:?}: got {}/{}",
        world.elapsed(),
        rx_buf.len(),
        payload.len()
      ));
    }
    while sent_off < payload.len() {
      let end = (sent_off + chunk_sz).min(payload.len());
      match pair
        .cli
        .queue_send(stream, Bytes::copy_from_slice(&payload[sent_off..end]))
      {
        Ok(_) => {
          sent_off = end;
          if sent_off == payload.len() {
            pair.cli.finish_stream(stream)?;
          }
        }
        Err(_) => break,
      }
    }
    drive_session_pair(
      world,
      &mut pair.cli,
      &mut pair.srv,
      &pair.cli_link_li,
      &pair.srv_link_li,
      step,
    );
    while let Some(chunk) = pair.srv.poll_chunk() {
      rx_buf.extend_from_slice(&chunk.data);
      if chunk.fin {
        fin = true;
      }
    }
    if !fired && rx_buf.len() >= trigger_at {
      fired = true;
      trigger(world, &pair.cli_link_li[0], &pair.srv_link_li[0]);
    }
  }
  assert_eq!(rx_buf.len(), payload.len(), "received length mismatch");
  assert_eq!(hash64(&rx_buf), hash64(payload), "payload hash mismatch");
  assert_eq!(rx_buf, payload, "received payload differs");
  Ok(world.elapsed().saturating_sub(start))
}
