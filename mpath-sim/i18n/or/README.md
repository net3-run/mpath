# ନିର୍ଦ୍ଧାରିତ ନେଟୱର୍କ ଓ NAT ସିମୁଲେଟର

`mpath-sim` ବହୁ-ପଥ ପ୍ରୋଟୋକଲ୍‌କୁ ସମ୍ପୂର୍ଣ୍ଣ ମେମୋରିରେ ଚଳାଏ: ଭର୍ଚୁଆଲ୍ ଘଣ୍ଟା ଡିସ୍କ୍ରିଟ୍ ଘଟଣାଗୁଡ଼ିକୁ ଆଗକୁ ବଢ଼ାଏ, 9-ଅବସ୍ଥାବିଶିଷ୍ଟ NAT ଗେଟୱେ ମ୍ୟାପିଂ ଓ ଫିଲ୍ଟରିଂ ନିର୍ଣ୍ଣୟ କରେ, ଏବଂ ଲିଙ୍କ୍‌ଗୁଡ଼ିକ କନଫିଗରେସନ୍ ଅନୁସାରେ ବିଳମ୍ବ, ପ୍ୟାକେଟ୍ କ୍ଷୟ ଓ ଗତି ସୀମା ଲାଗୁ କରେ। ସମାନ କୋଡ୍‌ରେ ମିଲିସେକେଣ୍ଡ ମଧ୍ୟରେ ମିନିଟ୍-ସ୍ତରୀୟ WAN ପରିଦୃଶ୍ୟ ଚଳାଇହେବ ଏବଂ ଫଳାଫଳ ପୁନରୁତ୍ପାଦନଯୋଗ୍ୟ ରହିବ।

ଏହା ବାସ୍ତବ ନେଟୱର୍କ କାର୍ଡ ସହ ବନ୍ଧାଯାଏ ନାହିଁ ଏବଂ ଅସିଙ୍କ୍ରୋନସ୍ ରନ୍‌ଟାଇମ୍ ଉପରେ ନିର୍ଭର କରେ ନାହିଁ। `SimWorld` ମାଧ୍ୟମରେ ନୋଡ୍, socket, ଲିଙ୍କ୍ ଓ ପଞ୍ଚିଂ ହୋଷ୍ଟ୍‌ଗୁଡ଼ିକୁ ଉପଲବ୍ଧ କରାଇ, ୟୁନିଟ୍ ଟେଷ୍ଟ ଓ ରିଗ୍ରେସନ୍ କେସ୍‌ଗୁଡ଼ିକ ସିଧାସଳଖ ଏହାକୁ ଚଳାଇପାରନ୍ତି।

## ବ୍ୟବହାର ଓ ଇଣ୍ଟରଫେସ୍

```rust
//! ନିର୍ଦ୍ଧାରିତ ଭର୍ଚୁଆଲ୍ ନେଟୱର୍କରେ ହ୍ୟାଣ୍ଡଶେକ୍ ସମ୍ପୂର୍ଣ୍ଣ କରି ଏକ ଫ୍ଲୋ ପ୍ରେଷଣ କରିବାର ଉଦାହରଣ।

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // ସ୍ଥିର ସିଡ୍ ପ୍ୟାକେଟ୍ କ୍ଷୟ, ଜିଟର୍ ଓ ସମୟକ୍ରମକୁ ସମ୍ପୂର୍ଣ୍ଣ ପୁନରୁତ୍ପାଦନଯୋଗ୍ୟ କରେ
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // ଭର୍ଚୁଆଲ୍ socket ବାଇଣ୍ଡ କରନ୍ତୁ ଏବଂ ସର୍ଭର୍‌ର ସାର୍ବଜନୀନ ଠିକଣା ପ୍ରାପ୍ତ କରନ୍ତୁ
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ପ୍ରତିଥର 2 ms ଭର୍ଚୁଆଲ୍ ସମୟ ଆଗକୁ ବଢ଼ାଅ, ଉଭୟ ପକ୍ଷର ହ୍ୟାଣ୍ଡଶେକ୍ ସମ୍ପୂର୍ଣ୍ଣ ହେବା ପର୍ଯ୍ୟନ୍ତ
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // ଏକ ଫ୍ଲୋ ପଠାନ୍ତୁ ଓ ଅନ୍ୟ ପାର୍ଶ୍ୱରେ ପଢ଼ନ୍ତୁ, ଶେଷରେ FIN ସହ ଶେଷ କରନ୍ତୁ
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("ଭର୍ଚୁଆଲ୍ ସମୟ {:?} ରେ {} ବାଇଟ୍ ପ୍ରାପ୍ତ ହେଲା", world.elapsed(), got.len());
  Ok(())
}
```

