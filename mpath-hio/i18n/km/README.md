# ជាន់សម្របការដឹកជញ្ជូន multi-path ផ្អែកលើ hio

`mpath-hio` ភ្ជាប់សំណាង sans-I/O របស់ [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) ទៅ runtime [hio](https://atomgit.com/net3/hio) ។

កម្មវិធី reactor មួយរក្សាស្ថានភាពសំណាង កម្មវិធីផ្ញើ/ទទួលមួយចំនួនបញ្ជា link ក្រោម អ្នកហៅអ័គ្គខ្សែចរាចតុទំនាក់ទំនងជាមួយ reactor តាម shard handle ដែលមានទំហំកំណត់ ។ crate នេះធ្វើតែសម្រប៖ zero-copy page pool មធ្យម UDP/TCP ច្រើនវិឺ port រួម និង host ចលយក មិនបម្រុង runtime និង scheduler របស់ hio ។

## ប្រៀបធៀបលទ្ធភាព

${ ./bench/overview.md }

## ការប្រើប្រាស់ និង interface

```rust
//! ! បង្ហាញការបង្កើត session multi-path ដែលមាន link UDP ពីរ និងផ្លាស់បញ្ជូន stream មួយ លើ hio runtime ។

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // ភាគ server bind link UDP ពីរលើ port 0 ដល់ពេល accept ទើបយក port ជាក់ស្តែង
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // ភាគ client bind ទីតាំងដូចគ្នា link ពីរ ហើយបង្កើត path ពីរដែលស៊ីមេទ្រីតាមរូប server ជាក់ស្តែង
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // បើក stream ល្បឿនខ្ពស់ដែលមានលំដាប់ បន្ទាប់ពីផ្ញើ បិទទិសសរសេរជាមួយ FIN ភ្លាម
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
    println!("ទទួល {} បៃ", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

មាត្រុយកូដពេញលេញមើល [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) ។

### `SlabPage` និង `LocalSlabPool`

`SlabPage` ជាទំព័រដែលអាចប្រើម្តងទៀតមកពី arena ក្នុងខ្សែចរាចតុ `SLAB_CAP` មានទំហំ 2 KiB ។ វា implement `mpath_link::OwnedBuf` ហើយប្រើ cursor ក្បាលកំណត់កន្លែងដករក្សា៖

- `clear` / `copy_from` / `try_copy_from`៖ ប្រើ memory ដ៏ដូចគ្នាសរសេរកម្មវិធីឡើងវិញ ។
- `reserve_head` / `advance` / `unadvance`៖ លើ link បន្ថែម header ដក header នៅកន្លែងដើម មិនផ្លាស់ payload ។
- `prepare_for_rx` / `prepare_len`៖ មុនពេលទទួល រៀបចំប្រវែង និងម្តុំដែលអាចសរសេរ ។

`LocalSlabPool::new(prealloc)` កំណត់ arena ជាមុន, `take` យកទំព័រស្តង់ដារ, `take_for(cap)` យកទំព័រតូចបំផុតដែលអាចផ្ទុក `cap` បាន, `SlabPage` ត្រូវបានប្រគល់ត្រឡប់ទៅក្នុងហ្វូងភ្លាមៗនៅពេល `Drop`, ហើយ `trim_idle_rss` ប្រគល់ទំព័ររូបវន្តត្រឡប់ទៅប្រព័ន្ធក្នុងពេលស្ងប់ស្ងាត់។

### មធ្យម UDP និង TCP

`HioUdpLink` ព័រ្វស UDP socket ដែលបាន tune មួយ ដាក់ `AsyncLink<SlabPage>`៖

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`៖ socket មួយ ឬ pool port តាមលំដាប់ ។
- `bind_reuse_port`៖ សម្រាប់ worker ច្រើន core រួម port ដូចគ្នា បញ្ជាក់ kernel ផ្តល់ប្រើតាម stream ។
- នៅពេលបង្កើត ប្រឹង GSO និង Linux `UDP_GRO` ។ `with_mtu` គ្របដណ្តប់ path MTU ដែលបានផ្តល់ ។
- `set_ttl` កំណត់ IPv4 TTL ឬ IPv6 hop count ។ `set_ecn` ប្តូរ ECN mark របស់ outbound ។

`TcpLink` ផ្តល់នូវលំហូរដែលអាចទុកចិត្តបានដោយបែងចែកជាឆ្លុះ `[u16_be ប្រវែង | បន្ទុក]` ដោយប្រកាស `LinkCaps::RELIABLE_STREAM` និងសម្របសម្រួលការទទួល-ផ្ញើឆ្លុះតាមរយៈក្បាលបម្រុង 2 បៃត និង `BytesMut` គ្មានការចម្លងដើម្បីគាំទ្រប៊ូហ្វស៍ (ក្រៅពីនេះ វាក៏ផ្តល់ `recv_frame_bytes_mut` សម្រាប់កាត់យកឆ្លុះ `BytesMut` ដែលអាចគ្រប់គ្រងបានដោយផ្ទាល់ផងដែរ)។ `connect` បង្កើតតំណ, `connect_reuse` និង `sim_open_reuse` គាំទ្រការបើក TCP ទាំងពីរភាគីក្នុងពេលតែមួយ, ហើយ `TcpListener::bind` និង `accept` ទទួលតំណ។ `TcpError` និង `TcpResult` សង្ខេបកំហុសទាំងអស់។

### `HioMpConn` និង `HioMpListener`

`HioMpConn` ជា handle ទំនាក់ទំនងសំណាងតែមួយ ឬ reactor ក្រោមបន្តដំណើរការរហូតដល់បិទ៖

- `connect(link_li, peer_addr_li, cfg)`៖ ភាគ client dial ។ path បង្កើតជាគូតាម `(link, peer_addr)` ។
- `listen(link_li, cfg)`៖ ភាគ server បង្កើតសំណាងលើ link ដែលបាន bind រួច ។
- `from_punched(role, path_li, cfg)`៖ ប្រើ `PunchedPath` ដែលបានចលយកផ្ទាល់ រក្សាឱ្យ local និង remote ត្រូវគ្នាមួយមួយ ។
- `handle()`៖ យក `&MpShardHandle` សម្រាប់ worker អ័គ្គ core ។
- `local_addr_li()`៖ អស្ចារ្យដែល link ក្រោមបាន bind ។
- `path_adder()` / `add_punched_path` / `add_punched_path_li`៖ បន្ថែម path ក្នុងសំណាងដែលកំពុងដំណើរការ ដោយ hot ។
- `path_delivered_li()` / `path_rx_byte_li()`៖ បូកបញ្ចូល byte acked / RX តាម path មួយមួយ ។
- `telemetry()`៖ យក handle អាន telemetry មិនត្រូវ ។
- `into_handle()`៖ សម្រប handle យក `MpShardHandle` ដើម្បីផ្លាស់អ័គ្គខ្សែចរាចតុ ។

`HioMpListener::plan(addr, port_cnt, cfg)` តែកំណត់គម្រោង bind ។ ពេល `accept` នៅក្នុង hio runtime bind port ហើយ return `HioMpConn<HioUdpLink>` ភាគ server ។ `plan_addr_li` អាចប្រើរួមអស្ចារ្យដែលបានកំណត់ ។

### រួម session handle `MpSessionHandle`

`HioMpConn` និង `MuxSessionHandle` ទាំងពីរតាម `Deref` ប្រើរួម `MpSessionHandle` ។ វិធីសាស្ត្រ stream datagram handshake និង stats ត្រូវ implement តែម្តង៖

- `open_stream` / `send` / `recv`៖ reliable stream ។
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`៖ ដាតាហ្គ្រាមដែលមិនអាចទុកចិត្តបាន។
- `close`៖ បិទដោយពេញបរិយាកាស ។
- `wait_established` / `is_established`៖ ចង់បាន ឬសួរ handshake បានរួច ។
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`៖ ការរាប់ និង snapshot របស់ path ។
- `handle()`៖ យក `MpShardHandle` ។

### `MpShardHandle`

handle ដែលមានទំហំកំណត់រវាង coroutine អ័គ្គ core និង reactor គាំទ្រ `send` / `recv` / `try_send` / `try_recv` ។ `open_stream` ។ `set_stream_class` ។ `switch_cc` ។ datagram ផ្ញើ/ទទួល និង `close` ។ វាជៀសវាងបញ្ជាក់ `Rc<RefCell<_>>` ស្ថានភាពសំណាងចេញពីខ្សែចរាចតុ reactor ។

### `HioMpMux` និង `MuxSessionHandle`

`HioMpMux` ប្រើរួម shared UDP port និង TCP listen port មួយ តាម obfuscated session ID៖

- `new(udp_li, tcp_listener_li)`៖ បើក multiplexer ខ្សែចរាចតុតែមួយ ។
- `register(key, cfg)`៖ ចុះឈ្មោះសំណាងដោយ `ObfsKey` return `MuxSessionHandle` ។
- `attach_udp_link` / `attach_tcp_link`៖ បង្កើត roaming ឬ fallback មធ្យមទៅសំណាងដែលមានស្រាប់ ។
- `unregister` ។ `has_session` ។ `session_cnt` ។ `udp_addr_li` ។ `udp_port_li` ។ `tcp_port_li`៖ សួរផ្នែកគ្រប់គ្រង ។
- `send_punch`៖ បញ្ជាក់ punch probe packet ដែល obfuscated ពី shared UDP socket ។
- `dial_mux_tcp`៖ dial ទៅ shared TCP listen port ភាគឯក ហើយបញ្ចប់ authentication ។

`MuxSessionHandle` ជា handle សំណាងតែមួយដែលបានចុះឈ្មោះក្នុង `HioMpMux`៖

- `session_id()`៖ លេសំណាងដែលបានចុះឈ្មោះ ។
- `path_cnt()`៖ ចំនួន path បច្ចុប្បន្នដែលបានចុះឈ្មោះតាម multiplexer ។
- វិធីសាស្ត្រ stream datagram handshake និង stats ដែលនៅសល់ ប្រើរួម `MpSessionHandle` តាម `Deref` ។

`mux_driver_cfg` ។ `mux_runtime_builder` និង `tcp_rx_cap` ផ្តល់ការកំណត់ដែលបានណែនាំសម្រាប់ភាគ server ។

### host ចលយក

`HioPunchHost` implement `PunchHost` របស់ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) ផ្តល់ UDP binding port pool TCP simultaneous open sleep និង clock ធ្វើឱ្យ punch strategy អាចដំណើរការផ្ទាល់លើ socket ជាក់ស្តែង ។

`ObfsPunchHost::new(key, dir_client)` ព័រ្វស layer បន្ថែម [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ធ្វើឱ្យ punch strategy ទាំងអស់ដំណើរការលើ obfuscated link តាមដាច់ ។ `new_aead256` ប្រើ AES-256-GCM key ដែលមានទិសដៅ ។

### crate ពាក់ព័ន្ធ

- [hio](https://atomgit.com/net3/hio)៖ មុខដំណើរការ async ដែលបានបំពេញ ក្រោម និង socket ។
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)៖ ម៉ាស៊ីនស្ថានភាព protocol ផ្លូវច្រើន ។
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)៖ គំណើញ link និង trait ក្រឡា ។
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)៖ រោទិកម្ម និងព័រ្វស AEAD ។
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)៖ យុទ្ធសាស្ត្រចលយក និងការបញ្ជា ។

## លម្អិតការវាស់វែងលទ្ធភាព

${ ./bench/detail.md }
