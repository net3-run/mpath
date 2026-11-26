use std::{
  cell::RefCell,
  future::poll_fn,
  io::Error as IoError,
  net::{IpAddr, SocketAddr},
  pin::pin,
  rc::Rc,
  str::from_utf8,
  task::Poll,
  time::{Duration, Instant},
};

use ihash::{HashMap, HashMapExt};
use log::debug;
use mpath_doh::DohResolver;
use qio::{
  buf::{AsyncReadRent, LocalBuf, LocalBufMut, WriteRentExt},
  dns::{AddrList, DnsCfg, Resolver},
  net::NetCore,
  req::{AlpnPolicy, Client},
  spawn_local,
  sync::{AbortSource, Notify},
  tcp::TcpStream,
  time::timeout,
  try_current_driver,
};
use webpki_root_certs::TLS_SERVER_ROOT_CERTS;

use crate::{
  addr::{is_cn_ipv6, is_public_ipv6},
  builtin::BUILTIN_CN_MIRROR_TORRENT_INDEX_LI,
  dht::bencode::{
    decode_tracker_peer_li, encode_bt_handshake, parse_bt_port_from_stream, parse_torrent_meta,
  },
  error::{Error, Result},
};

const MAX_DIR_HTML_LEN: usize = 128 * 1024;
const MAX_TORRENT_LEN: usize = 1024 * 1024;
const MAX_CONNECT_PEER_CNT: usize = 8;

/// Cold-starts domestic IPv6 Mainline DHT discovery by fetching an official Ubuntu `.torrent`
/// from Tsinghua TUNA / USTC mirrors, querying the IPv6 tracker, connecting to domestic
/// `2408:`/`2409:`/`240e:` IPv6 peers, and collecting UDP DHT endpoints via BT `PORT` (msg 9).
pub async fn cold_start_v6_dht_node_li(doh: &DohResolver, budget: Duration) -> Vec<SocketAddr> {
  let start = Instant::now();
  let Some((info_hash, tracker_li)) = fetch_any_ubuntu_torrent(doh, budget).await else {
    return Vec::new();
  };

  let mut peer_v6_li = Vec::new();
  for tracker_url in tracker_li {
    let rem = budget.saturating_sub(start.elapsed());
    if rem.is_zero() {
      break;
    }
    if let Ok(li) = query_tracker_v6(
      doh,
      &tracker_url,
      &info_hash,
      rem.min(Duration::from_secs(3)),
    )
    .await
    {
      for sa in li {
        if sa.is_ipv6()
          && let IpAddr::V6(v6) = sa.ip()
          && is_public_ipv6(v6)
          && !peer_v6_li.contains(&sa)
        {
          peer_v6_li.push(sa);
        }
      }
      if peer_v6_li.len() >= MAX_CONNECT_PEER_CNT * 2 {
        break;
      }
    }
  }
  if peer_v6_li.is_empty() {
    return Vec::new();
  }

  // Prioritize domestic 2408:/2409:/240e:/2400:/2001:da8: peers for <30ms RTT!
  peer_v6_li.sort_by_key(|sa| {
    let cn = matches!(sa.ip(), IpAddr::V6(v6) if is_cn_ipv6(v6));
    if cn { 0u8 } else { 1u8 }
  });
  peer_v6_li.truncate(MAX_CONNECT_PEER_CNT);

  let rem = budget.saturating_sub(start.elapsed());
  if rem.is_zero() {
    return Vec::new();
  }
  harvest_bt_port_hint_li(&info_hash, &peer_v6_li, rem).await
}

fn build_client(host: &str, addr_li: AddrList, req_timeout: Duration) -> Result<Client> {
  let driver = try_current_driver().ok_or(Error::NoRuntime)?;
  let mut host_map = HashMap::new();
  if !addr_li.is_empty() {
    host_map.insert(host.to_ascii_lowercase(), addr_li);
  }
  let resolver = Resolver::new(
    NetCore::new(Rc::clone(&driver)),
    DnsCfg::new()
      .with_host_map(host_map)
      .with_timeout(req_timeout),
  );
  let mut builder = Client::builder(driver)
    .with_timeout(req_timeout)
    .with_max_redirect(2)
    .with_alpn(AlpnPolicy::Auto)
    .with_resolver(resolver);
  for cert in TLS_SERVER_ROOT_CERTS {
    builder = builder.with_root_cert(cert.as_ref().to_vec());
  }
  builder
    .build()
    .map_err(|e| Error::Io(IoError::other(e.to_string())))
}

