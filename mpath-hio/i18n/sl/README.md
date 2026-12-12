# Prilagoditvena plast za večpotni prenos na osnovi hio

`mpath-hio` poveže sejo sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) z izvajalnim okoljem [hio](https://atomgit.com/net3/hio).

Naloga reaktorja hrani stanje seje, več pošiljalnih in sprejemnih nalog pa poganja spodnje povezave. Klici med nitmi komunicirajo z reaktorjem prek omejenih ročajev fragmentov. Ta crate izvaja le prilagoditev: bazen strani brez kopiranja, nosilce UDP/TCP, skupno multipleksiranje vrat in gostiteljsko prebijanje, ne da bi ponovno implementiral izvajalno okolje in razporejanje hio.

## Primerjava zmogljivosti

${ ./bench/overview.md }

## Uporaba in vmesniki

```rust
//! Primer prikazuje vzpostavitev večpotne seje z dveh povezav UDP v izvajalnem okolju hio in prenos enega toka.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Strežnik na vrati 0 veže dve povezavi UDP; vrata dejansko zasede šele po sprejemu povezave.
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Odjemalec na isti naslov veže dve povezavi in z dejanskim naslovom strežnika vzpostavi dve simetrični poti.
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Odpre urejen visokopasovni tok, ga pošlje in nato takoj zapre smer pisanja s FIN.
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
    println!("Prejeto {} bajtov", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Polno kodo najdete v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` in `LocalSlabPool`

`SlabPage` je ponovno uporabna stran iz nitno lokalne arene, pri čemer je `SLAB_CAP` enak 2 KiB. Implementira `mpath_link::OwnedBuf` in s kazalom v glavi beleži rezervirani prostor:

- `clear` / `copy_from` / `try_copy_from`: vsebino prepisujejo tako, da se ponovno uporabi isti pomnilniški blok.
- `reserve_head` / `advance` / `unadvance`: na povezavi v kraju samem dodajo oziroma odstranijo glavo, ne da bi premaknili obremenitev.
- `prepare_for_rx` / `prepare_len`: pred sprejemom uredita dolžino in razpoložljivo območje za zapis.

`LocalSlabPool::new(prealloc)` vnaprej dodeli areno; `take` vzame privzeto stran, `take_for(cap)` pa najmanjšo stran, ki lahko shrani `cap`. `SlabPage` se ob `Drop` nemudoma vrne v bazen, `trim_idle_rss` pa prazne fizične strani ob prostem teku vrne sistemu.

### Nosilca UDP in TCP

`HioUdpLink` ovija optimiziran vtičnik UDP in implementira `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: en sam vtičnik ali bazen zaporednih vrat.
- `bind_reuse_port`: omogoča delitev istih vrat med več jedrnimi delavci, pri čemer jedro pakete razporeja glede na tok.
- Med ustvarjanjem zazna GSO in Linuxov `UDP_GRO`; `with_mtu` prekrije oglašeno MTU poti.
- `set_ttl` nastavi TTL za IPv4 ali število skokov za IPv6, `set_ecn` pa preklopi izhodno oznako ECN.

`TcpLink` zagotavlja zanesljiv tok, razdeljen na okvirje v obliki `[u16_be dolžina | obremenitev]`, oznanja `LinkCaps::RELIABLE_STREAM` ter prek 2-bajtske rezervirane glave in brezkopirnega `BytesMut` medpomnilnika podpira pošiljanje in sprejemanje okvirjev (na voljo je tudi `recv_frame_bytes_mut`, ki neposredno izreže nadzorovane okvirje `BytesMut`). `connect` vzpostavi povezavo, `connect_reuse` in `sim_open_reuse` podpirata sočasno odpiranje TCP-ja, `TcpListener::bind` in `accept` pa sprejemata povezave. `TcpError` in `TcpResult` združujeta napake.

### `HioMpConn` in `HioMpListener`

`HioMpConn` je ročaj povezave za eno samo sejo; spodnji reaktor deluje naprej, dokler povezava ni zaprta:

- `connect(link_li, peer_addr_li, cfg)`: odjemalec vzpostavi povezavo, poti pa se ustvarjajo v parih `(link, peer_addr)`.
- `listen(link_li, cfg)`: strežnik ustvari sejo na že vezani povezavi.
- `from_punched(role, path_li, cfg)`: neposredno uporabi `PunchedPath`, pridobljen s prebijanjem, in ohrani ena-ena ustreznico med lokalnim in oddaljenim koncem.
- `handle()`: pridobi `&MpShardHandle` za delavce na različnih jedrih.
- `local_addr_li()`: naslov, na katerega je vezana spodnja povezava.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: med delujočo sejo v živo doda poti.
- `path_delivered_li()` / `path_rx_byte_li()`: za vsako pot kumulativno beleži potrdjene oziroma sprejete bajte.
- `telemetry()`: vrne ročaj za odčitavanje meritev brez lastništva.
- `into_handle()`: porabi ročaj in vzame `MpShardHandle`, da ga je mogoče prenesti med nitmi.

`HioMpListener::plan(addr, port_cnt, cfg)` beleži le načrt vezanja; `accept` med delovanjem hio-ja veže vrata in vrne strežniški `HioMpConn<HioUdpLink>`; `plan_addr_li` omogoča ponovno uporabo določenega naslova.

### Skupni ročaj seje `MpSessionHandle`

`HioMpConn` in `MuxSessionHandle` prek `Deref` skupaj uporabljata `MpSessionHandle`, zato so metode za tokove, podatkovne pakete, ročavanje in statistiko implementirane le enkrat:

- `open_stream` / `send` / `recv`: zanesljiv tok.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: nezanesljivi podatkovni paketi.
- `close`: elegantno zaprtje.
- `wait_established` / `is_established`: čakanje na dokončanje ročnega stiska ali preverjanje njegovega stanja.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistika in posnetki stanja poti.
- `handle()`: pridobi `MpShardHandle`.

### `MpShardHandle`

Omejena ročica med jedrsko povezljivimi korutinami in reactorjem, ki podpira `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, pošiljanje in sprejemanje podatkovnih paketov ter `close`. Preprečuje prenašanje stanja seje `Rc<RefCell<_>>` iz niti reactorja.

### `HioMpMux` in `MuxSessionHandle`

`HioMpMux` na podlagi zamegljenih ID-jev sej uporablja isti UDP-pristav in en TCP-pristav za sprejemanje povezav:

- `new(udp_li, tcp_listener_li)`: zažene enonitni multiplekser.
- `register(key, cfg)`: registrira sejo z `ObfsKey` in vrne `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: pripne potujočo ali rezervno povezavo k že obstoječi seji.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: poizvedbe prek upravljalne vmesnosti.
- `send_punch`: pošlje zamegljen paket za preizkus prebijanja prek skupnega UDP-socketa.
- `dial_mux_tcp`: vzpostavi povezavo s skupnim TCP-pristavom na nasprotni strani in zaključi avtentikacijo.

`MuxSessionHandle` je ročica posamezne seje, registrirane v `HioMpMux`:

- `session_id()`: vrne ID registrirane seje.
- `path_cnt()`: vrne trenutno število poti, registriranih prek multiplekserja.
- Preostale metode za tokove, podatkovne pakete, ročne stiske in statistiko prek `Deref` posredujejo `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` in `tcp_rx_cap` navajajo priporočene nastavitve za strežnik.

### Gostitelj za prebijanje

`HioPunchHost` implementira `PunchHost` iz [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) ter zagotavlja vezavo UDP, sklad portov, sočasno odpiranje TCP, spanje in uro, tako da lahko strategije prebijanja neposredno delujejo na resničnih vtičnicah.

`ObfsPunchHost::new(key, dir_client)` nanj dodatno nadgradi [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), zaradi česar vse strategije prebijanja prosojno delujejo prek zamegljenih povezav; `new_aead256` uporablja smerno ključ AES-256-GCM.

### Sorodni crateji

- [hio](https://atomgit.com/net3/hio): temeljni asinhroni runtime z zaključenimi operacijami in vtičnice.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): stanjski stroj protokola z več potmi.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstrakcija povezav in vmesniki za pomnilniške buferje.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): zameglitev in ovijanje AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): strategije in usklajevanje prebijanja.

## Podrobnosti ocenjevanja zmogljivosti

${ ./bench/detail.md }
