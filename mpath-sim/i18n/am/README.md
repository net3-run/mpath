# ወሳኝነት ያለው የመረብ እና NAT ማስመሰያ

`mpath-sim` የባለብዙ መንገድ ፕሮቶኮሎችን በሙሉ በማህደረ ትውስታ ውስጥ እንዲሰሩ ያደርጋል፦ ምናባዊ ሰዓት የተለዩ ክስተቶችን ወደፊት ያቀጥላል፣ የ9-ሁኔታ NAT ጌትዌይ ማገናኛዎችንና ማጣሪያዎችን ይወስናል፤ ሊንኮችም በቅንብር መሠረት መዘግየት፣ ፓኬጅ መጥፋትና ፍጥነት መገደብ ያስገባሉ። ተመሳሳይ ኮድ በሚሊሰከንዶች ውስጥ የብዙ ደቂቃዎችን WAN ሁኔታ ሊያጠናቅቅና ውጤቱም በተደጋጋሚ ሊገኝ ይችላል።

ይህ እውነተኛ የመረብ ካርድ አይያያዝም፣ ወይም ለአሲንክሮኒስ ሩጫ ጊዜ አይመረኮዝም፤ በ`SimWorld` ያለፍ በኩል ኖዶችን፣ ሶኬቶችን፣ ሊንኮችንና የፑንች ሆስቶችን በመጋለጥ ለአሃድ ፈተናዎችና ሪግሬሽን ጉዳዮች በቀጥታ እንዲነዳ ያስችላል።

## አጠቃቀም እና መገናኛዎች

```rust
//! በወሳኝነት ያለው ምናባዊ መረብ ውስጥ የእጅ መያዝን ሂደት ማጠናቀቅና አንድ ፍሰት መተላለፍን ያሳያል።

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // ቋሚ ዘር የፓኬጅ መጥፋትን፣ መዋዠቅንና የጊዜ ቅደም ተከተልን ሙሉ በሙሉ ሊደገም እንዲችል ያደርጋል።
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

  // ምናባዊ ሶኬትን ያያዙ፣ የአገልጋይውንም የህዝብ አድራሻ ያግኙ።
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ሁለቱም ወገኖች እጃቸውን እስኪያዙ ድረስ በየ2 ms ምናባዊ ጊዜ ያቀጥሉ።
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

  // አንድ ፍሰት ላኩ፣ በተቃራኒው ወገንም አንብቡት፤ በመጨረሻም FIN በመጨመር ያጠናቅቁ።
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
  println!("በምናባዊ ጊዜ {:?} {} ባይት ተቀብለናል", world.elapsed(), got.len());
  Ok(())
}
```

ሙሉውን ኮድ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) ላይ ያግኙ።

### `SimWorld`

`SimWorld::new(seed)` ሊቀዳደድ የሚችል የዓለም ሃንድል ይፈጥራል፤ ተመሳሳይ ዘርና የአሠራር ቅደም ተከተል ተመሳሳይ ውጤት ይሰጣሉ።

- `add_node` / `add_node_with_nat`፦ ኖድንና የNAT ባህሪን ይጨምራሉ፣ የኖድ መለያንም ይመልሳሉ።
- `bind_socket` / `bind_socket_with_mtu`፦ በኖድ ላይ ምናባዊ UDP ወይም TCP ሶኬት ያያዛሉ።
- `node_pub_addr`፦ ኖዱ በNAT ማገናኛ በኩል ያለውን የህዝብ አድራሻ ይወስዳል።
- `set_node_profile` / `set_socket_profile`፦ የሊንክ መለኪያዎችን ይቀይራሉ።
- `set_blackout` / `set_socket_blackout`፦ የሊንክ መቋረጥን ይመስላሉ።
- `rebind_nat`፦ ኖዱ የህዝብ IPውን እንዲቀይር ያደርጋል፤ ይህም የሮሚንግ ሁኔታዎችን ይሸፍናል።
- `node_stat`፦ የተሰበሰበውን የመላክና የመቀበል ብዛት፣ የፓኬጅ መጥፋትንና የECN መቆጠሪያዎችን ይነባል።
- `now` / `elapsed` / `advance_by` / `step`፦ ምናባዊ ጊዜን ወደፊት ያቀጥላሉ።
- `enable_pcap` / `take_pcap`፣ `enable_trace` / `take_trace`፦ የፓኬጅ መያዝንና የእያንዳንዱን ፓኬጅ ራስ መስመርን ይቀርጻሉ።

### `LinkProfile`

የአንድ አቅጣጫ ሊንክን አካላዊና የአገልግሎት አቅራቢ ባህሪያት ይገልጻል፤ መነሻ እሴቱም 20 ms የሆነ ንጹሕ ሊንክ ነው፦

