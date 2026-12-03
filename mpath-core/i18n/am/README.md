# የብዙ-መስጠን ግጭት ማስተላለፊያ ፕሮቶኮል

`MpSession` ያልሆነ I/O የብዙ-መስጠን ግጭት ማስተላለፊያ ሁኔታ-ማኪን ነው፦ ጠያቂው የተቀበሉ ዳታግራሞችን ከ `Instant` ጋር ያቀርባል፣ ለላክ ዝግጁ ዳታግራሞችን ያውጣል። ማስቀራራይ፣ ለእያንዳንዱ መስጠን የተለየ ፓኬት ቁጥር ቦታ፣ የተፋጠነ መስጠን ምርጫ-ማጋገም፣ የስትሪም ስኬድሊንግ እና የዋህ ክትል ሁሉ በሁኔታ-ማኪን ውስጥ ተፈጽመዋል።

በአንድ ሲሽን በስትሪም መሰረት `Control` / `Highspeed` / `Smooth` ላኪያ ቻናሎችን ማምጫ ነው፣ እያንዳንዱ መስጠን ፈጠን እና ሸርሙ ሁለት የዋህ ክትል ቻናሎችን ያስቀጥላል፤ መስጠኖች ሊጨመሩ፣ ሊወድቁ፣ በአካባቢ ሊታደጉ እና እንደገና ሊገናኙ ይችላሉ፣ ለብዙ-ኔትካርድ፣ ለሮምንግ እና ለከጫው ግጭት ማስተላለፊያ ይጠቅማሉ።

