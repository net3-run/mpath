# hio પર આધારિત મલ્ટી-પાથ ટ્રાન્સ્પોર્ટ એડપ્ટેશન લેયર

`mpath-hio` સૈન્સ-I/O ની [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) સેશનને [hio](https://atomgit.com/net3/hio) રનટાઇમમાં જોડે છે.

એક રિએક્ટર ટાસ્ક સેશન સ્ટેટ ધરાવે છે, અને નકલ-પ્રસરણ ટાસ્કો નીચ્ચ સ્તરની લિંકોને ડ્રાઇવ કરે છે; ક્રોસ-થ્રેડ કૉલર બાઉન્ડેડ શર્ડ હૈન્ડલ દ્વારા રિએક્ટર સાથે સંવાદ કરે છે. આ crate ફક્ત એડપ્ટેશન કરે છે: ઝિરો-કૉપી પેજ પૂલ, UDP/TCP વેહિકલ, શેર્ડ પોર્ટ મલ્ટીપ્લેક્સિંગ અને પંચ હોસ્ટ; hio નું રનટાઇમ અને સ્કેડ્યુલિંગ ફરીથી અમલ કરતું નથી.

## પ્રદર્શન સરખામણી

${ ./bench/overview.md }

## વપરાશ અને ઇન્ટરફેસ

```rust
//! hio રનટાઇમ પર દ્વિ-લિંક UDP મલ્ટી-પાથ સેશન સ્થાપિત કરવા અને એક સ્ટ્રીમ ટ્રાન્સફર કરવાનું ઉદાહરણ.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // સર્વર પોર્ટ 0 પર બે UDP લિંકો બાઇન્ડ કરે છે; accept પછી જ વાસ્તવિકમાં પોર્ટ ઓક્યુપાય થાય
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // ક્લાયન્ટ સમાન સરનામી પર બે લિંકો બાઇન્ડ કરે છે, અને સર્વરના વાસ્તવિક સરનામીથી સમમિત દ્વિ-પાથ સ્થાપિત કરે છે
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // એક ક્રમબદ્ધ હાઇ-સ્પીડ સ્ટ્રીમ ખોલે છે, મોકલ્યા પછી તરત જ FIN સાથે લખવાની દિશા બંધ કરે છે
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
    println!("{} બાઇટ પ્રાપ્ત થયા", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

સંપૂર્ણ કોડ અહીં જુઓ: [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` અને `LocalSlabPool`

`SlabPage` થ્રેડ-લોકલ એરેનામાંથી પુનઃવ્યવહાર્ય પેજ છે, `SLAB_CAP` 2 KiB છે. તે `mpath_link::OwnedBuf` અમલ કરે છે અને હેડ ક્યુર્સર વાપરીને રિઝર્વ સ્થાન નોંધે છે:

- `clear` / `copy_from` / `try_copy_from`: સમાન મેમરી ફરીથી લખીને કન્ટેન્ટ પુનઃવ્યવહાર.
- `reserve_head` / `advance` / `unadvance`: લિંક પર ઓન-સિટ હેડ ઉમેરવું/કાઢવું, પેલોડ ખસેતર્યા વિના.
- `prepare_for_rx` / `prepare_len`: પ્રાપ્તિ પહેલા લંબાઈ અને લખવા-આધારીત અંતર વ્યવસ્થિત કરવું.

`LocalSlabPool::new(prealloc)` દ્વારા arena ની પૂર્વ-અલ્લોકેશન થાય છે, `take` ડિફૌલ્ટ પેજ મેળવે છે, `take_for(cap)` `cap` વાહન કરી શકે એવું સૌથી નાનું પેજ મેળવે છે, `SlabPage` `Drop` પર તરત જ પૂલમાં પરત થાય છે, અને `trim_idle_rss` ખાલી સમયે ભૌતિક પેજ સિસ્ટમને પરત કરે છે。

### UDP અને TCP વેહિકલ

`HioUdpLink` એક ટ્યુન કરેલ UDP સોકેટને ટિંક કરે છે, `AsyncLink<SlabPage>` અમલ કરે છે:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: એક સોકેટ અથવા ક્રમબદ્ધ પોર્ટ પૂલ.
- `bind_reuse_port`: મલ્ટી-કોર વર્કર માટે એક જ પોર્ટ શેર કરે છે, કેર્નલ પ્રવાહ પ્રમાણે ડિસ્ટ્રિબ્યુટ કરે છે.
- કન્સ્ટ્રક્શન સમયે GSO અને લિનક્સ `UDP_GRO` ની કોષિષ્ટ કરે છે; `with_mtu` જાહેર કરેલ પાથ MTUને ઓવરરાઇટ કરે છે.
- `set_ttl` IPv4 TTL અથવા IPv6 હોપ કાઉન્ટ સેટ કરે છે, `set_ecn` આઉટબાઉન્ડ ECN માર્કિંગ ટૂગલ કરે છે.

`TcpLink` `[u16_be લંબાઈ | પેલોડ]` ફ્રેમિંગ ધરાવતો વિશ્વસનીય સ્ટ્રીમ પૂરો પાડે છે, `LinkCaps::RELIABLE_STREAM` જાહેર કરે છે અને 2-બાઇટ રિઝર્વ્ડ હેડર તથા ઝીરો-કોપી `BytesMut` બફર અનુકૂલન દ્વારા ફ્રેમ્ડ સંચારને સપોર્ટ કરે છે (વધુમાં, નિયંત્રિત `BytesMut` ફ્રેમ સીધી કાપી કાઢવા માટે `recv_frame_bytes_mut` પણ પૂરું પાડે છે). `connect` કનેક્શન સ્થાપિત કરે છે, `connect_reuse` અને `sim_open_reuse` TCPના સમકાલીન ખુલ્લા કરવાને સપોર્ટ કરે છે, જ્યારે `TcpListener::bind` અને `accept` કનેક્શન સ્વીકારે છે. `TcpError` અને `TcpResult` ત્રુટિઓને એકત્રિત કરે છે.

### `HioMpConn` અને `HioMpListener`

`HioMpConn` એક-સેશન કનેક્શન હૈન્ડલ છે, નીચે રિએક્ટર બંધ થાય ત્યાં સુધી ચાલુ રહે છે:

- `connect(link_li, peer_addr_li, cfg)`: ક્લાયન્ટ ડાયાલિંગ, પાથ `(link, peer_addr)` જોડીમાં સ્થાપિત થાય છે.
- `listen(link_li, cfg)`: સર્વર બાઇન્ડેડ લિંક પર સેશન સ્થાપિત કરે છે.
- `from_punched(role, path_li, cfg)`: સીધું પંચ થયેલ `PunchedPath` વાપરે છે, લોકલ અને રિમોટ એક-એક સંદર્ભિત રાખે છે.
- `handle()`: ક્રોસ-કોર વર્કરનો `&MpShardHandle` મેળવે છે.
- `local_addr_li()`: નીચ્ચે લિંક બાઇન્ડ સરનામી.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: ચાલુ સેશનમાં ગરમ-અને પાથ ઉમેરે છે.
- `path_delivered_li()` / `path_rx_byte_li()`: પાથ-દ્વારા કૅમ્યુલેટિવ acked / RX બાઇટ.
- `telemetry()`: નોન-ઓઉનિંગ ટેલિમેટ્રી રીડિંગ હૈન્ડલ.
- `into_handle()`: હૈન્ડલ કન્ઝ્યુમ કરે છે, `MpShardHandle` ક્રોસ-થ્રેડ મૂવ માટે લે છે.

`HioMpListener::plan(addr, port_cnt, cfg)` ફક્ત બાઇન્ડિંગ પ્લાન નોંધે છે, `accept` સમયે hio રનટાઇમમાં પોર્ટ બાઇન્ડ કરે છે અને સર્વર `HioMpConn<HioUdpLink>` પરત કરે છે; `plan_addr_li` સ્થિરિત સરનામી પુનઃવ્યવહાર કરી શકે છે.

### શેર્ડ સેશન હૈન્ડલ `MpSessionHandle`

`HioMpConn` અને `MuxSessionHandle` બંને `Deref` દ્વારા `MpSessionHandle` પુનઃવ્યવહાર કરે છે; સ્ટ્રીમ, ડેટાગ્રામ, હેન્ડશેક અને સ્ટેટિસ્ટિક્સ મેથોડો ફક્ત એક વાર અમલ કરાય છે:

- `open_stream` / `send` / `recv`: વિશ્વસનીય સ્ટ્રીમ.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: અવિશ્વસનીય ડેટાગ્રામ.
- `close`: ગ્રાસિયલ ક્લોઝ.
- `wait_established` / `is_established`: હેન્ડશેક પૂર્ણ થવાની રાહ કે પૂછપરછ.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: સ્ટેટિસ્ટિક્સ અને પાથ સ્નાપશોટ.
- `handle()`: `MpShardHandle` મેળવે છે.

### `MpShardHandle`

ક્રોસ-કોર કોરૂટિન અને રિએક્ટર વચ્ચે બાઉન્ડેડ હૈન્ડલ; `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, ડેટાગ્રામ પ્રેક્ટિસ-પ્રસરણ અને `close` સમર્થિત. તે `Rc<RefCell<_>>` સેશન સ્ટેટ રિએક્ટર થ્રેડ બહાર લઈ જવાથી ટાળે છે.

### `HioMpMux` અને `MuxSessionHandle`

`HioMpMux` ભ્રમિત સેશન ID પ્રમાણે શેર્ડ UDP પોર્ટ અને એક TCP લિસ્ટનિંગ પોર્ટ પુનઃવ્યવહાર કરે છે:

- `new(udp_li, tcp_listener_li)`: સિંગલ-થ્રેડ મલ્ટીપ્લેક્સર શરૂ કરે છે.
- `register(key, cfg)`: `ObfsKey` થી સેશન નોંધાવે છે, `MuxSessionHandle` પરત કરે છે.
- `attach_udp_link` / `attach_tcp_link`: રોમિંગ અથવા ફોલબેક વેહિકલને અસ્તિત્વવાળા સેશનમાં જોડે છે.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: મેનેજમેન્ટ પ્લેન પૂછપરછ.
- `send_punch`: શેર્ડ UDP સોકેટમાંથી ભ્રમિત પંચ પ્રોબ પેકેટ મોકલે છે.
- `dial_mux_tcp`: પીરની શેર્ડ TCP લિસ્ટનિંગ પોર્ટ પર ડાયાલ કરે અને પ્રમાણીકરણ પૂર્ણ કરે છે.

`MuxSessionHandle` `HioMpMux`માં નોંધાયેલ એક-સેશન હૈન્ડલ છે:

- `session_id()`: નોંધાયેલ સેશન નંબર.
- `path_cnt()`: મલ્ટીપ્લેક્સર દ્વારા નોંધાયેલ વર્તમાન પાથ સંખ્યા.
- બાકીના સ્ટ્રીમ, ડેટાગ્રામ, હેન્ડશેક અને સ્ટેટિસ્ટિક્સ મેથોડો `Deref` દ્વારા `MpSessionHandle` પુનઃવ્યવહાર કરે છે.

`mux_driver_cfg`, `mux_runtime_builder` અને `tcp_rx_cap` સર્વર માટે સિફારિશ સ્ટ્રેકરિંગ પૂરું પાડે છે.

### પંચ હોસ્ટ

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) નું `PunchHost` અમલ કરે છે; UDP બાઇન્ડિંગ, પોર્ટ પૂલ, TCP સમકાલીન ઓપનિંગ, સ્લીપ અને ક્લોક પ્રદાન કરે છે, જેથી પંચ સ્ટ્રેટેજી વાસ્તવિક સોકેટ પર સીધી ચાલે.

`ObfsPunchHost::new(key, dir_client)` તેના પર [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) નું એક વધુ સ્તર ટિંક કરે છે, જેથી બધી પંચ સ્ટ્રેટેજી ભ્રમિત લિંક પર સ્પષ્ટ રીતે કાર્ય કરે; `new_aead256` દિશા-આધારિત AES-256-GCM કી વાપરે છે.

### સંબંધિત crate

- [hio](https://atomgit.com/net3/hio): નીચ્ચ સ્તરની પૂર્ણ-કાર્ય અસિન્ક્રનસ રનટાઇમ અને સોકેટ.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): મલ્ટી-પાથ પ્રોટોકોલ સ્ટેટ મશીન.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): લિંક અભિજાત અને બફર trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): ભ્રમણ અને AEAD પેકિંગ.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): પંચ સ્ટ્રેટેજી અને સંકલન.

## પ્રદર્શન મૂલ્યાંકન વિગતો

${ ./bench/detail.md }