ସମ୍ପୂର୍ଣ୍ଣ କୋଡ୍ ପାଇଁ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) ଦେଖନ୍ତୁ।

### `SimWorld`

`SimWorld::new(seed)` ଏକ କ୍ଲୋନ୍ କରିହେବା ବିଶ୍ୱ ହ୍ୟାଣ୍ଡଲ୍ ସୃଷ୍ଟି କରେ; ସମାନ ସିଡ୍ ଓ ପ୍ରଚାଳନା କ୍ରମ ସମାନ ଫଳାଫଳ ଦେବ।

- `add_node` / `add_node_with_nat`: ନୋଡ୍ ଓ NAT ଆଚରଣ ଯୋଡ଼େ ଏବଂ ନୋଡ୍ ID ଫେରାଏ।
- `bind_socket` / `bind_socket_with_mtu`: ନୋଡ୍‌ରେ ଭର୍ଚୁଆଲ୍ UDP କିମ୍ବା TCP socket ବାଇଣ୍ଡ କରେ।
- `node_pub_addr`: NAT ମ୍ୟାପିଂ ପରେ ନୋଡ୍‌ର ସାର୍ବଜନୀନ ଠିକଣା ନିଏ।
- `set_node_profile` / `set_socket_profile`: ଲିଙ୍କ୍ ପ୍ରୋଫାଇଲ୍‌ଗୁଡ଼ିକୁ ବଦଳାଏ।
- `set_blackout` / `set_socket_blackout`: ଲିଙ୍କ୍ ବିଚ୍ଛେଦ ଅନୁକରଣ କରେ।
- `rebind_nat`: ନୋଡ୍‌ର ସାର୍ବଜନୀନ IP ବଦଳାଇ ରୋମିଂ ପରିଦୃଶ୍ୟ ଅନୁକରଣ କରେ।
- `node_stat`: ସଞ୍ଚିତ ପଠନ-ଗ୍ରହଣ, ପ୍ୟାକେଟ୍ କ୍ଷୟ ଓ ECN ଗଣନା ପଢ଼େ।
- `now` / `elapsed` / `advance_by` / `step`: ଭର୍ଚୁଆଲ୍ ସମୟକୁ ଆଗକୁ ବଢ଼ାଏ।
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: ପ୍ୟାକେଟ୍ କ୍ୟାପ୍ଚର୍ ଓ ପ୍ୟାକେଟ୍-ସ୍ତରୀୟ ହେଡର୍ ଟ୍ରେସ୍।

### `LinkProfile`

ଏକ ଦିଗମୁଖୀ ଲିଙ୍କ୍‌ର ଭୌତିକ ଓ ଅପରେଟର୍ ବୈଶିଷ୍ଟ୍ୟ ବର୍ଣ୍ଣନା କରେ; ଡିଫଲ୍ଟ ମୂଲ୍ୟ ହେଉଛି 20 ms ବିଳମ୍ବବିଶିଷ୍ଟ ଏକ ସଫା ଲିଙ୍କ୍:

