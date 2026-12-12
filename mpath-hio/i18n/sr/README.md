# Višeputni transportni adaptivni sloj na bazi hio

`mpath-hio` povezuje sans-I/O sesije iz [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) sa [hio](https://atomgit.com/net3/hio) runtime okruženjem.

Jedan reaktorski zadatak drži stanje sesije, nekoliko zadataka za slanje i primanje pokreće niže veze, a pozivaoci iz drugih ćelija komuniciraju sa reaktorom putem ograničenih rukohvata za fragmente. Ovaj crate radi isključivo adaptaciju: pool stranica bez kopiranja, UDP/TCP nosači, multiplexing zajedničkih portova i domaćin za probijanje tunela, bez ponovne implementacije hio runtime-a i raspoređivanja.

## Upoređenje performansi

${ ./bench/overview.md }

## Korišćenje i interfej

```rust
//! Demonstracija uspostavljanja dvovezanih UDP višeputnih sesija na hio runtime-u i prenosa jednog strima.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Server vezuje dve UDP veze na portu 0, a portovi se stvarno zauzimaju tek nakon accept.
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klijent vezuje dve veze na istoj adresi i uspostavlja dve simetrične putanje prema stvarnoj adresi servera.
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Otvori jedan uređen visokokapacitetni strim, posle slanja odmah zatvori usmerenje za pisanje sa FIN.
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
    println!("Primljeno {} bajtova", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Kompletan kod pogledati u [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` i `LocalSlabPool`

`SlabPage` je ponovo upotrebljiva stranica iz thread-lokalne arene, a `SLAB_CAP` iznosi 2 KiB. Implementira `mpath_link::OwnedBuf` i koristi zaglavljski kursor za beleženje rezervisanog prostora:

- `clear` / `copy_from` / `try_copy_from`: ponovna upotreba istog bloka memorije za prepisivanje sadržaja.
- `reserve_head` / `advance` / `unadvance`: dodavanje i uklanjanje zaglavlja in-place na vezi, bez pomeranja opterećenja.
- `prepare_for_rx` / `prepare_len`: priprema dužine i upisljivog opsega pre primanja.

`LocalSlabPool::new(prealloc)` преаллоцира арену, `take` узима подразумевану страницу, `take_for(cap)` узима најмању страницу која може да прими `cap`, `SlabPage` се одмах враћа у пул при `Drop`, `trim_idle_rss` враћа физичке странице систему у миру.

### UDP i TCP nosači

`HioUdpLink` enkapsulira podešeni UDP soket i implementira `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: pojedinačni soket ili sekvencijalni pool portova.
- `bind_reuse_port`: omogućava više radnika na više jezgara da dele isti port, pri čemu kernel distribuira po strimovima.
- Prilikom konstruisanja detektuju se GSO i Linux `UDP_GRO`; `with_mtu` prekriva najavljeni MTU puta.
- `set_ttl` postavlja IPv4 TTL ili IPv6 broj skokova, `set_ecn` preklopi izlazni ECN oznaka.

`TcpLink` пружа поуздан ток који дели податке на оквире у формату `[u16_be дужина | оптерећење]`, наводи `LinkCaps::RELIABLE_STREAM` и, преко заглавља од 2 бајта резервисаног простора и `BytesMut` меморије без копирања, прилагођава бафер за пријем и слање оквира (пружа и `recv_frame_bytes_mut` за директно издвајање контролисаних оквира типа `BytesMut`). `connect` успоставља везу, док `connect_reuse` и `sim_open_reuse` омогућавају истовремено отварање TCP везе, а `TcpListener::bind` и `accept` прихватају везе. `TcpError` и `TcpResult` обједињују грешке.

### `HioMpConn` i `HioMpListener`

`HioMpConn` je rukohvat konekcije za jednu sesiju; niži reaktor nastavlja da radi sve dok se ne zatvori:

- `connect(link_li, peer_addr_li, cfg)`: klijent dijali, putanje se uspostavljaju u parovima po `(link, peer_addr)`.
- `listen(link_li, cfg)`: server uspostavlja sesiju na već vezanoj vezi.
- `from_punched(role, path_li, cfg)`: direktno koristi `PunchedPath` dobljen probijanjem, održavajući jedan-na-jedan mapiranje lokalnog i udaljenog kraja.
- `handle()`: dobija `&MpShardHandle` za radnika na više jezgara.
- `local_addr_li()`: adresa vezanog niže sloja veze.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: toplotno dodavanje putanje u radnu sesiju.
- `path_delivered_li()` / `path_rx_byte_li()`: kumulativni potvrdni / RX bajtovi po putanji.
- `telemetry()`: ne-vlastitujući rukohvat za čitanje telemetrije.
- `into_handle()`: konsuuje rukohvat i preuzima `MpShardHandle` radi pomeranja preko ćelija.

`HioMpListener::plan(addr, port_cnt, cfg)` samo beleži plan vezivanja; pri `accept`-u portovi se vezuju unutar hio runtime-a i vraća se server `HioMpConn<HioUdpLink>`; `plan_addr_li` omogućava ponovnu upotrebu specificirane adrese.

### Zajednički rukohvat sesije `MpSessionHandle`

`HioMpConn` i `MuxSessionHandle` oba kroz `Deref` ponovo koriste `MpSessionHandle`; metode za strimove, datagrame, ručno podizanje i statistiku implementirane su samo jednom:

- `open_stream` / `send` / `recv`: pouzdan strim.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: nepouzdani datagrami.
- `close`: uredno zatvaranje.
- `wait_established` / `is_established`: čekanje ili upit o završetku ručnog podizanja.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistika i snimak putanje.
- `handle()`: dobija `MpShardHandle`.

### `MpShardHandle`

Ograničeni rukohvat između višejezgerskih koregrina i reaktora, podržava `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, slanje i primanje datagrama kao i `close`. Sprečava iznošenje `Rc<RefCell<_>>` stanja sesije iz reaktorske ćelije.

### `HioMpMux` i `MuxSessionHandle`

`HioMpMux` ponovo koristi zajednički UDP port i jedan TCP slušajući port prema zakamufljanom ID-u sesije:

- `new(udp_li, tcp_listener_li)`: pokreće jednogredni multiplexer.
- `register(key, cfg)`: registruje sesiju pomoću `ObfsKey`-a i vraća `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: vezuje roving ili fallback nosač na postojeću sesiju.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: administrativni upiti.
- `send_punch`: slanje zakamufljane probne lopte sa zajedničkog UDP soketa.
- `dial_mux_tcp`: dijali na zajednički TCP slušajući port posmatrane strane i završava autentifikaciju.

`MuxSessionHandle` je rukohvat jedne sesije registrovan u `HioMpMux`-u:

- `session_id()`: broj registrovane sesije.
- `path_cnt()`: trenutni broj putanja registrovanih kroz multiplexer.
- Ostale metode za strimove, datagrame, ručno podizanje i statistiku ponovo koriste `MpSessionHandle` kroz `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` i `tcp_rx_cap` daju preporučenu konfiguraciju za server.

### Dom za probijanje tunela

`HioPunchHost` implementira `PunchHost` iz [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), obezbeđuje UDP vezivanje, pool portova, TCP simult open, spavanje i sat, omogućavajući probne strategije da direktno rade na stvarnim soketima.

`ObfsPunchHost::new(key, dir_client)` nad tim dodaje još sloj [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), omogućavajući svim probnim strategijama da prozirno rade na zakamufljanim vezama; `new_aead256` koristi usmerene AES-256-GCM ključe.

### Povezani crate-ovi

- [hio](https://atomgit.com/net3/hio): niži sloj completion-based asinhronog runtime-a i soketa.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): višeputna mašina stanja protokola.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): apstrakcija veze i trait za baferiranje.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): zamagljivanje i AEAD omotač.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): strategije probijanja tunela i koordinacija.

## Detalji evaluacije performansi

${ ./bench/detail.md }
