# ବହୁ-ପଥ ବିଶ୍ୱସନୀୟ ସ୍ଥାନାନ୍ତରଣ ପ୍ରୋଟୋକଲ୍

`MpSession` ହେଉଛି I/O-ମୂକ୍ତ ବହୁ-ପଥ ବିଶ୍ୱସନୀୟ ସ୍ଥାନାନ୍ତରଣ ଅବସ୍ଥା-ଯନ୍ତ୍ର: ଡକର୍ ପ୍ରାପ୍ତ ଡାଟାଗ୍ରାମ୍ ଓ `Instant` ପ୍ରଦାନ କରେ, ତାଠାରୁ ପ୍ରେରଣାନ୍ତର୍ଭୂକ୍ତ ଡାଟାଗ୍ରାମ୍ ବାହାର କରେ। ହ୍ୟାନ୍ଡସେକ୍, ପ୍ରତି-ପଥ ସ୍ୱାଧୀନ ପାକେଟ୍-ନମ୍ବର ଅବସ୍ଥା-ମାନ, ପଥ-ପାର ବାଛିକରି ପୁନର୍ବହନ, ସ୍ଟ୍ରିମ୍ ସ୍କେଡୁଲିଂ ଓ ଚେପ୍ ଉପରୋକ୍ଷଣ ନିୟନ୍ତ୍ରଣ — ସମସ୍ତ ଅବସ୍ଥା-ଯନ୍ତ୍ର ମଧ୍ୟରେ ସମ୍ପୂର୍ଣ୍ଣ ହୁଏ।

ଏକାଗର ସେସନ୍ ପ୍ରତି-ସ୍ଟ୍ରିମ୍ ଭାବେ `Control` / `Highspeed` / `Smooth` ପ୍ରେରଣ ଚାନେଲ୍ ବାଛିପାରେ; ପ୍ରତି-ପଥ ଅଧିକ-ବେଗ ଓ ନୃଗୁଣ — ଦୁଇଟି ଚେପ୍ ଉପରୋକ୍ଷଣ ନିୟନ୍ତ୍ରଣ ଚାନେଲ୍ ଚାଳନାରେ ରଖେ; ପଥ ଯୋଡ଼ି, ଅବସର, ସ୍ଥାନୀୟ ଦଖଲ ଓ ପୁନର୍ଯୋଗ କରାଯାଇପାରେ, ବହୁ-ନେଟୱାର୍କ କାର୍ଡ, ରୋମିଂ ଓ ଫୋଲ୍ଟଅଭର ପାଇଁ।

