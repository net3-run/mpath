# hio-alapú többútválasztó adattovábbítási adaptációs réteg

`mpath-hio` a sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) munkameneteket csatlakoztatja az [hio](https://atomgit.com/net3/hio) futtatókörnyezethez.

Egy reaktor-feladat tartja a munkamenet-állapotot, több adásvételi feladat hajtja az alacsonyabb rétegű csatornákat, a szálközi hívók korlátos töredék-kezelőkön keresztül kommunikálnak a reaktortel. Ez a crate kizárólag adaptációt végez: null-copy oldalpool, UDP/TCP hordozók, megosztott port multiplexálás és fúró-házigazda, az hio futtatókörnyezetét és ütemezését nem valósítja meg újra.

## Teljesítmény-összehasonlítás

${ ./bench/overview.md }

## Használat és interfész

```rust
//! Demonstrál egy hio futtatókörnyezeten felépített kettős csatornás UDP többútválasztó munkamenetet és egy stream továbbítását.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // A szerver a 0. porton köt meg két UDP-csatornát, az accept után foglalja el ténylegesen a portot
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // A kliens azonos címen köt meg két csatornát, és a szerver tényleges címével épít fel két szimmetrikus útvonalat
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Nyisson meg egy rendezett nagy sebességű streamet, az elküldés után azonnal FIN-nel zárja az írás irányát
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
    println!("{} byte érkezett", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

A teljes kód itt található: [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` és `LocalSlabPool`

`SlabPage` egy szálon belüli arénából származó újrahasznosítható oldal, `SLAB_CAP` 2 KiB. Implementálja a `mpath_link::OwnedBuf`-t, és fejléckurszorral rögzíti a tartalékteret:

- `clear` / `copy_from` / `try_copy_from`: ugyanazon a memóriarészen újraképesíti a tartalmat.
- `reserve_head` / `advance` / `unadvance`: a csatornán helyben ad hozzá vagy levág a fejlécből, a terhet nem mozgatja.
- `prepare_for_rx` / `prepare_len`: a fogadás előtt rendezi a hosszúságot és az írásintervallumot.

A `LocalSlabPool::new(prealloc)` előre lefoglalja az arena-t, a `take` az alapértelmezett oldalt veszi ki, a `take_for(cap)` a `cap` befogadására képes legkisebb oldalt veszi ki, a `SlabPage` `Drop` esetén azonnal visszakerül a poolba, a `trim_idle_rss` tétlenség esetén visszaadja a fizikai oldalakat az operációs rendszernek.

### UDP és TCP hordozók

`HioUdpLink`: egy optimalizált UDP socketet csomagol, implementálja az `AsyncLink<SlabPage>`-t:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: egyetlen socket vagy szekvenciális portpool.
- `bind_reuse_port`: többmagos munkások számára megosztja ugyanazt a portot, a kernel a streamek szerint osztja szét.
- Konstrukciókor detektálja a GSO-t és a Linux `UDP_GRO`-t; `with_mtu` felülbírálja a közölt útvonal-MTU-t.
- `set_ttl`: beállítja az IPv4 TTL-t vagy az IPv6 ugrásszámot, `set_ecn`: átváltja a kimeneti ECN jelölést.

A `TcpLink` egy `[u16_be hossz | hasznos terhelés]` keretezésű megbízható adatfolyamot biztosít, deklarálja a `LinkCaps::RELIABLE_STREAM` képességet, és egy 2 bájtos fenntartott fejléccel, valamint a `hio::buf::ByteBufMut` segítségével támogatja a nulla másolású keretezett küldést és fogadást (emellett `recv_frame_bytes_mut`-et is biztosít, amellyel közvetlenül kivágható egy irányítható `BytesMut` keret). A `connect` kapcsolatot létesít, a `connect_reuse` és a `sim_open_reuse` támogatják a TCP egyidejű megnyitását, a `TcpListener::bind` és az `accept` fogadják a kapcsolatokat. A `TcpError` és a `TcpResult` összesítik a hibákat.

### `HioMpConn` és `HioMpListener`

`HioMpConn`: egy munkemenetes csatolási kezelő, az alrétegű reaktor addig működik, amíg le nem zárják:

- `connect(link_li, peer_addr_li, cfg)`: kliens dialálás, az útvonalak `(link, peer_addr)` párok szerint jönnek létre.
- `listen(link_li, cfg)`: szerver oldali munkamenet létrehozása már kötött csatornán.
- `from_punched(role, path_li, cfg)`: közvetlenül a fúróval kapott `PunchedPath`-t használja, a helyi és távoli vég közötti 1:1 megfeleltetést megtartva.
- `handle()`: megszerzi a magközi munkás `&MpShardHandle`-t.
- `local_addr_li()`: az alcsatorna kötött címe.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: futó munkemenethez útvonalak meleg hozzáadása.
- `path_delivered_li()` / `path_rx_byte_li()`: útvonalankénti kumulált ack-olt / RX byteok.
- `telemetry()`: nem birtokló telemetria-olvasási kezelő.
- `into_handle()`: a kezelőt fogyasztja, és elviszi a `MpShardHandle`-t, hogy szálon át mozgatva lehessen.

`HioMpListener::plan(addr, port_cnt, cfg)` csupán a kötés-tervezetet rögzíti, `accept`-nél az hio futtatókörnyezeten belül foglalja le a portot, és szerver oldali `HioMpConn<HioUdpLink>`-t ad vissza; `plan_addr_li`: megadott cím újrahasznosítását teszi lehetővé.

### Megosztott munkamenet-kezelő `MpSessionHandle`

`HioMpConn` és `MuxSessionHandle` is `Deref` révén újrahasználja a `MpSessionHandle`-t, a stream-, datagram-, kézfogási és statisztikai metódusok csupán egyszer valósulnak meg:

- `open_stream` / `send` / `recv`: megbízható streamek.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: megbízhatatlan datagramok.
- `close`: grációs lezárás.
- `wait_established` / `is_established`: kézfogás befejeződésének várakozása vagy lekérdezése.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statisztikák és útvonal-snapshotok.
- `handle()`: `MpShardHandle` megszerzése.

### `MpShardHandle`

Magközi koregorok és reaktor közötti korlátos kezelő, `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram-adásvétel és `close` támogatással. Megakadályozza, hogy az `Rc<RefCell<_>>` munkamenet-állapot a reaktor szálán kívülre kerüljön.

### `HioMpMux` és `MuxSessionHandle`

`HioMpMux` obfuszkált munkamenet-azonosító alapján újrahasznosít egy megosztott UDP-portot és egy TCP figyelőportot:

- `new(udp_li, tcp_listener_li)`: egyetlen szálú multiplexor elindítása.
- `register(key, cfg)`: `ObfsKey` alapján munkamenet regisztrálása, `MuxSessionHandle` visszatérítéssel.
- `attach_udp_link` / `attach_tcp_link`: vándorló vagy fallback hordozót meglévő munkemenethez csatol.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: adminisztrációs felületű lekérdezések.
- `send_punch`: obfuszkált fúró-érvényesítő csomag kiküldése a megosztott UDP socketen keresztül.
- `dial_mux_tcp`: a távoli vég megosztott TCP figyelőportjára dialál, és elvégzi a hitelesítést.

`MuxSessionHandle`: `HioMpMux`-ben regisztrált egymunkamenetes kezelő:

- `session_id()`: regisztrált munkamenet azonosítója.
- `path_cnt()`: a multiplexoron keresztül regisztrált jelenlegi útvonalak száma.
- A többi stream-, datagram-, kézfogási és statisztikai metódus `Deref` révén újrahasznosítja a `MpSessionHandle`-t.

`mux_driver_cfg`, `mux_runtime_builder` és `tcp_rx_cap`: szerver oldali ajánlott konfigurációt ad.

### Fúró-házigazda

`HioPunchHost`: a [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) `PunchHost` implementációja, UDP-kötést, portpoolt, TCP egyszeri megnyitást, alvást és órát biztosít, így a fúróstratégiák közvetlenül valódi socketeken futtathatóak.

`ObfsPunchHost::new(key, dir_client)`: az említett alapra [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) réteget helyez, így minden fúróstratégia obfuszkált csatornán átlátszóan működik; `new_aead256`: irányos AES-256-GCM kulcsot használ.

### Kapcsolódó crate-ek

- [hio](https://atomgit.com/net3/hio): alrétegű befejezés-alapú aszinkron futtatókörnyezet és socketek.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): többútválasztó protokoll állapotgépe.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): csatorna-absztrakció és puffert trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): obfuszkálás és AEAD burkolat.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): fúróstratégiák és koordináció.

## Teljesítménymérés részletei

${ ./bench/detail.md }