async fn fetch_bytes(
  doh: &DohResolver,
  url: &str,
  max_len: usize,
  wait: Duration,
) -> Result<Vec<u8>> {
  let host = url_host(url).ok_or(Error::DhtProtocol)?;
  let (v6, v4) = doh.resolve_dual(host).await;
  let mut addr_li = v6;
  addr_li.extend(v4);
  if addr_li.is_empty() {
    return Err(Error::Timeout);
  }
  let client = build_client(host, addr_li, wait)?;
  let resp = client
    .get(url)
    .header("user-agent", "mpath-dht/0.1")
    .timeout(wait)
    .send()
    .await
    .map_err(|e| Error::Io(e.into()))?;
  if !resp.status().is_success() {
    return Err(Error::DhtProtocol);
  }
  let buf = resp.into_buf().await.map_err(|e| Error::Io(e.into()))?;
  let raw = buf.as_slice();
  Ok(raw[..raw.len().min(max_len)].to_vec())
}

async fn fetch_any_ubuntu_torrent(
  doh: &DohResolver,
  budget: Duration,
) -> Option<([u8; 20], Vec<String>)> {
  let deadline = Instant::now() + budget;
  for &index_url in BUILTIN_CN_MIRROR_TORRENT_INDEX_LI {
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() {
      break;
    }
    let step = rem.min(Duration::from_secs(3));
    let Ok(html) = fetch_bytes(doh, index_url, MAX_DIR_HTML_LEN, step).await else {
      continue;
    };
    let Some(torrent_url) = extract_first_torrent_url(index_url, &html) else {
      continue;
    };
    let rem2 = deadline.saturating_duration_since(Instant::now());
    if rem2.is_zero() {
      break;
    }
    let Ok(raw_torrent) = fetch_bytes(
      doh,
      &torrent_url,
      MAX_TORRENT_LEN,
      rem2.min(Duration::from_secs(3)),
    )
    .await
    else {
      continue;
    };
    if let Ok(meta) = parse_torrent_meta(&raw_torrent) {
      debug!("cold-start fetched torrent {torrent_url}");
      return Some((meta.info_hash, meta.tracker_li));
    }
  }
  None
}

async fn query_tracker_v6(
  doh: &DohResolver,
  tracker_base: &str,
  info_hash: &[u8; 20],
  wait: Duration,
) -> Result<Vec<SocketAddr>> {
  let Some(host) = url_host(tracker_base) else {
    return Err(Error::DhtProtocol);
  };
  // Query AAAA first to prefer IPv6 tracker transport when announcing for IPv6 peers.
  let (v6, v4) = doh.resolve_dual(host).await;
  let mut addr_li = v6;
  addr_li.extend(v4);
  if addr_li.is_empty() {
    return Err(Error::Timeout);
  }
  let mut peer_id = [0u8; 20];
  peer_id[..8].copy_from_slice(b"-MP0100-");
  fastrand::fill(&mut peer_id[8..]);

  let sep = if tracker_base.contains('?') { '&' } else { '?' };
  let url = format!(
    "{tracker_base}{sep}info_hash={}&peer_id={}&port=6881&uploaded=0&downloaded=0&left=1048576&compact=1&numwant=80&event=started",
    percent_encode_bytes(info_hash),
    percent_encode_bytes(&peer_id)
  );
  let client = build_client(host, addr_li, wait)?;
  let resp = client
    .get(url)
    .header("user-agent", "mpath-dht/0.1")
    .timeout(wait)
    .send()
    .await
    .map_err(|e| Error::Io(e.into()))?;
  if !resp.status().is_success() {
    return Err(Error::DhtProtocol);
  }
  let body = resp.into_buf().await.map_err(|e| Error::Io(e.into()))?;
  decode_tracker_peer_li(body.as_slice())
}

