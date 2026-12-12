use std::{
  cell::RefCell,
  rc::Rc,
  time::{Duration, Instant},
};

use hio::{
  Either,
  buf::{LocalBuf, LocalBufMut},
  req::{Client, Response},
  select, spawn_local,
  sync::{AbortSource, Notify},
  time::timeout,
  try_current_driver,
};
use hio_dns::{DnsError, MAX_PKT_LEN, decode_reply, decode_txt_li, encode_query};
use log::debug;

use super::{DohAnswer, DohQType, DohReply, DohResolver};
use crate::{
  error::{DohError, Result},
  filter::filter_addr_li,
  wire::encode_txt_query,
};

const CONTENT_TYPE_DNS: &str = "application/dns-message";
// RFC 1035 / 8484 maximum DNS message size (64 KiB - 1).
const MAX_DOH_WIRE_LEN: usize = u16::MAX as usize;
// RFC 1035 reply code for a name that does not exist.
const RCODE_NXDOMAIN: u8 = 3;

/// Aborts all spawned DoH attempts whenever `query_raced` returns or is dropped.
struct AbortGuard(Rc<AbortSource>);

impl Drop for AbortGuard {
  fn drop(&mut self) {
    self.0.abort();
  }
}

fn err_rank(err: &DohError) -> u8 {
  match err {
    DohError::NxDomain => 4,
    DohError::PoisonedAnswer => 3,
    DohError::EmptyAnswer => 2,
    DohError::ServerFail | DohError::HttpStatus(_) | DohError::MalformedWire | DohError::Dns(_) => {
      1
    }
    DohError::AllFailed
    | DohError::Timeout
    | DohError::NoRuntime
    | DohError::InvalidName
    | DohError::Req(_)
    | DohError::Io(_) => 0,
  }
}

fn should_penalize(err: &DohError) -> bool {
  !matches!(err, DohError::NxDomain | DohError::EmptyAnswer)
}

impl DohResolver {
  pub(super) async fn query_raced(&self, host: &str, qtype: DohQType) -> Result<DohReply> {
    if try_current_driver().is_none() {
      return Err(DohError::NoRuntime);
    }

    let mut pkt_buf = LocalBufMut::with_cap(MAX_PKT_LEN);
    // RFC 8484 Section 4.1 mandates DNS header ID 0 for HTTP/cache friendliness.
    let pkt_len = match qtype.addr() {
      Some(addr) => encode_query(&mut pkt_buf, 0, host, addr),
      None => encode_txt_query(&mut pkt_buf, 0, host),
    }
    .map_err(DohError::from_dns)?;
    let pkt = LocalBuf::copy_from_slice(&pkt_buf.as_slice()[..pkt_len]);
    let host_rc: Rc<str> = Rc::from(host);

    let now_ns = self.core.now_ns();
    let order_li = self.core.rank_provider_li(now_ns);
    if order_li.is_empty() {
      return Err(DohError::AllFailed);
    }

    let wave_size = self.core.cfg.wave_size.max(1);
    let hedge_delay = self.core.adaptive_hedge_delay();
    let attempt_timeout = self.core.cfg.attempt_timeout;
    let deadline = Instant::now() + self.core.cfg.total_timeout;

    struct RaceState {
      winner: Option<DohReply>,
      in_flight: usize,
      last_err: Option<DohError>,
    }

    let state = Rc::new(RefCell::new(RaceState {
      winner: None,
      in_flight: 0,
      last_err: None,
    }));
    let notify = Rc::new(Notify::new());
    let stop = Rc::new(AbortSource::new());
    let _abort_guard = AbortGuard(Rc::clone(&stop));
    let mut cursor = 0usize;

    loop {
      let wave_end = cursor.saturating_add(wave_size).min(order_li.len());
      for &prov_idx in &order_li[cursor..wave_end] {
        let client = match self.core.get_client(prov_idx) {
          Ok(c) => c,
          Err(err) => {
            let mut st = state.borrow_mut();
            if st
              .last_err
              .as_ref()
              .is_none_or(|prev| err_rank(&err) > err_rank(prev))
            {
              st.last_err = Some(err);
            }
            continue;
          }
        };
        let host_c = Rc::clone(&host_rc);
        let payload = pkt.clone();
        let core = Rc::clone(&self.core);
        let st = Rc::clone(&state);
        let wake = Rc::clone(&notify);
        let task_stop = Rc::clone(&stop);

        state.borrow_mut().in_flight += 1;
        spawn_local(async move {
          let t0 = Instant::now();
          let url = &core.url_li[prov_idx];
          let res = run_single_doh(
            &client,
            DohReq {
              url,
              host: &host_c,
              qtype,
              wire: payload,
              timeout: attempt_timeout,
            },
            &task_stop,
          )
          .await;
          let rtt_us = u32::try_from(t0.elapsed().as_micros())
            .unwrap_or(u32::MAX)
            .max(1);
          let cur_ns = core.now_ns();
          let mut won = false;
          {
            let mut st_mut = st.borrow_mut();
            st_mut.in_flight = st_mut.in_flight.saturating_sub(1);
            let label = &core.cfg.provider_li[prov_idx].label;
            match res {
              Ok(reply) => {
                core.health_li.borrow_mut()[prov_idx].rtt.record_ok(rtt_us);
                if st_mut.winner.is_none() {
                  debug!("doh {label} resolved {host_c} in {}ms", rtt_us / 1000);
                  st_mut.winner = Some(reply);
                  won = true;
                }
              }
              Err(err) => {
                if !task_stop.is_aborted() {
                  if should_penalize(&err) {
                    core.health_li.borrow_mut()[prov_idx]
                      .rtt
                      .record_fail(cur_ns);
                  }
                  debug!("doh {label} failed for {host_c}: {err}");
                }
                if st_mut
                  .last_err
                  .as_ref()
                  .is_none_or(|prev| err_rank(&err) > err_rank(prev))
                {
                  st_mut.last_err = Some(err);
                }
              }
            }
          }
          if won {
            task_stop.abort();
          }
          wake.notify_waiter_li();
        })
        .detach();
      }
      cursor = wave_end;

      let hedge_deadline = Instant::now() + hedge_delay;
      loop {
        let (done, in_flight) = {
          let mut st = state.borrow_mut();
          if let Some(winner) = st.winner.take() {
            return Ok(winner);
          }
          (cursor >= order_li.len() && st.in_flight == 0, st.in_flight)
        };
        if done {
          return Err(
            state
              .borrow_mut()
              .last_err
              .take()
              .unwrap_or(DohError::AllFailed),
          );
        }
        if cursor < order_li.len() && in_flight == 0 {
          break;
        }
        let now = Instant::now();
        if now >= deadline {
          return Err(DohError::Timeout);
        }
        let next_tick = if cursor < order_li.len() {
          deadline.min(hedge_deadline)
        } else {
          deadline
        };
        if now >= next_tick && cursor < order_li.len() {
          break;
        }
        let step_dur = next_tick.saturating_duration_since(now);
        let _ = timeout(step_dur, notify.notified()).await;
      }
    }
  }
}

