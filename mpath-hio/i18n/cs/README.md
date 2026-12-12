# Adaptiva vrstva vícecestného přenosu na základě hio

`mpath-hio` napojuje seshory sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) na běhové prostředí [hio](https://atomgit.com/net3/hio).

Úloha reaktoru drží stav seshoru, několik úloh odesílání a přijímání řídí nižší vrstvu vazeb, volající z jiného vlákna komunikuje s reaktorem přes omezený šarďový úchyt. Tento crate pouze adaptuje: pool nulokopírovacích stránek, nosné vrstvy UDP/TCP, sdílené multiplexování portů a host pro propichování, nepřepisuje běhové prostředí a plánovač hio.

## Srovnání výkonu

${ ./bench/overview.md }

## Použití a rozhraní

```rust
//! Demonstrace vytvoření dvojice UDP vícecestných seshorů v běhovém prostředí hio a přenosu jednoho proudu.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Server váže dvě UDP vazby na port 0, skutečné obsazení portu proběhne až po accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Klientská stránka váže dvě vazby na stejnou adresu a vytvoří symetrické dva cesty podle skutečné adresy serveru
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Otevře řazený vysokorychlostní proud, po odeslání okamžitě uzavře zapisovací směr s FIN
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
    println!("Přijato {} bajtů", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Úplný kód viz [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` a `LocalSlabPool`

`SlabPage` je znovu použitelná stránka z thread-locálního arena, `SLAB_CAP` je 2 KiB. Implementuje `mpath_link::OwnedBuf` a v záhlaví uchovává kurzor rezervovaného prostoru:

- `clear` / `copy_from` / `try_copy_from`: překládá obsah do stejné paměti.
- `reserve_head` / `advance` / `unadvance`: přidávání a odebírání záhlaví in-place na vazbě bez přepisu dat.
- `prepare_for_rx` / `prepare_len`: příprava délky a zápisného intervalu před přijetím.

`LocalSlabPool::new(prealloc)` předem alokuje arénu, `take` vezme výchozí stránku, `take_for(cap)` vezme nejmenší stránku schopnou pojmout `cap`, `SlabPage` se při `Drop` okamžitě vrací do poolu, `trim_idle_rss` při nečinnosti vrací fyzické stránky systému.

### Nosné vrstvy UDP a TCP

`HioUdpLink` obaluje ladovanou UDP socket a implementuje `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: jednotlivá socket nebo portový pool.
- `bind_reuse_port`: sdílení stejného portu mezi workerami na více jadrech, jádro distribuuje podle proudu.
- Při konstrukci detekuje GSO a Linux `UDP_GRO`; `with_mtu` přepíše ohlášenou MTU cesty.
- `set_ttl` nastaví IPv4 TTL nebo IPv6 skok, `set_ecn` přepne odchozí ECN označení.

`TcpLink` poskytuje spolehlivé toky s razírováním ve formátu `[u16_be délka | payload]`, deklaruje `LinkCaps::RELIABLE_STREAM` a pomocí 2bajtového rezervovaného hlavičkového pole i zero-copy adaptéru bufru `BytesMut` podporuje razírovací odesílání a příjem (dále nabízí `recv_frame_bytes_mut`, který přímo vyjme ovladatelný rámec `BytesMut`). `connect` naváže spojení, `connect_reuse` a `sim_open_reuse` podporují simultánní otevření TCP, `TcpListener::bind` a `accept` přijímají připojení. `TcpError` a `TcpResult` slouží k agregaci chyb.

### `HioMpConn` a `HioMpListener`

`HioMpConn` je úchyt jednoho seshorového spojení, spodní reaktor běží dál až do zavření:

- `connect(link_li, peer_addr_li, cfg)`: klientský dial, cesty se vytvářejí ve dvojicích podle `(link, peer_addr)`.
- `listen(link_li, cfg)`: server vytvoří seshor na již svázané vazbě.
- `from_punched(role, path_li, cfg)`: přímo používá `PunchedPath` z propichování, zachovává 1:1 příslušnost lokální a vzdálené.
- `handle()`: získá `&MpShardHandle` pro worker na jiném jádru.
- `local_addr_li()`: adresa svazání spodní vazby.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: dynamické přidávání cesty do běžícího seshoru.
- `path_delivered_li()` / `path_rx_byte_li()`: kumulativní acked / přijatá bajty pro každou cestu.
- `telemetry()`: telemetrický čtenářský úchyt bez držení.
- `into_handle()`: spotřebuje úchyt, vezme `MpShardHandle` pro přesun mezi vlákny.

`HioMpListener::plan(addr, port_cnt, cfg)` pouze zaznamená plán svazání, `accept` váže porty v běhovém prostředí hio a vrátí serverový `HioMpConn<HioUdpLink>`; `plan_addr_li` umí znovu použít zadanou adresu.

### Sdílený seshorový úchyt `MpSessionHandle`

`HioMpConn` i `MuxSessionHandle` přes `Deref` sdílejí `MpSessionHandle`, metody pro proudy, datagramy, uvolování a statistiku se implementují pouze jednou:

- `open_stream` / `send` / `recv`: spolehlivé proudy.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: nespolehlivé datagramy.
- `close`: jemné zavření.
- `wait_established` / `is_established`: čekání nebo dotaz na dokončení uvolování.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistiky a snapshot cesty.
- `handle()`: získá `MpShardHandle`.

### `MpShardHandle`

Omezený úchyt mezi workerem na jiném jádru a reaktorem, podporuje `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagramové odesílání a přijímání a `close`. Zabraňuje úniku seshorového stavu `Rc<RefCell<_>>` z vlákna reaktoru.

### `HioMpMux` a `MuxSessionHandle`

`HioMpMux` podle zašifrovaného seshorového ID sdílí společný UDP port a jeden TCP slyšací port:

- `new(udp_li, tcp_listener_li)`: spustí jednovláknový multiplexer.
- `register(key, cfg)`: registruje seshor s `ObfsKey`, vrátí `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: připojí putující nebo záložní nosič ke stávajícímu seshoru.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: správcovské dotazy.
- `send_punch`: odešle zašifrovaný propichovací paket přes sdílený UDP socket.
- `dial_mux_tcp`: naváže spojení na vzdálený sdílený TCP slyšací port a dokončí autentizaci.

`MuxSessionHandle` je úchyt jednoho seshoru registrovaného v `HioMpMux`:

- `session_id()`: číslo registrovaného seshoru.
- `path_cnt()`: aktuální počet cest registrovaných přes multiplexer.
- Zbývající metody pro proudy, datagramy, uvolování a statistiku se přes `Deref` sdílejí s `MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` a `tcp_rx_cap` poskytují doporučené serverové konfigurace.

### Host pro propichování

`HioPunchHost` implementuje `PunchHost` z [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), nabízí UDP svázání, portový pool, současné otevření TCP, spánek a hodiny, takže strategie propichování běží přímo na skutečných socketech.

`ObfsPunchHost::new(key, dir_client)` na tomto hostu přidá další vrstvu [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs), takže všechny strategie propichování pracují transparentně na zašifrované vazbě; `new_aead256` používá směrový klíč AES-256-GCM.

### Související crate

- [hio](https://atomgit.com/net3/hio): spodní vrstva kompletního asynchronního běhového prostředí a socketů.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): vícecestný protokolový stavový automat.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstrakce vazby a buffer trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): zašifrování a AEAD obal.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): strategie a koordinace propichování.

## Podrobnosti výkonového testování

${ ./bench/detail.md }