async fn harvest_bt_port_hint_li(
  info_hash: &[u8; 20],
  peer_li: &[SocketAddr],
  budget: Duration,
) -> Vec<SocketAddr> {
  let Some(driver) = try_current_driver() else {
    return Vec::new();
  };
  let core = NetCore::new(driver);
  let out_li = Rc::new(RefCell::new(Vec::new()));
  let done_cnt = Rc::new(RefCell::new(0usize));
  let notify = Rc::new(Notify::new());
  let stop = Rc::new(AbortSource::new());
  let total = peer_li.len();
  let per_peer = budget.min(Duration::from_millis(1200));

  for &peer in peer_li {
    let c = core.clone();
    let ih = *info_hash;
    let out = Rc::clone(&out_li);
    let done = Rc::clone(&done_cnt);
    let wake = Rc::clone(&notify);
    let st = Rc::clone(&stop);
    spawn_local(async move {
      let mut pfut = pin!(timeout(per_peer, probe_single_bt_peer(c, peer, ih)));
      let mut pstop = pin!(st.aborted());
      let res = poll_fn(|cx| {
        if pstop.as_mut().poll(cx).is_ready() {
          return Poll::Ready(None);
        }
        match pfut.as_mut().poll(cx) {
          Poll::Ready(Ok(Some(dht_addr))) => Poll::Ready(Some(dht_addr)),
          Poll::Ready(_) => Poll::Ready(None),
          Poll::Pending => Poll::Pending,
        }
      })
      .await;
      if let Some(dht_addr) = res {
        let mut li = out.borrow_mut();
        if !li.contains(&dht_addr) {
          li.push(dht_addr);
        }
      }
      *done.borrow_mut() += 1;
      wake.notify_waiter_li();
    })
    .detach();
  }

  let deadline = Instant::now() + budget;
  while *done_cnt.borrow() < total {
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() || out_li.borrow().len() >= 4 {
      stop.abort();
      break;
    }
    let _ = timeout(rem, notify.notified()).await;
  }

  out_li.borrow_mut().drain(..).collect()
}

async fn probe_single_bt_peer(
  core: NetCore,
  peer: SocketAddr,
  info_hash: [u8; 20],
) -> Option<SocketAddr> {
  let mut stream = TcpStream::connect(core, peer).await.ok()?;
  let mut peer_id = [0u8; 20];
  peer_id[..8].copy_from_slice(b"-MP0100-");
  fastrand::fill(&mut peer_id[8..]);
  let hs = encode_bt_handshake(&info_hash, &peer_id);
  let (wres, _) = stream.write_all(LocalBuf::copy_from_slice(&hs)).await;
  wres.ok()?;

  let mut acc = Vec::with_capacity(256);
  let rx_deadline = Instant::now() + Duration::from_millis(650);
  while Instant::now() < rx_deadline {
    let buf = LocalBufMut::with_cap(512);
    let rem = rx_deadline.saturating_duration_since(Instant::now());
    let Ok((rres, buf)) = timeout(rem, AsyncReadRent::read(&mut stream, buf)).await else {
      break;
    };
    let Ok(n) = rres else {
      break;
    };
    if n == 0 {
      break;
    }
    acc.extend_from_slice(&buf.as_slice()[..n]);
    let (valid_hs, _dht_bit, port_hint) = parse_bt_port_from_stream(&acc);
    if !valid_hs && acc.len() >= 68 {
      return None;
    }
    if let Some(port) = port_hint {
      return Some(SocketAddr::new(peer.ip(), port));
    }
    if acc.len() > 8192 {
      break;
    }
  }
  None
}

/// Scans an Apache/Nginx mirror directory HTML slice in one pass (without regex) for the
/// first `<a href="...iso.torrent">` link and resolves it relative to `base_url`.
#[must_use]
pub fn extract_first_torrent_url(base_url: &str, html: &[u8]) -> Option<String> {
  const NEEDLE: &[u8] = b".iso.torrent\"";
  let pos = html.windows(NEEDLE.len()).position(|w| w == NEEDLE)?;
  let href_end = pos + NEEDLE.len() - 1;
  let quote_start = html[..href_end].iter().rposition(|&b| b == b'"')?;
  let href = from_utf8(&html[quote_start + 1..href_end]).ok()?;
  if href.starts_with("http://") || href.starts_with("https://") {
    return Some(href.to_owned());
  }
  if href.starts_with('/') {
    let scheme_end = base_url.find("://")?;
    let host_end = base_url[scheme_end + 3..]
      .find('/')
      .map_or(base_url.len(), |i| scheme_end + 3 + i);
    return Some(format!("{}{href}", &base_url[..host_end]));
  }
  let dir = base_url.trim_end_matches('/');
  Some(format!("{dir}/{href}"))
}

fn url_host(url: &str) -> Option<&str> {
  let rest = url
    .strip_prefix("https://")
    .or_else(|| url.strip_prefix("http://"))?;
  let auth = rest.split('/').next()?;
  let host = auth.rsplit_once(':').map_or(auth, |(h, _)| h);
  (!host.is_empty()).then_some(host)
}

fn percent_encode_bytes(raw: &[u8]) -> String {
  const HEX: &[u8; 16] = b"0123456789ABCDEF";
  let mut out = String::with_capacity(raw.len() * 3);
  for &b in raw {
    if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
      out.push(char::from(b));
    } else {
      out.push('%');
      out.push(char::from(HEX[usize::from(b >> 4)]));
      out.push(char::from(HEX[usize::from(b & 0x0F)]));
    }
  }
  out
}