async fn read_doh_body(mut resp: Response) -> Result<LocalBuf> {
  if let Some(raw_len) = resp.header("content-length") {
    let len = raw_len
      .trim()
      .parse::<usize>()
      .map_err(|_| DohError::MalformedWire)?;
    if len > MAX_DOH_WIRE_LEN {
      return Err(DohError::MalformedWire);
    }
  }

  let Some(first) = resp.chunk_managed().await? else {
    return Ok(LocalBuf::new());
  };
  if first.len() > MAX_DOH_WIRE_LEN {
    return Err(DohError::MalformedWire);
  }
  let Some(second) = resp.chunk_managed().await? else {
    return Ok(first);
  };
  if second.len() > MAX_DOH_WIRE_LEN - first.len() {
    return Err(DohError::MalformedWire);
  }
  let mut out = LocalBufMut::with_shared_cap(first.len() + second.len());
  out.put_slice(&first);
  out.put_slice(&second);
  while let Some(chunk) = resp.chunk_managed().await? {
    if chunk.len() > MAX_DOH_WIRE_LEN - out.len() {
      return Err(DohError::MalformedWire);
    }
    out.put_slice(&chunk);
  }
  Ok(out.freeze())
}

struct DohReq<'a> {
  url: &'a str,
  host: &'a str,
  qtype: DohQType,
  wire: LocalBuf,
  timeout: Duration,
}

async fn run_single_doh(client: &Client, req: DohReq<'_>, stop: &AbortSource) -> Result<DohReply> {
  if stop.is_aborted() {
    return Err(DohError::Timeout);
  }
  let fut = async {
    let resp = client
      .post(req.url)
      .header("content-type", CONTENT_TYPE_DNS)
      .header("accept", CONTENT_TYPE_DNS)
      .body_local(req.wire)
      .send()
      .await?;
    let status = resp.status().as_u16();
    if status != 200 {
      return Err(DohError::HttpStatus(status));
    }
    let body = read_doh_body(resp).await?;
    if req.qtype == DohQType::Txt {
      let txt = decode_txt_li(body.as_slice(), 0, req.host).map_err(DohError::from_dns)?;
      if txt.truncated {
        return Err(DohError::Dns(DnsError::Truncated));
      }
      if txt.txt_li.is_empty() {
        return Err(DohError::EmptyAnswer);
      }
      Ok(DohReply {
        min_ttl: txt.min_ttl,
        answer: DohAnswer::Txt(txt.txt_li),
      })
    } else {
      let addr = req.qtype.addr().ok_or(DohError::MalformedWire)?;
      let dns = decode_reply(body.as_slice(), 0, req.host, addr).map_err(DohError::from_dns)?;
      if dns.truncated {
        return Err(DohError::Dns(DnsError::Truncated));
      }
      if dns.rcode == RCODE_NXDOMAIN {
        return Err(DohError::NxDomain);
      }
      let had_any = !dns.addr_li.is_empty();
      let addr_li = filter_addr_li(req.host, dns.addr_li);
      if addr_li.is_empty() {
        return Err(if had_any {
          DohError::PoisonedAnswer
        } else {
          DohError::EmptyAnswer
        });
      }
      Ok(DohReply {
        min_ttl: dns.min_ttl,
        answer: DohAnswer::Addr(addr_li),
      })
    }
  };

  let timed = async {
    match timeout(req.timeout, fut).await {
      Ok(res) => res,
      Err(_) => Err(DohError::Timeout),
    }
  };

  match select(stop.aborted(), timed).await {
    Either::Left(()) => Err(DohError::Timeout),
    Either::Right(res) => res,
  }
}
