# Pārraides ar vairākiem ceļiem pielāgošanas slānis, kas balstīts uz hio

`mpath-hio` pieslēdz sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) sesiju [hio](https://atomgit.com/net3/hio) izpildlaikam.

Viena reaktora uzdevuma instancē tiek glabāta sesijas stāvokļa informācija, bet vairāki sūtīšanas un saņemšanas uzdevumi vada zemāka līmeņa kanālus. Starp pavedieniem sazinātie izsaukēji ar reaktoru komunicē, izmantojot ierobežotus fragmentu rokturus. Šis crate tikai nodrošina pielāgošanu: bezkopēšanas lapu pulciņu, UDP/TCP nesējus, kopīgu portu multipleksēšanu un caururbšanas saimniekprogrammas funkcionalitāti; tas neatkārto hio izpildlaiku un plānotāju.

## Veiktspējas salīdzinājums

${ ./bench/overview.md }

## Izmantošana un saskarne

```rust
//! Demonstrē divu kanālu UDP pārraides ar vairākiem ceļiem sesijas izveidi hio izpildlaikā un vienas plūsmas pārraidi.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Serveris piesaista divus UDP kanālus pie porta 0; portu faktiski aizņem tikai pēc accept.
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klientis piesaista divus kanālus tajā pašā adresē un izveido divus simetriskus ceļus uz servera faktisko adresi.
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Atver secīgu, ātru plūsmu, pēc sūtīšanas nekavējoties aizver rakstīšanas virzienu ar FIN.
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
    println!("Saņemti {} baiti", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Pilno kodu skatiet [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` un `LocalSlabPool`

`SlabPage` ir atkārtoti izmantojama lapa no pavedienam lokālas arenas; `SLAB_CAP` ir 2 KiB. Tā implementē `mpath_link::OwnedBuf` un ar galvas rādītāju reģistrē rezervēto vietu:

- `clear` / `copy_from` / `try_copy_from`: pārraksta saturu, atkārtoti izmantojot to pašu atmiņas bloku.
- `reserve_head` / `advance` / `unadvance`: kanālā vietā pievieno vai noņem galvas daļu, nepārvietojot slodzi.
- `prepare_for_rx` / `prepare_len`: pirms saņemšanas sakārto garumu un rakstāmo diapazonu.

`LocalSlabPool::new(prealloc)` iepriekš piešķir arenu; `take` saņem noklusējuma lapu, bet `take_for(cap)` — mazāko lapu, kas spēj ietilpināt `cap`. Kad `SlabPage` tiek iznīcināta, tā nekavējoties tiek atgriezta pulciņā, bet `trim_idle_rss` brīvajā laikā atdod fiziskās lapas sistēmai.

### UDP un TCP nesēji

`HioUdpLink` apvija optimizētu UDP ligzdu un implementē `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: viena ligzda vai secīgu portu pulciņš.
- `bind_reuse_port`: ļauj vairāku kodolu darbiniekiem kopīgot vienu portu, nododot plūsmu sadali kodola ziņā.
- Izveides laikā tiek noteikta GSO un Linux `UDP_GRO` pieejamība; `with_mtu` pārraksta paziņoto ceļa MTU.
- `set_ttl` iestata IPv4 TTL vai IPv6 lēcienu skaitu, bet `set_ecn` pārslēdz izejošos ECN marķējumus.

`TcpLink` nodrošina uzticamu plūsmu ar kadrēšanu `[u16_be garums | slodze]`, deklarē `LinkCaps::RELIABLE_STREAM` un, izmantojot 2 baitu rezervēto galvu un bezkopēšanas `BytesMut`, pielāgo buferus kadru sūtīšanai un saņemšanai (pieejams arī `recv_frame_bytes_mut`, kas tieši izdala kontrolētu `BytesMut` kadru). `connect` izveido kanālu, bet `connect_reuse` un `sim_open_reuse` atbalsta vienlaicīgu TCP kanālu atvēršanu; `TcpListener::bind` un `accept` pieņem savienojumus. `TcpError` un `TcpResult` apkopo kļūdas.

### `HioMpConn` un `HioMpListener`

`HioMpConn` ir vienas sesijas savienojuma rokturs; zemāka līmeņa reaktors turpina darboties līdz slēgšanai:

- `connect(link_li, peer_addr_li, cfg)`: klients veic izejošo savienojumu; ceļi tiek izveidoti pāros pēc `(link, peer_addr)`.
- `listen(link_li, cfg)`: serveris izveido sesiju uz jau piesaistīta kanāla.
- `from_punched(role, path_li, cfg)`: tieši izmanto caururbšanas rezultātā iegūto `PunchedPath`, saglabājot vienu pret vienu atbilstību starp vietējo un attālo pusi.
- `handle()`: iegūst starp kodoliem pieejamu `&MpShardHandle`.
- `local_addr_li()`: zemāka līmeņa kanāla piesaistes adrese.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: karsti pievieno ceļus darbojošai sesijai.
- `path_delivered_li()` / `path_rx_byte_li()`: pa katram ceļam uzkrāj atzīto un saņemto baitu skaitu.
- `telemetry()`: neīpašnieka telemetry lasīšanas rokturs.
- `into_handle()`: patērē rokturu un atgūst `MpShardHandle`, ko var pārvietot starp pavedieniem.

`HioMpListener::plan(addr, port_cnt, cfg)` tikai reģistrē piesaistes plānu; `accept` laikā tas hio izpildlaikā piesaista portus un atgriež servera `HioMpConn<HioUdpLink>`; `plan_addr_li` ļauj atkārtoti izmantot norādīto adresi.

### Kopīga sesijas roktura `MpSessionHandle`

`HioMpConn` un `MuxSessionHandle` ar `Deref` kopīgi izmanto `MpSessionHandle`, tāpēc metodes plūsmām, datagrammām, saskaņošanai un statistikai ir jāimplementē tikai vienreiz:

- `open_stream` / `send` / `recv`: uzticama plūsma.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: neuzticama datagramma.
- `close`: elegants slēgšana.
- `wait_established` / `is_established`：gaida vai pārbauda, vai sakritās apmaiņa ir pabeigta。
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：statistika un ceļa momentuzņēmumi。
- `handle()`：iegūst `MpShardHandle`。

### `MpShardHandle`

Ierobežots rokturis starp starpkodolu korutīniem un reaktoru, kas atbalsta `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagramu sūtīšanu un saņemšanu un `close`. Tas novērš `Rc<RefCell<_>>` sesijas stāvokļa iznesšanu ārpus reaktora pavediena。

### `HioMpMux` un `MuxSessionHandle`

`HioMpMux` pēc sajauktās sesijas ID atkārtoti izmanto kopīgo UDP ostu un vienu TCP klausīšanās ostu：

- `new(udp_li, tcp_listener_li)`：sāks vienpavediena multipleksoru。
- `register(key, cfg)`：reģistrē sesiju ar `ObfsKey` un atgriež `MuxSessionHandle`。
- `attach_udp_link` / `attach_tcp_link`：pievieno klaiņojošo vai rezerves transportlīdzekli esošajai sesijai。
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：pārvaldības slāņa vaicājumi。
- `send_punch`：izsūta sajauktu caurbūves zondēšanas pakotni no kopīgā UDP ligzdas。
- `dial_mux_tcp`：piezvana pretējās puses kopīgajai TCP klausīšanās ostai un pabeidz autentifikāciju。

`MuxSessionHandle` ir vienas sesijas rokturis, kas reģistrēts `HioMpMux` iekšā：

- `session_id()`：reģistrētās sesijas numurs。
- `path_cnt()`：pašlaik caur multipleksoru reģistrēto ceļu skaits。
- Pārējās plūsmas, datagramu, sakritās apmaiņas un statistikas metodes, izmantojot `Deref`, atkārtoti izmanto `MpSessionHandle`。

`mux_driver_cfg`, `mux_runtime_builder` un `tcp_rx_cap` norāda serverim ieteicamo konfigurāciju。

### Caurbūves hosts

`HioPunchHost` realizē [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) `PunchHost`, nodrošinot UDP piesaisti, ostu pulku, vienlaicīgu TCP atvēršanu, miega režīmu un pulksteni, lai caurbūves stratēģijas varētu darboties tieši uz reālām ligzdām。

`ObfsPunchHost::new(key, dir_client)` uz tā uzvelk vēl vienu [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) slāni, lai visas caurbūves stratēģijas pārredzami darbotos sajauktos kanālos；`new_aead256` izmanto virziena AES-256-GCM atslēgu。

### Saistītie crate

- [hio](https://atomgit.com/net3/hio)：zemā līmeņa asinhronais izpildlaiks ar pabeigšanas semantiķi un ligzdas。
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：vairāku ceļu protokola stāvokļu automāts。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：kanāla abstrakcijas un buferēšanas trait。
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：sajaukšana un AEAD ietīšana。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：caurbūves stratēģijas un koordinācija。

## Veiktspējas novērtējuma detaļas

${ ./bench/detail.md }