- `prop_delay`, `jitter`: ପ୍ରସାରଣ ବିଳମ୍ବ ଓ ସମାନ ଭାବେ ବଣ୍ଟିତ ଜିଟର୍।
- `bw_bps`, `queue_byte_cap`: DropTail ବଟଲନେକ୍ ବ୍ୟାଣ୍ଡୱିଡ୍ଥ ଓ କ୍ୟୁ ସର୍ବାଧିକ ଆକାର।
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: ଏକକ-କିମ୍ବା ଦ୍ୱି-ହାର ଟୋକେନ୍ ବକେଟ୍; ପ୍ୟାକେଟ୍ କ୍ଷୟ କିମ୍ବା ECN ମାର୍କିଂ କରିପାରେ।
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: ସ୍ୱାଧୀନ ପ୍ୟାକେଟ୍ କ୍ଷୟ ଓ Gilbert-Elliott ବର୍ଷ୍ଟ୍ କ୍ଷୟ।
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: ଅନୁକ୍ରମ ବିସ୍ଥାପନ ଓ ହେଭି-ଟେଲ୍ ସମୟ ଶିଖର।
- `ack_compress_span`: ଛୋଟ ACKଗୁଡ଼ିକୁ ଏକତ୍ର କରେ।
- `blackout`, `block_udp`, `mtu`: ଲିଙ୍କ୍ ବିଚ୍ଛେଦ, କେବଳ UDP ଅବରୋଧ, ପାଥ୍ MTU ବ୍ଲାକ୍ ହୋଲ୍।
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel ସକ୍ରିୟ କ୍ୟୁ ପରିଚାଳନା।
- `tcp_rto`: ବିଶ୍ୱସନୀୟ TCP ଟ୍ରାନ୍ସପୋର୍ଟରେ ପ୍ୟାକେଟ୍ କ୍ଷୟ ପରେ ପୁନଃପ୍ରେଷଣ ପାଇଁ ଅପେକ୍ଷା ସମୟ।

`SimLinkStat` ପ୍ରତ୍ୟେକ ଦିଗରେ ପଠାଯାଇଥିବା ଓ ଗ୍ରହଣ କରାଯାଇଥିବା ବାଇଟ୍/ପ୍ୟାକେଟ୍ ସଂଖ୍ୟା, ଏବଂ ଯାଦୃଚ୍ଛିକ, କ୍ୟୁ, ଟୋକେନ୍ ବକେଟ୍, NAT, MTU, CoDel, ବ୍ଲାକ୍ ହୋଲ୍ ଇତ୍ୟାଦି କାରଣରୁ ହୋଇଥିବା କ୍ଷୟ, ECN ମାର୍କ୍ ଓ TCP ପୁନଃପ୍ରେଷଣ ସଂଖ୍ୟାକୁ ସଂକ୍ଷେପ କରେ।

### `SimNat`

`SimNat` ହେଉଛି `NatType` ଅନୁସାରେ ରାଉଟିଂ କରୁଥିବା ଏକ ବାସ୍ତବ ଅବସ୍ଥା-ଆଧାରିତ ଗେଟୱେ: କୋନିକ୍ NAT ପାଇଁ ଏଣ୍ଡପଏଣ୍ଟ-ସ୍ୱାଧୀନ ମ୍ୟାପିଂ ରଖେ, ସିମେଟ୍ରିକ୍ NAT ପାଇଁ ଲକ୍ଷ୍ୟ ଟୁପଲ୍ ଅନୁସାରେ ପୋର୍ଟ ବଣ୍ଟନ କରେ, ଏବଂ ଯଥାକ୍ରମେ ଏଣ୍ଡପଏଣ୍ଟ-ସ୍ୱାଧୀନ, ଠିକଣା-ସମ୍ବନ୍ଧିତ ଓ ପୋର୍ଟ-ସମ୍ବନ୍ଧିତ ଇନ୍‌ବାଉଣ୍ଡ ଫିଲ୍ଟରିଂ କାର୍ଯ୍ୟାନ୍ୱୟନ କରେ। `with_port_range` ମ୍ୟାପିଂ ପୋର୍ଟ ସ୍ପେସ୍‌କୁ ସଂକୁଚିତ କିମ୍ବା ବିସ୍ତାର କରି କଠୋର ସିମେଟ୍ରିକ୍ ପରିଦୃଶ୍ୟ ସୃଷ୍ଟି କରିପାରେ।

### ସେସନ୍ ଚଳାୟନ

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: ଏକ ସେସନ୍ ଯୁଗଳର ପଠନ-ଗ୍ରହଣ ଓ ଟାଇମର୍‌ଗୁଡ଼ିକୁ ଆଗକୁ ବଢ଼ାଏ।
- `drive_flow_li(world, flow_li, step)`: ସମାନ ବଟଲନେକ୍ ନୋଡ୍‌କୁ ସେୟାର୍ କରୁଥିବା ଏକାଧିକ `SimFlow` ଗୁଚ୍ଛକୁ ଏକାସାଙ୍ଗେ ଆଗକୁ ବଢ଼ାଏ।
- `run_pair(world, future_a, future_b, max_sim_dur)`: ଭର୍ଚୁଆଲ୍ ସମୟରେ ଦୁଇଟି futureକୁ ସମାନ୍ତରାଳ ଭାବେ ପୋଲ୍ କରେ; ପଞ୍ଚିଂ ଭଳି ଅସିଙ୍କ୍ରୋନସ୍ ପ୍ରକ୍ରିୟା ପାଇଁ ଉପଯୁକ୍ତ।