ମୂଳ ଅବସ୍ଥା-ଯନ୍ତ୍ର ଆସିଙ୍କସ୍ ରନଟାଇମ୍‌ରେ ନିର୍ଭରଶୀଳ ନୁହେଁ। ରାଇନ୍ ଫର୍ମାଟ୍ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ରୁ ପୁନର୍ବ୍ୟବହୂତ, ଚେପ୍ ଆଲଗୋରିଦମ [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) ରୁ ପୁନର୍ବ୍ୟବହୂତ, ଆସିଙ୍କସ୍ ଡ୍ରାଇଭିଂ ପାଇଁ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ଓ [hio](https://atomgit.com/net3/hio) ଦେଖନ୍ତୁ।

## ପ୍ରଦର୍ଶନ

${ ./bench/overview.md }

## ବ୍ୟବହାର ଓ ଆଇପି

```rust
////! ମେମୋରୀ ଲୁପବ୍ୟାକ୍ ଉପରେ ଦୁଇଟି ରନଟାଇମ୍-ମୂକ୍ତ `MpSession` ବିପକ୍ଷ ପାର୍ଟି ସ୍ଥାପନ କରି, ତଥା ଡାଟା ବଦଳା ପ୍ରଦର୍ଶନ।

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // ଏହି ଚକ୍ରରେ ପ୍ରେରଣାନ୍ତର୍ଭୂକ୍ତ ଡାଟାଗ୍ରାମ୍ ବାହାର କରି, ପାକେଟ୍-ଦ୍ୱାରା-ପାକେଟ୍ ବିପକ୍ଷ ପାର୍ଟିକୁ ପ୍ରଦାନ
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // ସର୍ଭର ପାର୍ଟି ପୂର୍ବରୁ ସ୍ଥାନୀୟ ପୋର୍ଟ ସେଟ୍ କରେ, କ୍ଲାଏଣ୍ଟ ପାର୍ଟି ସକ୍ରିୟ ଭାବେ ସର୍ଭର ପାର୍ଟି ପଥ ଯୋଡ଼େ
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ଆଗ-ପଛ ହ୍ୟାନ୍ଡସେକ୍, ଯାଏସେ ଉଭୟ ପାର୍ଟି Active ହୁଅନ୍ତି
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // ଅଧିକ-ବେଗ କ୍ରମ-ସଂଯୁକ୍ତ ସ୍ଟ୍ରିମ୍ ଖୋଲି, ଲେଖି ଓ ସମାପ୍ତ
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // ବିପକ୍ଷ ପାର୍ଟି ପୁନର୍ଯୋଜନା ଡ୍ରାଇଭ୍ କରି, ପୂର୍ଣ୍ଣ ଚଙ୍କ ବାହାର
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` ଦ୍ୱାରା ସେସନ୍ ତିଆରି; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` ଦ୍ୱାରା ସଂଯୋଗ ଅବସ୍ଥା ପ୍ରଶ୍ନ କରାଯାଏ।

ଡାଟା ଇନପୁଟ୍ ହେଉଛି `on_datagram(path_id, &[u8], now)` ଓ ଜିରୋ-କପି `on_datagram_bytes(path_id, Bytes, now)`, ରିଟର୍ନ୍ ମୂଲ୍ୟ ହେଉଛି ଖର୍ଚ୍ଚିତ ବାଇଟ୍ ସଂଖ୍ୟା। ଡାଟା ଆଉଟପୁଟ୍ ହେଉଛି `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, କିମ୍ବା `TxSink` ର `poll_transmit_into` ଦ୍ୱାରା ଡକର୍ ବଫର ପୋଲ୍‌ରେ ସ୍ଥାନୀୟ ଲେଖିବା। `next_timer(now)` ପରବର୍ତ୍ତୀ ଡ୍ରାଇଭ୍ ସମୟ ପ୍ରଦାନ କରେ।

ସ୍ଟ୍ରିମ୍ ଆଇପି: `open_stream(class, ordered)` ଦ୍ୱାରା ସ୍ଟ୍ରିମ୍ ତିଆରି, `queue_send` / `queue_send_or_return` ଦ୍ୱାରା ଲେଖିବା, `finish_stream` ଦ୍ୱାରା ପ୍ରେରଣ ସମାପ୍ତ, `poll_chunk` ଦ୍ୱାରା `Chunk { stream, data, fin }` ବାହାର କରିବା, `set_stream_class` ଦ୍ୱାରା ସକ୍ରିୟ ସ୍ଟ୍ରିମ୍‌ରେ ସ୍ଥାନୀୟ ଚାନେଲ୍ ପରିବର୍ତ୍ତନ।

ସେସନ୍-ତାହା ଅବିଶ୍ୱସନୀୟ ଡାଟାଗ୍ରାମ୍ `max_datagram_payload`, `queue_datagram` ଓ `poll_datagram` ଦ୍ୱାରା ପ୍ରକ୍ରିୟା ହୁଏ।

### ପଥ ପ୍ରଶାସନ

`add_path` / `add_path_with_caps` / `add_path_with_meta` ପଥ ଯୋଡ଼େ ଏବଂ ପଥ ନମ୍ବର ପ୍ରଦାନ କରେ। `add_path_with_meta` ଟ୍ରାଫିକ୍ ଫାମିଲୀ ଅନୁଯାୟୀ ପ୍ରାରମ୍ଭିକ MTU ଓ ପ୍ରୋବ୍ ଉପର ସୀମା ବାଛି: IPv4 1340 ବାଇଟ୍‌ରୁ ଆରମ୍ଭ, ସୀମା 1472, IPv6 1200 ବାଇଟ୍‌ରୁ ଆରମ୍ଭ, ସୀମା 1452, ଜାୟଣ୍ଟ ଫ୍ରେମ୍ ସୂଚନା 8972 ପର୍ଯ୍ୟନ୍ତ। `MAY_FRAGMENT` ସହିତ ଉପମୁଖୀ ପ୍ରୋବ୍ ଛାଡ଼ି ଦିଆଯାଏ; ଅ-ଫ୍ରାଗ୍ମେଣ୍ଟେସନ୍ ସମର୍ଥନ ଥିଲେ `on_path_emsgsize` ଜିରୋ RTT ଟିପାଂଶରେ ଉପର ସୀମା ସଂକୋଚନ କରେ, ତା'ପରେ ପ୍ଲାଟୋ ଓ ଏଆର୍ଲୀ-ଷ୍ଟପ ପଦ ଦୈର୍ଘ୍ୟ ଦ୍ୱାରା ଉପମୁଖୀ ପ୍ରୋବ୍ କରେ। ଛୋଟ ପାକେଟ୍ ସାଧାରଣ ଥିଲେ ବଡ଼ ପାକେଟ୍ ଲଗାଳଗି ହରଣ ହେଲେ କଳା ରାମ୍ ନିର୍ଦ୍ଧାରଣ କରାଯାଏ, 1200 ପର୍ଯ୍ୟନ୍ତ ହ୍ରାସ କରି 3, 8, 15, 30 ସେକେଣ୍ଡ ବିଡ୍-ବ୍ୟାକ୍ ଦ୍ୱାରା ପୁନଃ-ପ୍ରୋବ୍ କରାଯାଏ।

- `add_path_at` ନୂତନ ଲିଙ୍କ୍‌ରେ ଅବସର ସ୍ଲଟ୍‌ରେ ସ୍ଥାନୀୟ ଦଖଲ କରେ, ଲିଙ୍କ୍ ପାକେଟ୍-ନମ୍ବର ଅବସ୍ଥା ରଖି।
- `retire_path` / `retire_stale_path` ନିର୍ଦ୍ଦିଷ୍ଟ କିମ୍ବା ଦୀର୍ଘ ସମୟ ନିଷ୍କ୍ରିୟ ପଥ ଅବସର କରେ, `free_path_slot_cnt` ପୁନଃ-ପ୍ରୟୋଗଯୋଗ୍ୟ ସ୍ଲଟ୍ ପ୍ରଶ୍ନ କରେ।
- `rebind_path` ଠିକାଣ ପରିବର୍ତ୍ତନ ପରେ ବିପକ୍ଷ ପାର୍ଟିକୁ ପୁନର୍ଯୋଗ କରେ, `find_rebind_path` ପୁନର୍ଯୋଗ-ଯୋଗ୍ୟ ପଥ ଖୋଜେ।
- `on_path_lost` ପଥ ହରଣ ନିର୍ଦ୍ଦେଶ କରେ, `drain_path` ଚାଳନାରେ ଥିବା ପାକେଟ୍ ଖାଲି କରିବା ପରେ ବନ୍ଦ କରେ।
- `register_peer_addr` / `is_known_peer` ଗ୍ରହଣୀୟ ବିପକ୍ଷ ପାର୍ଟି ଠିକାଣ ଚାଳନାରେ ରଖେ, `observed_addr` / `announce_observed_addr` NAT ପର୍ଯ୍ୟବେକ୍ଷଣ ଠିକାଣ ପ୍ରକ୍ରିୟା କରେ।

### ସ୍ଟ୍ରିମ୍, ଚେପ୍ ଉପରୋକ୍ଷଣ ଓ ଡାଟାଗ୍ରାମ୍

`StreamClass` ରେ `Control` (ସିଗ୍ନାଲିଂ ଓ କ୍ୟାଟାଲଗ୍), `Highspeed` (ଫ୍ରଣ୍ଟ-ଏଣ୍ଡ ବ୍ୟାଚ୍) ଓ `Smooth` (ବ୍ୟାକ୍ଗ୍ରାଉଣ୍ଡ ଓ କମ୍-ଡେଲେ) ଅଛି; ସ୍କେଡୁଲିଂ କ୍ରମ ହେଉଛି `Control > Highspeed > Smooth`, `Smooth` ରେ ସ୍ଥାର୍ଭେସନ୍-ପ୍ରତିରୋଧ ନିମ୍ନ ସୀମା ରଖାଯାଏ। `set_congestion_mode(mode, now)` ସମସ୍ତ ଅବିଶ୍ୱସନୀୟ ପଥ ପାଇଁ `mpath-cc` ମୋଡ୍ ପରିବର୍ତ୍ତନ କରେ।

`PathState` ହେଉଛି `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` ଦ୍ୱାରା ନିର୍ଦ୍ଧାରଣ କରାଯାଏ କି ଅଧିକ ଟ୍ରାଫିକ୍ ବୁହାଇ ପାରିବ। `CloseReason` ସାଧାରଣ ବନ୍ଦ, ସମୟ-ଅତିକ୍ରମ, ବିଶୃଙ୍ଖଳିତ, ପ୍ରୋଟୋକଲ୍ ତ୍ରୁଟି, ଅସ୍ୱୀକାର, ଭର୍ସନ ଅମେଳେଇ ଓ ସେସନ୍ ଅମେଳେଇ ପୃଥକ କରେ।

### ପର୍ଯ୍ୟବେକ୍ଷଣ

`stats()` `SessionStats` ପ୍ରଦାନ କରେ, ଅନ୍ତର୍ଭୁକ୍ତ: ଅବସ୍ଥା, ସେସନ୍ ନମ୍ବର, ପଥ ସଂଖ୍ୟା, ସକ୍ରିୟ ପଥ ସଂଖ୍ୟା, ଓଣ୍ଡୋ ଓ ଚାଳନାରେ ଥିବା ବାଇଟ୍, ଡେଲିଭେରି ହାର୍ ଓ ପେସିଂ ହାର୍, ନ୍ୟୂନତମ `srtt`, ସର୍ବାଧିକ କ୍ୟୁ ରିତା, ସର୍ବନିମ୍ନ୍ ପାକେଟ୍-ଲସ୍ ହାର୍, ପୁନର୍ବହନ ପାକେଟ୍ ସଂଖ୍ୟା, ରିସିଭ୍ ବଫର ଓ ଟ୍ରାନ୍ସମିସନ୍ କ୍ୟୁ।

`path_stat_into(&mut Vec<PathStat>)` ପ୍ରତି-ପଥ ସ୍ନାପସହୋଟ୍ ପୂରଣ କରେ, କ୍ଷେତ୍ର ଅନ୍ତର୍ଭୁକ୍ତ: `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`। `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ଏକକ-ଆଇଟେମ୍ ପ୍ରଶ୍ନ ପ୍ରଦାନ କରେ।

### ରାଇନ୍ ଫର୍ମାଟ୍ ଓ FEC

`wire` ମଡ୍ୟୁଲ୍ 11-ବାଇଟ୍ ପାକେଟ୍ ହେଡର, ସମ୍ଭାବ୍ୟ ଫ୍ରେମ୍, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` ଓ `PacketKind` ପ୍ରକାର ନିର୍ଗତ କରେ, ସେସନ୍ ନିର୍ଭର-ମୂକ୍ତ ଭାବେ ପାକେଟ୍ ସୃଷ୍ଟି କିମ୍ବା ପରୀକ୍ଷା କରାଯାଇପାରେ।

`fec` ମଡ୍ୟୁଲ୍ `FecEncoder`, `FecDecoder` ଓ `FecParityFrame` ନିର୍ଗତ କରେ, ସେସନ୍ ବାହାରେ ଗ୍ରୁପ୍ ଫର୍ୱାର୍ଡ ଏରର୍ କରେକ୍ସନ୍ ପ୍ରଦାନ କରେ; `MpConfig` ର `fec_group_len` ଓ `fec_parity_cnt` ସେସନ୍ ମଧ୍ୟରେ ନିର୍ଦ୍ଧାରିତ ଅନୁପାତ ନିୟନ୍ତ୍ରଣ କରେ।

### କନଫିଗ

| କ୍ଷେତ୍ର                            | ନିର୍ଦ୍ଧାରିତ ମୂଲ୍ୟ | ଅର୍ଥ                                |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472       | ପ୍ରାରମ୍ଭିକ ଓ ଉପର MTU                |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB    | ସେସନ୍ ଓଣ୍ଡୋ                         |
| `path_max`                         | 32                | ପଥ ଉପର ସୀମା                         |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16         | ଡେଲେ ଓ ଫ୍ରିକ୍ୱେନ୍ସି-ହ୍ରାସ ଆକ୍ନୋ     |
| `keepalive` / `idle_timeout`       | 15 s / 60 s       | କିପ-ଆଲାଇଭ୍ ଓ ଆଇଡଲ୍ ସମୟ-ଅତିକ୍ରମ      |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0             | FEC ଗ୍ରୁପ୍ ଓ ପ୍ୟାରିଟି ପାକେଟ୍ ସଂଖ୍ୟା |
| `cc`                               | ନିର୍ଦ୍ଧାରିତ       | ପଥ ଚେପ୍ ଉପରୋକ୍ଷଣ ନିୟନ୍ତ୍ରଣ କନଫିଗ    |

## ପ୍ରଦର୍ଶନ ମୂଲ୍ୟାୟନ ବିବରଣୀ

${ ./bench/detail.md }
