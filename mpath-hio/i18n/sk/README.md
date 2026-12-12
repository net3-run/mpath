# Adaptlačný vrstviak viacsmerového prenosu na báze hio

`mpath-hio` pripája relácie sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) k runtime prostrediu [hio](https://atomgit.com/net3/hio).

Jedna úloha reaktora država stav relácie, niekoľko úloh odosielania a prijímania riadi podkladové kanály, volajúce strany medzi vlákna komunikujú s reaktorom cez ohraničené úsekové úchopy. Tento crate vykonáva len adaptáciu: pool strán bez kopírovania, prenášače UDP/TCP, multiplex zdieľaných portov a host pre prebijanie stien, bez duplikácie runtime prostredia a plánovania hio.

## Porovnanie výkonu

${ ./bench/overview.md }

## Použitie a rozhrania

```rust
//! Ukážka vytvorenia relácie viacsmerového prenosu s dvojitým kanálom UDP v runtime prostredí hio a prenosu jedného prúdu.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Server viaže dva kanály UDP na porte 0, port sa skutočne obsadí až po accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klient viaže dva kanály na tú istú adresu a vytvorí dve symetrické cesty pomocou skutočných adries servera
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Otvorí usporiadaný vysokorýchlostný prúd, po odoslaní okamžite zavrie smer zápisu s FIN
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
    println!("Prijaté {} bajtov", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Úplný kód nájdete v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` a `LocalSlabPool`

`SlabPage` je opätovne použiteľná stránka z lokálnej vláknom arena, `SLAB_CAP` je 2 KiB. Implementuje `mpath_link::OwnedBuf` a pomocou hlavičného kurzora zaznamenáva vyhradenú kapacitu:

- `clear` / `copy_from` / `try_copy_from`: opätovné použitie toho istého bloku pamäte na prepísanie obsahu.
- `reserve_head` / `advance` / `unadvance`: pridanie a odstránenie hlavičky na mieste v kanáli bez presúvania zaťaže.
- `prepare_for_rx` / `prepare_len`: úprava dĺžky a zapisovateľného intervalu pred prijatím.

`LocalSlabPool::new(prealloc)` predalokuje arenu, `take` získa výchozu stránku, `take_for(cap)` získa najmenšiu stránku, do ktorej sa zmestí `cap`, `SlabPage` sa pri `Drop` okamžite vráti do poolu a `trim_idle_rss` pri nečinnosti vráti fyzické stránky do systému.

### Prenášače UDP a TCP

`HioUdpLink` obalí doladený UDP soket a implementuje `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: jediný soket alebo postupný portový pool.
- `bind_reuse_port`: zdieľa ten istý port pre viacjadrové workery, jadro distribuuje podľa prúdov.
- Konštrukcia deteguje GSO a Linux `UDP_GRO`; `with_mtu` prepíše ohlásenú MTU cesty.
- `set_ttl` nastaví TTL pre IPv4 alebo počet skokov pre IPv6, `set_ecn` prepne odísťu značku ECN.

`TcpLink` poskytuje spoľahlivý tok s rámikmi vo formáte `[u16_be dĺžka | užitočné zaťaženie]`, deklaruje `LinkCaps::RELIABLE_STREAM` a prostredníctvom 2-bajtovej rezervovanej hlavičky a vyrovnávacej pamäte `BytesMut` s nulovým kopírovaním podporuje rámikovanie prijímania a odosielania (okrem toho ponúka `recv_frame_bytes_mut` na priame vytvorenie rámika typu `BytesMut` s možnosťou riadenia). `connect` vytvára spojenie, `connect_reuse` a `sim_open_reuse` podporujú súčasné otvorenie TCP, zatiaľ čo `TcpListener::bind` a `accept` prijímajú pripojenia. `TcpError` a `TcpResult` súhrnne spracúvajú chyby.

### `HioMpConn` a `HioMpListener`

`HioMpConn` je úchop pre spojenie jednej relácie, podkladový reaktor pokračuje v behu až do uzavretia:

- `connect(link_li, peer_addr_li, cfg)`: klient vykoná volanie, cesty sa vytvárajú v pári podľa `(link, peer_addr)`.
- `listen(link_li, cfg)`: server vytvorí reláciu na viazanom kanáli.
- `from_punched(role, path_li, cfg)`: priamo použije `PunchedPath` zoznamené prebijaním stien, zachováva jednoznačné priraďovanie lokálnej a vzdialenej strany.
- `handle()`: získa `&MpShardHandle` pre worker cez jadrá.
- `local_addr_li()`: adresa viazania podkladového kanála.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: dynamické pridanie cesty do bežiacej relácie.
- `path_delivered_li()` / `path_rx_byte_li()`: kumulácia potvrdených / prijatých bajtov podľa cesty.
- `telemetry()`: úchop na čítanie telemetrie bez držania.
- `into_handle()`: spotrebuje úchop, odberá `MpShardHandle` pre presun medzi vlákna.

`HioMpListener::plan(addr, port_cnt, cfg)` iba zaznamená plán viazania, `accept` v runtime prostredí hio viaže porty a vráti serverový `HioMpConn<HioUdpLink>`; `plan_addr_li` umožňuje opätovné použitie zadanej adresy.

### Zdieľaný úchop relácie `MpSessionHandle`

`HioMpConn` aj `MuxSessionHandle` cez `Deref` opätovne využívajú `MpSessionHandle`, metódy pre prúdy, datagramy, úchopy a štatistiku sa implementujú len raz:

- `open_stream` / `send` / `recv`: spoľahlivý prúd.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: nespoľahlivé datagramy.
- `close`: slušné ukončenie.
- `wait_established` / `is_established`: čakanie alebo dotaz na dokončenie úchopu.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: štatistiky a zábery cesty.
- `handle()`: získanie `MpShardHandle`.

### `MpShardHandle`

Ohraničený úchop medzi medzijadrovými koregými a reaktorom, podporuje `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, odosielanie a prijímanie datagramov a `close`. Zabraňuje tomu, aby sa stav relácie `Rc<RefCell<_>>` vyniesol z vlákna reaktora.

### `HioMpMux` a `MuxSessionHandle`

`HioMpMux` podľa zmiešaného identifikátora relácie opätovne využíva zdieľaný UDP port a jeden TCP port naslúchania:

- `new(udp_li, tcp_listener_li)`: spustí jednovláknový multiplexor.
- `register(key, cfg)`: registruje reláciu pomocou `ObfsKey` a vráti `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: pripojí roamingový alebo záložný prenášač k existujúcej relácii.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: dopyty na manažerskej rovine.
- `send_punch`: odosleže zmiešaný prieskumný paket na prebijanie stien cez zdieľaný UDP soket.
- `dial_mux_tcp`: volá zdieľaný TCP port naslúchania na druhej strane a dokončí autentizáciu.

`MuxSessionHandle` je registrovaný úchop jednej relácie vo `HioMpMux`:

- `session_id()`: číslo registrovanej relácie.
- `path_cnt()`: aktuálny počet ciest registrovaných cez multiplexor.
- Zvyšné metódy pre prúdy, datagramy, úchopy a štatistiku sa cez `Deref` opätovne využívajú z `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` a `tcp_rx_cap` uvádzajú odporúcanú konfiguráciu servera.

### Host pre prebijanie stien

`HioPunchHost` implementuje `PunchHost` z [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), poskytuje viazanie UDP, portový pool, súčasné otvorenie TCP, spánok a hodiny, čo umožňuje stratégiami prebijania stien bežať priamo na skutočných soketoch.

`ObfsPunchHost::new(key, dir_client)` na to nadviazuje ďalšiu vrstvu [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), vďaka ktorej všetky stratégie prebijania stien transparentne fungujú na zmiešanom kanáli; `new_aead256` používa smerové kľúče AES-256-GCM.

### Súvisiace crate

- [hio](https://atomgit.com/net3/hio): podkladové dokončovacie asynchrónne runtime prostredie a sokety.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): stavový automat protokolu viacsmerového prenosu.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstrakcia kanála a trait pre bufferovanie.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): zmiešavanie a obal AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): stratégie prebijania stien a koordinácia.

## Podrobnosti o hodnotení výkonu

${ ./bench/detail.md }
