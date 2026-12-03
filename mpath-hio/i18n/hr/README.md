# Adaptacijski sloj za prijenos putem više putova temeljen na hio

`mpath-hio` povezuje sans-I/O sesije [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) s [hio](https://atomgit.com/net3/hio) runtimeom.

Jedan reaktorski zadatak drži stanje sesije, nekoliko primaoprešalnih zadataka pokreću podnožne veze, a pogađači iz drugih nitiju komuniciraju s reaktorem putem ograničenih ručki za dijeljenje. Ovaj crate samo prilagođava: bazen stranica bez kopiranja, UDP/TCP nosači, višestruko dijeljenje portova i domaćin za probijanje rupa, bez ponovne implementacije hio runtimea i raspoređivanja.

## Usporedba performansi

${ ./bench/overview.md }

## Korištenje i sučelja

```rust
//! Demonstracija postavljanja UDP višeputne sesije s dvije veze na hio runtimeu i prijenosa jednog toka.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Poslužitelj vezuje dvije UDP veze na port 0, port se stvarno zauzima tek nakon accept-a
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klijent vezuje dvije veze na istu adresu i simetrično uspostavlja dva puta prema stvarnoj adresi poslužitelja
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Otvori uredeni brzi tok, nakon slanja odmah zatvori smjer pisanja s FIN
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

Kompletan kod vidi u [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` i `LocalSlabPool`

`SlabPage` je ponovno iskorištiva stranica iz thread-local arene, `SLAB_CAP` iznosi 2 KiB. Implementira `mpath_link::OwnedBuf` i koristi glavu kursora za bilježenje rezerviranog prostora:

- `clear` / `copy_from` / `try_copy_from`: ponovno koriste istu memoriju za pisanje novog sadržaja.
- `reserve_head` / `advance` / `unadvance`: dodaju i skidaju zaglavlje na vezi na licu mjesta, bez premještavanja opterećenja.
- `prepare_for_rx` / `prepare_len`: pripreme duljine i pisivih područja prije prijema.

`LocalSlabPool::new(prealloc)` unaprijed alocira arenu, `take` uzima zadanu stranicu, `take_for(cap)` uzima najmanju stranicu koja može primiti `cap`, `SlabPage` se odmah vraća u pool pri `Drop`, `trim_idle_rss` vraća fizičke stranice sustavu dok je neaktivan.

### UDP i TCP nosači

`HioUdpLink` omotava prilagođeni UDP soket i implementira `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: jedan soket ili redoslijedni bazen portova.
- `bind_reuse_port`: dijeli isti port za višejezgrene radnike, s raspoređivanjem po toku na razini jezgre.
- Pri izgradnji otkriva GSO i Linux `UDP_GRO`; `with_mtu` prekriva objavljeni putni MTU.
- `set_ttl` postavlja IPv4 TTL ili IPv6 skok, `set_ecn` prebacuje izlazni ECN označitelj.

`TcpLink` pruža pouzdan tok s uokvirivanjem `[u16_be duljina | korisni teret]`, deklarira `LinkCaps::RELIABLE_STREAM` i putem 2-bajtnog rezerviranog zaglavlja i `hio::buf::ByteBufMut` podržava zero-copy uokvireno slanje i primanje (također pruža `recv_frame_bytes_mut` za izravno izdvajanje kontroliranog `BytesMut` okvira). `connect` uspostavlja vezu, `connect_reuse` i `sim_open_reuse` podržavaju istovremeno otvaranje TCP-a, `TcpListener::bind` i `accept` prihvaćaju veze. `TcpError` i `TcpResult` sažimaju pogreške.

### `HioMpConn` i `HioMpListener`

`HioMpConn` je ručka veze za jednu sesiju, podnožni reaktor nastavljaje raditi dok se ne zatvori:

- `connect(link_li, peer_addr_li, cfg)`: klijent dijala, putovi se uspostavljaju u parovima prema `(link, peer_addr)`.
- `listen(link_li, cfg)`: poslužitelj stvara sesiju na već vezanoj vezi.
- `from_punched(role, path_li, cfg)`: koristi `PunchedPath` dobiven probijanjem rupe, održavajući jedinstvenu lokalno-udaljenu odgovarajućnost.
- `handle()`: dobiva `&MpShardHandle` za prekernu radnika.
- `local_addr_li()`: adresa vezanja podnožne veze.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: toploti dodavanje putova u sesiju u radu.
- `path_delivered_li()` / `path_rx_byte_li()`: kumulativni acked / RX bajte po putu.
- `telemetry()`: ručka za ne-držeće čitanje telemetrije.
- `into_handle()`: troši ručku, preuzima `MpShardHandle` za premješavanje između nitiju.

`HioMpListener::plan(addr, port_cnt, cfg)` samo bilježi plan vezanja, `accept` vezuje portove unutar hio runtimea i vraća poslužiteljski `HioMpConn<HioUdpLink>`; `plan_addr_li` dopušta ponovnu upotrebu zadane adrese.

### Podijeljena sesijska ručka `MpSessionHandle`

`HioMpConn` i `MuxSessionHandle` oboja kroz `Deref` ponovno koriste `MpSessionHandle`, metode za tokove, datagrame, rukovanje i statistiku implementirane su samo jednom:

- `open_stream` / `send` / `recv`: pouzdani tokovi.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: nepouzdani datagrami.
- `close`: usklađeno zatvaranje.
- `wait_established` / `is_established`: čekanje ili upit o dovršetku rukovanja.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistika i snimke putova.
- `handle()`: dobivanje `MpShardHandle`.

### `MpShardHandle`

Ograničena ručka između prekernih suobjekata i reaktora, podržava `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, slanje i primanje datagrama te `close`. Izbjegava iznošenje stanja sesije `Rc<RefCell<_>>` iz reactor niti.

### `HioMpMux` i `MuxSessionHandle`

`HioMpMux` ponovno koristi podijeljeni UDP port i jedan TCP poslužiteljski port po ID-u zameglane sesije:

- `new(udp_li, tcp_listener_li)`: pokreće jednokonacni multiplexer.
- `register(key, cfg)`: registrira sesiju s `ObfsKey`, vraća `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: povezuju roversku ili povratnu vezu na postojeću sesiju.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: upiti administrativnog sučelja.
- `send_punch`: slanje zameglanog probnog paketa za probijanje rupe kroz podijeljeni UDP soket.
- `dial_mux_tcp`: dijalo na podijeljeni TCP poslužiteljski port na dalekoj strani i dovršava autenticiranje.

`MuxSessionHandle` je ručka za jednu registriranu sesiju unutar `HioMpMux`:

- `session_id()`: broj registrirane sesije.
- `path_cnt()`: trenutni broj putova registriranih preko multiplexera.
- Preostale metode za tokove, datagrame, rukovanje i statistiku ponovno koriste `MpSessionHandle` kroz `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` i `tcp_rx_cap` daju preporučene postavke za poslužitelj.

### Domaćin za probijanje rupa

`HioPunchHost` implementira `PunchHost` iz [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), pružajući UDP vezanje, bazen portova, TCP istovremeno otvaranje, spavanje i sat, omogućujući izravno pokretanje strategija probijanja rupa na pravim socketima.

`ObfsPunchHost::new(key, dir_client)` dodaje još jedan sloj [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) na vrh, omogućujući svim strategijama probijanja rupa da transparentno rade na zameglim vezama; `new_aead256` koristi smjerovni AES-256-GCM ključ.

### Povezani crate-ovi

- [hio](https://atomgit.com/net3/hio): podnožni dovršeni asinhroni runtime i soketi.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): stanje stroj višeputnog protokola.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): apstrakcija veze i buferne traitove.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): zameglovanje i AEAD omotač.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): strategije probijanja rupa i usklađivanje.

## Detalji evaluacije performansi

${ ./bench/detail.md }