ዋናው ክፍል የአሲንክሮኛስ ራን-ታይም ጥገኛ አይደለም። የመስመር ቅርጽ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ይጠቀማል፣ የዋህ አልጎሪዝም [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) ይጠቀማል፣ የአሲንክሮኛስ ኪኤኒ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) እና [hio](https://atomgit.com/net3/hio) ይመልከቱ።

## አፈጻጸም

${ ./bench/overview.md }

## መጠቀም እና ኢንተርፎስ

```rust
//! በሚሜሚ ሪ-ሎፕ ውህጅ ላይ ሁለት ያልሆነ ራን-ታይም `MpSession` ግጭቶችን ማቀናጸፍ እና ዳታ መቀያራሚያ ያሳይታል።

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // በዚህ ዙር ለላክ ዝግጁ ዳታግራሞችን አውጣ፣ ፓኬት በፓኬት ግጭቱ ላይ ማቅረብ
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

  // ሰርቪስ ሆስት ፖርት ቀድሞ ያዘጋጃል፣ ክላይንት በግራ በአድላዊነት የሰርቪስ መስጠን ያክላል
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // የበኩላት ማስቀራራይ፣ ሁለቱም `Active` ውስጥ እስኪገቡ ድረስ
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // ፈጠን ተስፋጮ ንዝረተ-ስትሪም ክፈት፣ ጻፍ ፍጠም
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // ግጭቱን ዳታ መለማመድ አስገኝ፣ ሙሉ ቅርጫ አውጣ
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

`new(role, cfg, local_port_li, now)` ሲሽን ይፈጥራል፤ `state`፣ `role`፣ `conv`፣ `is_active`፣ `is_closed`፣ `peer_caps`፣ `peer_mtu` የግንኙነት ሁኔታ ይጠይቃሉ።

የዳታ ገቢ ጫማ `on_datagram(path_id, &[u8], now)` እና ዜሮ-ሕተም `on_datagram_bytes(path_id, Bytes, now)` ናቸው፣ የመመለሻ ዋጋ የተፈቀረ ባይት ቁጥር ነው። የዳታ ውጫ `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` ነው፣ ወይም `TxSink` ላይ ያለውን `poll_transmit_into` በመጠቀም በአካባቢው ጠያቂ ቦጉፍ ፖል ውስጥ ጻፍ። `next_timer(now)` ቀጣዩ የሚፈጭ ክፍት ጊዜ ይመልሳል።

የስትሪም ኢንተርፎስ፦ `open_stream(class, ordered)` ስትሪም ይፈጥራል፣ `queue_send` / `queue_send_or_return` ይጻፋል፣ `finish_stream` ላኪያ ያብቃል፣ `poll_chunk` `Chunk { stream, data, fin }` ያውጣል፣ `set_stream_class` ለነቅተኛ ስትሪም በአካባቢው ቻናል ለቀያሊ ይችላል።

የሲሽን ደረጃ ያልተጠበቀ ዳታግራሞች በ `max_datagram_payload`፣ `queue_datagram` እና `poll_datagram` ይቆጣጠራሉ።

### የመስጠን አስተዳደር

`add_path` / `add_path_with_caps` / `add_path_with_meta` መስጠን ያጨምራሉ እና የመስጠን ቁጥር ይመልሳሉ። `add_path_with_meta` በአድራሻ ስድሰት መሰረት መጀመሪያ MTU እና የመፈተሻ ላይኛው ገደብ ይምረጣል፦ IPv4 ከ 1340 ባይት ጀምሮ ላይኛው 1472፣ IPv6 ከ 1200 ባይት ጀምሮ ላይኛው 1452፣ ግዙፍ ፍሬም እመጋት እስከ 8972 ይደርሳል። `MAY_FRAGMENT` ሲኖር ወደ ላይ መፈተሻ ይቀናጫል፤ የፍጥርፋራ ውጣት ሲደገፍ `on_path_emsgsize` ዜሮ RTT ላይኛውን ይጥቀሳል፣ ከዚያ በመሠረታዊ ደረጃ እና ቀድሞ ማቋቋሚያ ደረጃ ወደ ላይ ይፈትሻል። ትንሽ ፓኬቶች ትክክል ሲሆኑ ግን ትልቅ ፓኬቶች ቀጣይነት ሲጠፋ ጭለቆሽ ይቀራረባል፣ ወደ 1200 ተመልሶ በ 3፣ 8፣ 15፣ 30 ሰከንድ ማስገዳብ መፈተሻ ይደረጋል።

- `add_path_at` በአዲስ መስመር በአካባቢው ወደቀፈተውን ጫማ ይቀራረባል፣ የመስመር ፓኬት ቁጥር ሁኔታን ይጠብቃል።
- `retire_path` / `retire_stale_path` ይወሰኑ ወይም ረጅም ጊዜ ያልተጠበቀ መስጠን ይወድቃል፣ `free_path_slot_cnt` የተለቀቁ ጫማዎችን ይጠይቃል።
- `rebind_path` አድራሻ ሲቀየር ግጭቱን እንደገና ይገናኛል፣ `find_rebind_path` ሊገናኙ የሚችሉ መስጠኖችን ይፈልጋል።
- `on_path_lost` መስጠን ተጠፋለት ይመዝግባል፣ `drain_path` በተጓዩ ፓኬቶችን ሲቆም ይዋጥባል።
- `register_peer_addr` / `is_known_peer` ሊቀበሉ የሚችሉ የግጭት አድራሾችን ያስቀጥላሉ፣ `observed_addr` / `announce_observed_addr` የNAT ታዝዖ አድራሾችን ይፈትናሉ።

### ስትሪም፣ ዋህ እና ዳታግራሞች

`StreamClass` `Control`（ሲግናል እና አባክሮይ）、`Highspeed`（ፊት-ፊት ብሌች）እና `Smooth`（ኋላ እና ዝቅተኛ መዘጋጃ）ወደ ሶስት ይከፈላል፤ የስኬድሊንግ ቅደም-ሰዓት `Control > Highspeed > Smooth` ነው፣ `Smooth` የጎታ-ግሸጅ ዝቅተኛ ገደብ ይጠብቃል። `set_congestion_mode(mode, now)` ለሁሉም ያልተጠበቁ መስጠኖች `mpath-cc` ሁኔታ ይቀያይራል።

`PathState` `Probe`፣ `Active`፣ `Standby`፣ `Draining`፣ `Closed` ነው፣ `is_live` መስጠኑ ግን ወደፊት ዳታ ማሸጋገር መቻሉን ይወስናል። `CloseReason` ትክክለኛ ዕጣ፣ ጊዜ-ሽግገር፣ ብድሆ፣ ፕሮቶኮል ስህተት፣ ማቃብል፣ የቨርዡዝ ፈቃደ ፈሊጥ እና የሲሽን ፈቃደ ፈሊጥ ይለያያል።

### ታዝዖ

`stats()` `SessionStats` ይመልሳል፣ ሁኔታ፣ የሲሽን ቁጥር፣ የመስጠን ቁጥር፣ የነቅተኛ መስጠን ቁጥር፣ የመስኮት እና በጉዠ ላይ ባይቶች፣ የማስተላለፊያ ፍጥነት እና ፔሲንግ ፍጥነት፣ ዝቅተኛው `srtt`፣ ከፍተኛ የጥዳት ፍሳሽ፣ ዝቅተኛው የፓኬት ቆሻሽ መጠን፣ የተጋጭ ፓኬቶች ቁጥር፣ የቀባይ ቦጉፍ እና የገናኪያ ውህጅ ያካትታል።

`path_stat_into(&mut Vec<PathStat>)` ለእያንዳንዱ መስጠን ዘገይተኛ ማስታወስ ይሞላል፣ መስኮቶች `link_idx`፣ `slot`፣ `state`፣ `reliable`፣ `ipv6`፣ `remote`፣ `srtt_us`፣ `loss_ppm`፣ `cwnd`፣ `inflight`፣ `delivered`፣ `rx_byte`፣ `mtu` ያካትታሉ። `path_bind`፣ `path_mtu`፣ `path_srtt`፣ `path_delivered`፣ `path_rx_byte` ለገደፈ መጠን ጠያቂ ይሰጣሉ።

### የመስመር ቅርጽ እና FEC

`wire` ሞዱል 11 ባይት ገጣ-ገጥ፣ ሊገናኙ የሚችሉ ፍሬሞች፣ `AckFrame` / `SackRange`፣ `Hello` / `HelloAck`፣ `CloseReason` እና `PacketKind` ወዘተ ምድሮችን ያሳድራል፣ ከሲሽን ውጭ ፓኬቶችን ማቀናጸፍ ወይም ማረጋገጥ ይችላል።

`fec` ሞዱል `FecEncoder`፣ `FecDecoder` እና `FecParityFrame` ያሳድራል፣ ከሲሽን ውጭ የቁጥር-ግባ ዘፈቀረ-ማስተጋገም ይሰጣል፤ `MpConfig` ውስጥ `fec_group_len` እና `fec_parity_cnt` በሲሽን ውስጥ ያለውን ወጣብ መጠን ይቆጣጠራሉ።

### ማስተካከያ

| መስኮት                               | ወጣብ ዋጋ         | ትርጉም                       |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | መጀመሪያ እና ላይኛው MTU          |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | የሲሽን መስኮት                  |
| `path_max`                         | 32             | የመስጠን ላይኛው ገደብ             |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | የማረጋገጫ ፍሳሽ እና የብዛት መቀነስ    |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | ጥገና እና የከብብ ጊዜ-ሽግገር        |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | የFEC ገበያ እና የማረጋገጫ ፓኬት ቁጥር |
| `cc`                               | ወጣብ            | የመስጠን የዋህ ክትል ማስተካከል       |

## የአፈጻጸም ልኬት ዝርዝር

${ ./bench/detail.md }