### ପଞ୍ଚିଂ ଓ ରିଲେ

`world.host(node_id)` ଏକ `SimPunchHost` ଫେରାଏ, ଯାହା `mpath_punch::PunchHost` କାର୍ଯ୍ୟାନ୍ୱୟନ କରେ ଏବଂ ବାସ୍ତବ ପଞ୍ଚିଂ ରଣନୀତିକୁ ଅନୁକରଣ ନୋଡ୍‌ରେ ଚଳାଇବାକୁ ସକ୍ଷମ କରେ। `SimControlPair::new(world, ep_a, ep_b, one_way)` ପ୍ରସାରଣ ବିଳମ୍ବଯୁକ୍ତ ଏକ ନିୟନ୍ତ୍ରଣ ଚ୍ୟାନେଲ୍ ଯୁଗଳ ସୃଷ୍ଟି କରେ ଏବଂ `ControlChannel` ଓ `PunchSignal` ଉଭୟକୁ କାର୍ଯ୍ୟାନ୍ୱୟନ କରେ।

`RelayLink::new(inner, relay_addr, peer_addr, channel)` ଯେକୌଣସି ଲିଙ୍କ୍‌ରେ 4 ବାଇଟ୍ `ChannelData` ହେଡର୍ ଯୋଡ଼େ ଏବଂ ଚ୍ୟାନେଲ୍ ଅନୁସାରେ ରିଲେ ଟ୍ରାଫିକ୍‌କୁ ମଲ୍ଟିପ୍ଲେକ୍ସ କରେ; `RelayQueue::push_drop_oldest` ଓ `PushOutcome` ସୀମିତ କ୍ୟୁ ଓ ଡ୍ରପ୍ ରଣନୀତି ପ୍ରଦାନ କରେ, ଏବଂ `ChannelDataHdr` ହେଡର୍ ଏନ୍‌କୋଡିଂ ଓ ଡିକୋଡିଂ ସମ୍ଭାଳେ।

### ପ୍ୟାକେଟ୍ କ୍ୟାପ୍ଚର୍ ଓ ଟ୍ରେସ୍

`PcapWriter` libpcap ଫର୍ମାଟ୍‌ରେ ଡାଟା ଲେଖିପାରେ, ଯାହା Wireshark ଦ୍ୱାରା ପରୀକ୍ଷା କରିବାକୁ ସହଜ କରେ; `SimPacketTrace` ପ୍ରତ୍ୟେକ ପଠାଯାଇଥିବା ପେମେଣ୍ଟର ନୋଡ୍, ପ୍ୟାକେଟ୍ ପ୍ରକାର, ସିକ୍ୱେନ୍ସ ନମ୍ବର ଓ ଲମ୍ବ ରେକର୍ଡ କରେ, ଯାହା ଅଭିଜ୍ଞପ୍ତି ଓ FEC ଅନୁପାତ ଯାଞ୍ଚ ପାଇଁ ବ୍ୟବହୃତ ହୁଏ।

### ସମ୍ପୃକ୍ତ crateଗୁଡ଼ିକ

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：ପରୀକ୍ଷାଧୀନ sans-I/O ସେସନ୍।
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：ଲିଙ୍କ୍ ଓ ବଫର୍ ଅବସ୍ଥାରଣ।
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT ପ୍ରକାର ସଂଜ୍ଞା।
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：ଅନୁକରଣ ହୋଷ୍ଟରେ ପଞ୍ଚିଂ ରଣନୀତି ଚଳାଇବା।
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：ସମାନ ସେସନ୍‌ର ବାସ୍ତବ ରନ୍‌ଟାଇମ୍‌ରେ କାର୍ଯ୍ୟାନ୍ୱୟନ।
