# hio ላይ የተመሠረተ የብዙ-መንገድ ማስተላለፊያ አስተጋጣሚ ግጽ

`mpath-hio` ሳንስ-I/O የ[mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) ክስተቶችን ከ[hio](https://atomgit.com/net3/hio) ራነታይም ጋር ይገናኛል።

አንድ ሪአክተር ተግባር የክስተት ሁኔታን ይይዛል፣ ብዙ መላኪያ/ተቀባይ ተግባራት የታችኛውን መስመር ይነቁ። በጂ-ስሪተዎች ላይ ያሉ ጫጭቆች የተጠበቀ ማንጠቃታሽ ቅጣት በመጠቀም ከሪአክተር ጋር ይገናኛሉ። ይህ ክራት አስተጋጣሚ ብቻ ነው፦ ሽጁ-ኮፒ ገጸ ማከማቻ፣ UDP/TCP አጓጭቶች፣ የጋራ ፖርት ብዙ-መንገድ ድግግሞጅፍ እና ጭንቀት አቅራቢ፤ hio ራነታይምን እና ክፍፍሉን እንደገና አይፈጥርም።

## ፕርፎርማንስ ማወዳደር

${ ./bench/overview.md }

## አጠቃቀም እና መገናኛ

```rust
//! በ hio ራነታይም ላይ ሁለት-መስመር UDP ብዙ-መንገድ ክስተት መገንባት እና ሁሉም-አንድ ፍሰት መተላለፍ ያሳያል።

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // አገልጋዩ በፖርት 0 ላይ ሁለት UDP መስመሮችን ያጣብቃል፤ accept ከተጠናቀቀ በኋላ እውነተኛ ፖርት ይይዛል
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // ጫጭቦ በማዕከላዊ አድራሻ ላይ ሁለት መስመሮችን ያጣብቃል፣ በአገልጋይ ሁነታዊ አድራሻ ስሜትሪክ ሁለት መንገዶችን ይፈጥራል
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // አንድ ቅድመ-ቅድም ፈጣን ፍሰት ይክፈታል፣ ከመላኪያ በኋላ ገና FIN ጋር የጽሕፈት አቅጣጫ ይዘጋል
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("{} ባት ተቀባ", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

ሙሉ ኮድ በ[examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) ይገኛል።

### `SlabPage` እና `LocalSlabPool`

`SlabPage` ከጂ-ስሪተዊ አሬና የሚመጣ ጣልቃፊ ገጽ ነው፣ `SLAB_CAP` 2 KiB ነው። `mpath_link::OwnedBuf`ን ያስከትላል፣ በዋና-ነጥብ ማሳያ የተከፋፈለ ስፋትን ይመዘግባል፦

- `clear` / `copy_from` / `try_copy_from`፦ ተመሳሳይን የማስታወያ ስፋት በማጠቃቀም ይዘትን ዳግም ይጽፋል።
- `reserve_head` / `advance` / `unadvance`፦ በመስመር ላይ በቦታው ላይ ራዕይ ማጣፋት/መውረድ፣ ክብደትን አያንቀሳቀስም።
- `prepare_for_rx` / `prepare_len`፦ ከመቀበል በፊት ርዝመትን እና ሊጻፍ-ሚችል ወሰንን ያዘጋጃል።

`LocalSlabPool::new(prealloc)` አሬናውን በቅድሚያ ያስገዝያል፣ `take` የሠሪ ደረጃ ገጽ ይወስዳል፣ `take_for(cap)` `cap`ን ለማኖር የሚበቃውን ትንሹ ገጽ ይወስዳል፣ `SlabPage` ከ`Drop` ጋር ወዲያውኑ ወደ ጋሪው ይመለሳል፣ `trim_idle_rss` በመኖሪያ ጊዜ የፊዚካል ገጾችን ወደ ሥርዓቱ ይመልሳል።

### UDP እና TCP አጓጭቶች

`HioUdpLink` የተስተካከለ UDP ሶኬትን ያከፋፍላል፣ `AsyncLink<SlabPage>`ን ያስከትላል፦

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`፦ ባለሙያ ሶኬት ወይም ተከታታይ ፖርት ማከማቻ።
- `bind_reuse_port`፦ ብዙ-ኮር ወርኬሮች ተመሳሳይ ፖርትን ለመጋራት፣ በኬርኔል በፍሰት ተከፋፈል።
- በመገንባት ወቅት GSO እና Linux `UDP_GRO`ን ይመርም፤ `with_mtu` የተመዘገበ መንገድ MTUን ይገልጥ።
- `set_ttl` IPv4 TTL ወይም IPv6 ንግግ ግምትን ያስገባል፣ `set_ecn` የወጪ ECN ምልክትን ይቀይራል።

`TcpLink` `[u16_be ርዝመት | ጭነት]` የሚለውን የፍሬም ስጪጭት ያለውን ተረጋጋ ፍሰት ይሰጣል፣ `LinkCaps::RELIABLE_STREAM`ን ይገልጻል፤ በ2 ባይት የተቀመጠ መግርጃ ክፍል ከዜሮ-ኮፒ `BytesMut` የተስፋፋ ቅርጫት አማካኝነት ለፍሬም ማስተላለፍና ማቀበል ይደግፋል (በተጨማሪም ቁጥጥር ለሚደረግበት `BytesMut` ፍሬም በቀጥታ የሚቆረጥ `recv_frame_bytes_mut` ይሰጣል)። `connect` ግንኙነትን ይገንባል፣ `connect_reuse` እና `sim_open_reuse` የTCPን በአንድ ጊዜ መክፈት ይደግፋሉ፣ `TcpListener::bind` እና `accept` ግንኙነቶችን ይቀበላሉ። `TcpError` እና `TcpResult` ስህተቶችን ያጠቃልላሉ።

### `HioMpConn` እና `HioMpListener`

`HioMpConn` አንድ-ክስተት ግንኙነት ቅጣት ነው፣ የታችኛው ሪአክተር እስከ መዝጊያ ድረስ ይቀጥላል፦

- `connect(link_li, peer_addr_li, cfg)`፦ ጫጭቦ ይደውላል፣ መንገዶች በ`(link, peer_addr)` ጥንድ-ጥንድ ይገነባሉ።
- `listen(link_li, cfg)`፦ አገልጋይ በተጣባመ መስመር ላይ ክስተት ይፈጥራል።
- `from_punched(role, path_li, cfg)`፦ ከጭንቀት የተገኘውን `PunchedPath` በቀጥታ ይጠቀማል፣ ስርዓተ-አድራሻ እና መርሃ-አድራሻ አንድ-ለ-አንድ ተመጣጣኝነትን ይጠበቃል።
- `handle()`፦ ጂ-ስሪተዊ ወርኬር ላይ `&MpShardHandle`ን ይገኛል።
- `local_addr_li()`፦ የታችኛው መስመር የመጣበቂያ አድራሻ።
- `path_adder()` / `add_punched_path` / `add_punched_path_li`፦ ወደ በሥራ ላይ ያለ ክስተት በቅጅ-ጊዜ መንገድ ማገናኘት።
- `path_delivered_li()` / `path_rx_byte_li()`፦ በየመንገዱ የተጠቃሉ acked / RX ባት ተደጋጋ።
- `telemetry()`፦ ያል-ይቆጣጠር telemetry የማነብ ቅጣት።
- `into_handle()`፦ ቅጣቱን ይጠፋል፣ `MpShardHandle`ን ወደ ሌላ ጂ-ስሪት ለማንቀሳቀስ ይወስዳል።

`HioMpListener::plan(addr, port_cnt, cfg)` የመጣበቂያ ፈተናን ብቻ ይመዘግባል፣ `accept` ሲቆይ በ hio ራነታይም ውስጥ ፖርትን ያጣብቃል እና የአገልጋይ `HioMpConn<HioUdpLink>`ን ይመልሳል፤ `plan_addr_li` ተመራጭ አድራሻን ጣልቃፊ ይጠቀማል።

### የጋራ ክስተት ቅጣት `MpSessionHandle`

`HioMpConn` እና `MuxSessionHandle` ይሁብ `MpSessionHandle`ን በ`Deref` ይጠቀማሉ፣ ፍሰት፣ ዳታግሬም፣ ጥምዝ እና ስታትስ ሜቶዶች አንድ ጊዜ ብቻ ይፈጸማሉ፦

- `open_stream` / `send` / `recv`፦ አላማከን ፍሰት።
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`፦ ያልተረጋገጠ ዳታግሬም።
- `close`፦ ርግብ-መዝጊያ።
- `wait_established` / `is_established`፦ ጥምዝ ማጠናቀቅ ማታገብረት ወይም ማጥያጠር።
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`፦ ስታትስቲክስ እና የመንገድ ቅጽ-ቅጅ።
- `handle()`፦ `MpShardHandle`ን ይገኛል።

### `MpShardHandle`

በብዙ-ኮር ኮሮጂን እና ሪአክተር መካከል የተጠበቀ ቅጣት፣ `send` / `recv` / `try_send` / `try_recv`፣ `open_stream`፣ `set_stream_class`፣ `switch_cc`፣ ዳታግሬም ማስተላለፊያ/መቀበያ እና `close`ን ይደግፋል። `Rc<RefCell<_>>` የክስተት ሁኔታን ከሪአክተር ጂ-ስሪት ውጪ ማስፈጸምን ይከላከላል።

### `HioMpMux` እና `MuxSessionHandle`

`HioMpMux` በተሸፈነ ክስተት ID በመጠቀም የጋራ UDP ፖርትን እና አንድ TCP የመቀበያ ፖርትን ይጣልቃፋል፦

- `new(udp_li, tcp_listener_li)`፦ አንድ-ጂ-ስሪት ብዙ-መንገድ ድግግሞጅፍርን ይነቃል።
- `register(key, cfg)`፦ በ`ObfsKey` ክስተትን ይመዘግባል፣ `MuxSessionHandle`ን ይመልሳል።
- `attach_udp_link` / `attach_tcp_link`፦ ሮም-ወይ-ምለስ አጓጭታን ወደ ያለው ክስተት ይጨምራል።
- `unregister`፣ `has_session`፣ `session_cnt`፣ `udp_addr_li`፣ `udp_port_li`፣ `tcp_port_li`፦ የአስተዳደር-ገጽ ጠያቂዎች።
- `send_punch`፦ ከየጋራ UDP ሶኬት ተሸፍኖ የጭንቀት ተመሳሳይ ጥልፍ ይልከታል።
- `dial_mux_tcp`፦ ወደ ተባባሪ የጋራ TCP የመቀበያ ፖርት ይደውላል እና ማረጋገጫን ያጠናቅቃል።

`MuxSessionHandle` በ`HioMpMux` ውስጥ የተመዘገበ አንድ-ክስተት ቅጣት ነው፦

- `session_id()`፦ የተመዘገበ ክስተት ቁጥር።
- `path_cnt()`፦ በድግግሞጅፍር በኩል የተመዘገበው አሁን የመንገድ ብዛት።
- ገጽ-አብቃው ፍሰት፣ ዳታግሬም፣ ጥምዝ እና ስታትስቲክስ ሜቶዶች `MpSessionHandle`ን በ`Deref` ይጠቀማሉ።

`mux_driver_cfg`፣ `mux_runtime_builder` እና `tcp_rx_cap` የአገልጋይ-ጎን የተመጫፈኙ ንድፈ-ሐሳብ ይስጡ።

### ጭንቀት አቅራቢ

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) `PunchHost`ን ያስከትላል፣ UDP ጣብቆች፣ ፖርት ማከማቻ፣ TCP ተመሳሳይ-ክፍት፣ ቁመት እና ሰዓትን ያቀርባል፣ ጭንቀት ዘዴዎች በእውነተኛ ሶኬት ላይ በቀጥታ እንዲሠሩ ያስችላል።

`ObfsPunchHost::new(key, dir_client)` በላዩ ተጨማሪ የ[mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ግድፍ ይጨምራል፣ ሁሉም ጭንቀት ዘዴዎች በተሸፈነ መስመር ላይ በማይጠቁ ቀላል ሁኔታ እንዲሠሩ ያደርጋል፤ `new_aead256` አቅጣጫዊ AES-256-GCM ቁልፍን ይጠቀማል።

### ተዋወዳዪ ክራት

- [hio](https://atomgit.com/net3/hio)፦ የታችኛው የተጠናቀቀ-መሠረት አሲንክሮኒስ ራነታይም እና ሶኬት።
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)፦ ብዙ-መንገድ ፕሮቶኮል ሁኔታ-ማዕከል።
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)፦ መስመር ማሳያ እና ቆሽጥ ትሬት።
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)፦ ማጸበር እና AEAD ግድፍ።
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)፦ ጭንቀት ዘዴዎች እና ስምምነት።

## ፕርፎርማንስ ፍተሻ ዝርዝር

${ ./bench/detail.md }