- `prop_delay`፣ `jitter`፦ የመስፋፋት መዘግየትና ለውድ የሆነ መዋዠቅ።
- `bw_bps`፣ `queue_byte_cap`፦ የDropTail የቀለበት ጠርዝ ባንድዊድዝና የቅጥ
- `policer_bps`、`policer_burst_byte`、`policer_peak_bps`、`policer_peak_burst_byte`、`policer_ecn`፦ የአንድ ፍጥነት ወይም የሁለት ፍጥነት የታህኒት ባርሴል፤ ፓኬጆችን ማጥፋት ወይም ECN ማሳየት ይችላል።
- `loss_ppm`、`ge_enter_ppm`、`ge_stay_ppm`፦ ራሱን የቻለ የፓኬጅ መጥፋትና የGilbert-Elliott ድንገተኛ የፓኬጅ መጥፋት።
- `reorder_ppm`、`reorder_delay`、`heavy_tail_ppm`、`heavy_tail_delay`፦ የመደራጀት መዛባትና የከባድ ጭራ የዘግየት ጫፍ።
- `ack_compress_span`፦ ትናንሽ ACKዎችን ማዋሃድ።
- `blackout`、`block_udp`、`mtu`፦ የግንኙነት መቋረጥ፣ UDPን ብቻ መከለልና የመንገድ MTU ጥቁር ጉድጓድ።
- `codel_target`、`codel_interval`、`codel_ecn`፦ የCoDel ንቁ የወረፋ አስተዳደር።
- `tcp_rto`፦ የተረጋገጠ TCP ተሸካሚ ክፍል ከጠፋ በኋላ ለዳግም ልኬት የሚጠብቀው ጊዜ።

`SimLinkStat` በእያንዳንዱ አቅጣጫ የተላኩና የተቀበሉ ባይቶች/ፓኬጆች ብዛት፣ እንዲሁም እንደ የዘፈቀደ፣ ወረፋ፣ ታህኒት ባርሴል፣ NAT፣ MTU፣ CoDel፣ ጥቁር ጉድጓድ ያሉ የፓኬጅ መጥፋት ምክንያቶችንና የECN ምልክቶችን፣ የTCP ዳግም ልኬት ብዛትን ያጠቃልላል።

### `SimNat`

`SimNat` በ`NatType` መሠረት የሚያስተላልፍ እውነተኛ ሁኔታ ያለው ጌትዌይ ነው፦ ለኮኒካል NAT ከመገናኛ ነጻ የሆነ ማጣቀሻ ይጠብቃል፤ ለሲሜትሪክ NAT በዒላማ ቱፕል መሠረት ፖርት ይመድባል፤ እንዲሁም ከመገናኛ ነጻ፣ ከአድራሻ ጋር የተያያዘና ከፖርት ጋር የተያያዘ የገቢ ማጣሪያ ለየብቻ ያስፈጽማል። `with_port_range` የማጣቀሻ ፖርት ቦታን ማጥበብ ወይም ማስፋት ይችላል፤ ይህም ጠንካራ ሲሜትሪክ ሁኔታዎችን ለመፍጠር ያገለግላል።

### ክፍለ ጊዜን ማንቀሳቀስ

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`፦ የአንድ ጥንድ ክፍለ ጊዜ መላክና መቀበል እንዲሁም ታይመሮችን ወደፊት ይገፋል።
- `drive_flow_li(world, flow_li, step)`፦ ብዙ የ`SimFlow` ቡድኖችን በአንድ ጊዜ ወደፊት ይገፋል፤ ሁሉም አንድ የተጨናነቀ ኖድ ይጋራሉ።
- `run_pair(world, future_a, future_b, max_sim_dur)`፦ በምናባዊ ጊዜ ላይ ሁለት futureዎችን በአንድ ጊዜ ይፈትሻል፤ እንደ ቀዳዳ መፍጠር ላሉ አሲንክሮናዊ ሂደቶች ተስማሚ ነው።

### ቀዳዳ መፍጠርና ማስተላለፍ

`world.host(node_id)` `SimPunchHost`ን ይመልሳል፤ `mpath_punch::PunchHost`ን ያፈጻጽማል፣ በዚህም እውነተኛ የቀዳዳ መፍጠር ስትራቴጂዎች በሚምሌሽን ኖዶች ላይ ሊሠሩ ይችላሉ። `SimControlPair::new(world, ep_a, ep_b, one_way)` የመስፋፋት ዘግየት ያለው የቁጥጥር ቻናል ጥንድ ይፈጥራል፤ እንዲሁም `ControlChannel`ንና `PunchSignal`ን ያፈጻጽማል።

`RelayLink::new(inner, relay_addr, peer_addr, channel)` በማንኛውም ላይንክ ላይ 4 ባይት የ`ChannelData` ራስ ይጨምራል፤ የማስተላለፊያ ትራፊክንም በቻናል መሠረት ይጠቀምበታል፤ `RelayQueue::push_drop_oldest`ና `PushOutcome` ውሱን ወረፋና የማስወገድ ስትራቴጂን ይሰጣሉ፤ `ChannelDataHdr` ደግሞ የራስ ኮድ ማዋቀርና ማስወገድን ይቆጣጠራል።

### ፓኬጅ መያዝና መከታተል

`PcapWriter` በlibpcap ቅርጽ ሊጽፍ ይችላል፤ ይህም በWireshark ለመመርመር ምቹ ነው፤ `SimPacketTrace` ለእያንዳንዱ የተላከ መልእክት ኖድ፣ የፓኬጅ ዓይነት፣ ተከታታይ ቁጥርና ርዝመት ይመዘግባል፤ ይህም ወጪንና የFEC መጠንን ለማረጋገጥ ያገለግላል።

### ተዛማጅ crateዎች

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：የሚፈተነው sans-I/O ሳሌን።
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：የግንኙነትና የቡፈር አብስትራክሽን።
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：የNAT ዓይነት ትርጓሜ።
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：በሞክ ሆስት ላይ የፋኖሊ ስትራቴጂን ማስኬድ።
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：የተመሳሳይ ሳሌን በእውነተኛ ራን-ታይም ላይ ትግበራ።
