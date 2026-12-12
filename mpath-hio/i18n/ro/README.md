# Strat de adaptare pentru transmitere multi-path bazat pe hio

`mpath-hio` conectează sesiunile sans-I/O din [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) la runtime-ul [hio](https://atomgit.com/net3/hio).

O sarcină reactor deține starea sesiunii, mai multe sarcini de trimitere/recepere conduc legăturile de bază, iar apelatorii inter-thread comunică cu reactorul prin mânere de fragmente cu limită. Acest crate doar adaptează: pool de pagini zero-copy, suporturi UDP/TCP, multiplexare pe port partajat și gazdă de perforare, fără a reimplementa runtime-ul și planificarea hio.

## Comparare de performanță

${ ./bench/overview.md }

## Utilizare și interfață

```rust
//! Demonstrează stabilirea unei sesiuni multi-path UDP pe două legături și transmiterea unui flux pe runtime-ul hio.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Servorul leagă două legături UDP pe portul 0; porții sunt ocupate efectiv abia după accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Clientul leagă două legături pe aceeași adresă și stabilește două căi simetrice folosind adresele reale ale serverului
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Deschide un flux ordonat de viteză mare, trimite și apoi închide imediat direcția de scriere cu FIN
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
    println!("Primit {} octeți", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Codul complet este în [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` și `LocalSlabPool`

`SlabPage` este o pagină reutilizabilă din arena thread-local, `SLAB_CAP` este 2 KiB. Implementează `mpath_link::OwnedBuf` și folosește un cursor de cap pentru a înregistra spațiul rezervat:

- `clear` / `copy_from` / `try_copy_from`: rescrie conținutul în aceeași porțiune de memorie.
- `reserve_head` / `advance` / `unadvance`: adaugă/elimină antetul pe loc pe legătură, fără a muta încărcătura.
- `prepare_for_rx` / `prepare_len`: pregătește lungimea și intervalul scriabil înaintea recepției.

`LocalSlabPool::new(prealloc)` prealocă arena, `take` obține pagina implicită, `take_for(cap)` obține cea mai mică pagă care poate găzdui `cap`, `SlabPage` este restituită imediat în pool la `Drop`, iar `trim_idle_rss` returnează paginile fizice către sistem în stare de așteptare.

### Suporturi UDP și TCP

`HioUdpLink` înfășoară un socket UDP optimizat și implementează `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: un singur socket sau un pool de porți secvențial.
- `bind_reuse_port`: permite worker-ilor multi-nucleu să partajeze aceeași portă, cu distribuție per flux de către nucleu.
- La construcție detectează GSO și `UDP_GRO` Linux; `with_mtu` suprascrie MTU-ul de cale anunțat.
- `set_ttl` setează TTL IPv4 sau numărul de hop-uri IPv6, `set_ecn` comută marcajul ECN în ieșire.

`TcpLink` oferă un flux fiabil cu structurare pe cadre `[u16_be lungime | sarcină]`, declară `LinkCaps::RELIABLE_STREAM` și susține transmiterea și primirea de cadre printr-un antet rezervat de 2 octeți și un buffer adaptiv `BytesMut` zero-copy (oferă, de asemenea, `recv_frame_bytes_mut` pentru a extrage direct un cadru `BytesMut` controlabil). `connect` stabilește legătura, `connect_reuse` și `sim_open_reuse` suportă deschiderea simultană TCP, iar `TcpListener::bind` și `accept` acceptă conexiuni. `TcpError` și `TcpResult` centralizează erorile.

### `HioMpConn` și `HioMpListener`

`HioMpConn` este un mâner de conexiune pentru o singură sesiune; reactorul de bază rulează până la închidere:

- `connect(link_li, peer_addr_li, cfg)`: clientul diază, căile se stabilesc pe perechi `(link, peer_addr)`.
- `listen(link_li, cfg)`: serverul creează o sesiune pe legătura deja legată.
- `from_punched(role, path_li, cfg)`: folosește direct `PunchedPath` obținut prin perforare, menținând corespondența unu-la-unu local-remote.
- `handle()`: obține `&MpShardHandle` pentru worker-ul inter-nuclear.
- `local_addr_li()`: adresa de legare a legăturii de bază.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: adaugă căi la o sesiune în funcțiune.
- `path_delivered_li()` / `path_rx_byte_li()`: acumulează octeții acked / RX pe cale.
- `telemetry()`: mâner de citire telemetry non-păstrat.
- `into_handle()`: consumă mânerul și preia `MpShardHandle` pentru mutare inter-thread.

`HioMpListener::plan(addr, port_cnt, cfg)` înregistrează doar planul de legare; la `accept` se leagă porturile în runtime-ul hio și se returnează un server-side `HioMpConn<HioUdpLink>`; `plan_addr_li` poate reutiliza o adresă specificată.

### Mâner de sesiune partajat `MpSessionHandle`

Atât `HioMpConn`, cât și `MuxSessionHandle` reutilizează `MpSessionHandle` prin `Deref`; metodele de flux, datagramă, handshake și statistică se implementează o singură dată:

- `open_stream` / `send` / `recv`: flux fiabil.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagramă nefiabilă.
- `close`: închidere grațioasă.
- `wait_established` / `is_established`: așteaptă sau interoghează finalizarea handshake-ului.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistici și instantanee de cale.
- `handle()`: obține `MpShardHandle`.

### `MpShardHandle`

Mâner cu limită între co-routinele inter-nucleare și reactor, suportă `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, trimitere/recepere datagramă și `close`. Evită scoaterea stării de sesiune `Rc<RefCell<_>>` din thread-ul reactor-ului.

### `HioMpMux` și `MuxSessionHandle`

`HioMpMux` reutilizează portul UDP partajat și un port de ascultare TCP pe baza ID-ului de sesiune obfuzat:

- `new(udp_li, tcp_listener_li)`: pornește multiplexorul single-thread.
- `register(key, cfg)`: înregistrează o sesiune cu `ObfsKey`, returnează `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: atașează un suport de roaming sau fallback la o sesiune existentă.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: interogări de plan de management.
- `send_punch`: trimite un pachet de sondare a perforării obfuzat din socket-ul UDP partajat.
- `dial_mux_tcp`: diază portul TCP de ascultare partajat al partenerului și completează autentificarea.

`MuxSessionHandle` este mânerul pentru o singură sesiune înregistrată în `HioMpMux`:

- `session_id()`: numărul de sesiune înregistrată.
- `path_cnt()`: numărul curent de căi înregistrate prin multiplexor.
- Celelalte metode de flux, datagramă, handshake și statistică reutilizează `MpSessionHandle` prin `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` și `tcp_rx_cap` furnizează configurația recomandată pentru server.

### Gazdă de perforare

`HioPunchHost` implementează `PunchHost` din [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), oferind legare UDP, pool de porți, deschidere simultană TCP, somn și ceas, permițând ca strategiile de perforare să ruleze direct pe socket-uri reale.

`ObfsPunchHost::new(key, dir_client)` adaugă un strat suplimentar de [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) peste acesta, făcând ca toate strategiile de perforare să funcționeze transparent pe legături obfuzate; `new_aead256` utilizează chei AES-256-GCM direcționale.

### Crate-uri conexe

- [hio](https://atomgit.com/net3/hio): runtime-asincron complet de bază și socket-uri.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): mașină de stări a protocolului multi-path.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstractizare a legăturilor și trăsături de buffer.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): obfuzare și învelire AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): strategii de perforare și coordinare.

## Detalii ale evaluării de performanță

${ ./bench/detail.md }
