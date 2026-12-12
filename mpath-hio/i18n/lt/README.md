# Daugiakelio perdavimo adaptavimo sluoksnis, pagrįstas hio

`mpath-hio` prijungia be-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) sesijas prie [hio](https://atomgit.com/net3/hio) veikimo aplinkos.

Viena reaktoriaus užduotis laiko sesijos būseną, kelios siuntimo ir gavimo užduotys varo žemutinius ryšius, tarpveidži šaukiantys komponentai su reaktoriumi bendrauja per ribotas skilties rankenes. Šis crate atlieka tik adaptavimą: nulinio kopijavimo puslapių baseinas, UDP/TCP nešikliai, bendrojo prievado daugelio srautų sujungimas ir pramuškimo laikiklis, nekartotinai atkartodamas hio veikimo aplinkos ir planavimo implementacijos.

## Našumo palyginimas

${ ./bench/overview.md }

## Naudojimas ir sąsaja

```rust
//! Demonstruoja, kaip sukurti dviejų ryšių UDP daugiakryžkę sesiją hio veikimo aplinkoje ir perduoti vieną srautą.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Serveris perneša du UDP ryšius 0 prievade, tikrą prievadą užima tik po accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klientas perneša du ryšius tuo pačiu adresu ir sukuria simetriškus du kelius su serverio faktiniu adresu
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Atidaro tvarkingo greito srauto, po siuntimo iškart uždaro rašymo kryptį su FIN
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
    println!("Gauta {} baitų", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Pilnas kodas: [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` ir `LocalSlabPool`

`SlabPage` – iš giminio arena gaunamas daugkartinis puslapis, `SLAB_CAP` – 2 KiB. Implementuoja `mpath_link::OwnedBuf` ir galvoje įrašo rezervuotą erdvę:

- `clear` / `copy_from` / `try_copy_from`: to paties atminties bloko išnaudojimas perkūrimui.
- `reserve_head` / `advance` / `unadvance`: vietoje pridėti ir nuimti galvą ryšyje, nepajudinant duomenų.
- `prepare_for_rx` / `prepare_len`: gavimo paruošimas – ilgio ir įrašymo intervalo tvarkymas.

`LocalSlabPool::new(prealloc)` iš anksto rezervuoja areną, `take` paima numatytąjį puslapį, `take_for(cap)` paima mažiausią puslapį, talpinantį `cap`, `SlabPage` kartu su `Drop` nedelsiant grąžinamas į baseiną, o `trim_idle_rss` neveiksmo metu grąžina fizinius puslapius sistemai.

### UDP ir TCP nešikliai

`HioUdpLink` apgaubia sureguliuotą UDP socket ir implementuoja `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: vienas socket arba sekos prievadų baseinas.
- `bind_reuse_port`: daugelio šerdžių darbininkams bendrinti tą patį prievadą, leisdami branduoliui pasiskirstyti pagal srautus.
- Sukūrimo metu tiriamas GSO ir Linux `UDP_GRO`; `with_mtu` perrašo paskelbtą kelių MTU.
- `set_ttl` nustato IPv4 TTL arba IPv6 šuolių skaičių, `set_ecn` perjungia išėjimo ECN ženklinimą.

`TcpLink` užtikrina patikimą srautą, suskaidytą į `[u16_be ilgis | naudingoji apkrova]` kadrus; deklaruojamas `LinkCaps::RELIABLE_STREAM`, o 2 baitus užimantis rezervuotas antraštės laukas ir nulinio kopijavimo `BytesMut` talpykla leidžia kadrų siuntimą bei priėmimą (taip pat pateikiamas `recv_frame_bytes_mut`, tiesiogiai išskiriantis valdomą `BytesMut` kadrą). `connect` užmezga ryšį, `connect_reuse` ir `sim_open_reuse` palaiko vietaus TCP jungčių atidarymą, o `TcpListener::bind` ir `accept` priima jungtis. `TcpError` ir `TcpResult` apibendrina klaidas.

### `HioMpConn` ir `HioMpListener`

`HioMpConn` – vienos sesijos ryšio rankenė, žemutinis reaktorius veikia tol, kol bus uždaryta:

- `connect(link_li, peer_addr_li, cfg)`: kliento skambutis, keliai sudaromi poromis pagal `(link, peer_addr)`.
- `listen(link_li, cfg)`: serveris sukuria sesiją perneštame ryšyje.
- `from_punched(role, path_li, cfg)`: tiesiogiai naudoja pramuškimo gautą `PunchedPath`, išlaikant vieno prie vieno atitikimą tarp vietinio ir nutolusio.
- `handle()`: gauna tarpšerdžių darbininko `&MpShardHandle`.
- `local_addr_li()`: žemutinio ryšio perneštas adresas.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: karšta kelių pridėjimas veikiančioje sesijoje.
- `path_delivered_li()` / `path_rx_byte_li()`: kelių acked / RX baitų kaupimas.
- `telemetry()`: nelaisvų telemetrijos skaitymo rankenė.
- `into_handle()`: sunaudoja rankenę, paima `MpShardHandle`, kad galėtų perkelti tarpveidži.

`HioMpListener::plan(addr, port_cnt, cfg)` tik fiksuojamas pernešimo planas, `accept` hio veikimo aplinkoje perneša prievadą ir grąžina serverio `HioMpConn<HioUdpLink>`; `plan_addr_li` leidžia išnaudoti nurodytą adresą.

### Bendra sesijos rankenė `MpSessionHandle`

`HioMpConn` ir `MuxSessionHandle` abu per `Deref` išnaudoja `MpSessionHandle`, srauto, datagramų, susitarimo ir statistikos metodai implementuojami tik kartą:

- `open_stream` / `send` / `recv`: patikimas srautas.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: nepatikios datagramos.
- `close`: elegantiškas uždarymas.
- `wait_established` / `is_established`: laukimas arba užklausa, ar susitarimas baigtas.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistika ir kelių momentinis nuotraukas.
- `handle()`: gauna `MpShardHandle`.

### `MpShardHandle`

Tarpšerdžių kogerentų ir reaktoriaus ribota rankenė, palaiko `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagramų siuntimą ir gavimą bei `close`. Tai išvengia `Rc<RefCell<_>>` sesijos būsenos išvedimo iš reaktoriaus giesmės.

### `HioMpMux` ir `MuxSessionHandle`

`HioMpMux` pagal sumaišytas sesijos ID bendrina bendrąjį UDP prievadą ir vieną TCP klausymo prievadą:

- `new(udp_li, tcp_listener_li)`: paleidžia vienagreitinį daugelio srautų sujungiklį.
- `register(key, cfg)`: registruoja sesiją su `ObfsKey`, grąžina `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: prisijungia besiklojančio ar atsargos nešiklį prie esamos sesijos.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: valdymo pusės užklausos.
- `send_punch`: iš bendrojo UDP socket siunčia sumaišytą pramuškimo tyrimo paketą.
- `dial_mux_tcp`: skambina nutolusio bendrojo TCP klausymo prievadui ir baigia tapatybės patvirtinimą.

`MuxSessionHandle` – vienos sesijos rankenė `HioMpMux` registre:

- `session_id()`: registruojamos sesijos numeris.
- `path_cnt()`: dabartinis per sujungiklį registruotas kelių skaičius.
- Kiti srauto, datagramų, susitarimo ir statistikos metodai per `Deref` išnaudoja `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` ir `tcp_rx_cap` suteikia serverio rekomenduojamus nustatymus.

### Pramušimo laikiklis

`HioPunchHost` implementuoja [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) `PunchHost`, suteikia UDP pernešimą, prievadų baseiną, TCP vienu metu atidarymą, miegą ir laikrodį, kad pramuškimo strategijos galėtų veikti tiesiogiai realiuose socketuose.

`ObfsPunchHost::new(key, dir_client)` viršuje dar vieną [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) sluoksnį, kad visos pramuškimo strategijos skaidriai veiktų maskavimo kanale; `new_aead256` naudoja krypties AES-256-GCM raktą.

### Susiję crate

- [hio](https://atomgit.com/net3/hio): žemutinė baigiamojo stiliaus asinchroninė veikimo aplinka ir socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): daugiakryžko protokolo būsnių mašina.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ryšio abstrakcija ir buferio trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): maskavimas ir AEAD apvyniojimas.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): pramuškimo strategijos ir koordinavimas.

## Našumo vertinimo detalė

${ ./bench/detail.md }
