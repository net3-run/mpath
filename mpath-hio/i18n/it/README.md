# Livello di adattamento del trasporto multipath basato su hio

`mpath-hio` collega le sessioni sans-I/O di [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) al runtime [hio](https://atomgit.com/net3/hio).

Un task reactor detiene lo stato della sessione; diversi task di invio/ricezione guidano i link sottostanti; i chiamanti inter-thread comunicano con il reactor tramite maniglie di shard con limite. Questo crate si limita all'adattamento: pool di pagine zero-copy, vettori UDP/TCP, multiplexing di porte condivise e host di perforazione, senza rieseguire il runtime e la schedulazione di hio.

## Confronto delle prestazioni

${ ./bench/overview.md }

## Utilizzo e interfaccia

```rust
//! Dimostra come stabilire una sessione multipath UDP a doppio link nel runtime hio e trasferire un flusso.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Il server binda due link UDP sulla porta 0; la porta viene realmente occupata solo dopo l'accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Il client binda due link allo stesso indirizzo e stabilisce due path simmetriche con gli indirizzi effettivi del server
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Apre un flusso ordinato ad alta velocità; dopo l'invio chiude immediatamente la direzione di scrittura con FIN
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
    println!("Ricevuti {} byte", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Il codice completo è in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` e `LocalSlabPool`

`SlabPage` è una pagina riutilizzabile da arena thread-locale; `SLAB_CAP` è 2 KiB. Implementa `mpath_link::OwnedBuf` e registra lo spazio riservato tramite cursore di intestazione:

- `clear` / `copy_from` / `try_copy_from`: riscrive il contenuto riutilizzando lo stesso blocco di memoria.
- `reserve_head` / `advance` / `unadvance`: aggiunge o rimuove l'intestazione in-place sul link senza spostare il payload.
- `prepare_for_rx` / `prepare_len`: prepara lunghezza e intervallo scrivibile prima della ricezione.

`LocalSlabPool::new(prealloc)` prealloca l'arena, `take` preleva la pagina predefinita, `take_for(cap)` preleva la pagina più piccola in grado di contenere `cap`, `SlabPage` viene restituita immediatamente al pool al `Drop`, `trim_idle_rss` restituisce le pagine fisiche al sistema quando è inattivo.

### Vettori UDP e TCP

`HioUdpLink` incapsula un socket UDP ottimizzato e implementa `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: un singolo socket o un pool sequenziale di porte.
- `bind_reuse_port`: condivide la stessa porta tra worker multi-core, delegando al kernel la distribuzione per flusso.
- Allo stato di costruzione rileva GSO e `UDP_GRO` di Linux; `with_mtu` sovrascrive l'MTU del percorso annunciato.
- `set_ttl` imposta il TTL IPv4 o il hop-count IPv6; `set_ecn` commuta il marcatore ECN in uscita.

`TcpLink` fornisce un flusso affidabile con framing `[u16_be lunghezza | payload]`, dichiara `LinkCaps::RELIABLE_STREAM` e supporta l'invio e la ricezione inquadrate tramite un header riservato di 2 byte e un buffer di adattamento zero-copy `BytesMut` (offre inoltre `recv_frame_bytes_mut` per estrarre direttamente un frame `BytesMut` controllabile). `connect` stabilisce la connessione, `connect_reuse` e `sim_open_reuse` supportano l'apertura simultanea TCP, `TcpListener::bind` e `accept` accettano le connessioni. `TcpError` e `TcpResult` aggregano gli errori.

### `HioMpConn` e `HioMpListener`

`HioMpConn` è la maniglia di connessione per una singola sessione; il reactor sottostante continua a girare fino alla chiusura:

- `connect(link_li, peer_addr_li, cfg)`: il client effettua il dial; le path vengono stabilite a coppie per `(link, peer_addr)`.
- `listen(link_li, cfg)`: il server crea una sessione sul link già bindato.
- `from_punched(role, path_li, cfg)`: utilizza direttamente la `PunchedPath` ottenuta dalla perforazione, mantenendo la corrispondenza uno-a-uno tra locale e remoto.
- `handle()`: restituisce `&MpShardHandle` per worker inter-core.
- `local_addr_li()`: indirizzo di binding del link sottostante.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: aggiunge path in modo hot a una sessione in esecuzione.
- `path_delivered_li()` / `path_rx_byte_li()`: byte acked / RX cumulati per path.
- `telemetry()`: maniglia di lettura telemetry non possessiva.
- `into_handle()`: consuma la maniglia e restituisce `MpShardHandle` per il trasferimento inter-thread.

`HioMpListener::plan(addr, port_cnt, cfg)` registra solo il piano di binding; `accept` binda le porte nel runtime hio e restituisce un `HioMpConn<HioUdpLink>` di server; `plan_addr_li` consente il riutilizzo di un indirizzo specifico.

### Maniglia di sessione condivisa `MpSessionHandle`

`HioMpConn` e `MuxSessionHandle` riusano entrambi `MpSessionHandle` tramite `Deref`; i metodi per flussi, datagramma, handshake e statistiche sono implementati una sola volta:

- `open_stream` / `send` / `recv`: flusso affidabile.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: datagramma inaffidabile.
- `close`: chiusura elegante.
- `wait_established` / `is_established`: attende o verifica il completamento dell'handshake.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistiche e snapshot delle path.
- `handle()`: restituisce `MpShardHandle`.

### `MpShardHandle`

Maniglia con limite tra coroutine inter-core e reactor; supporta `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, invio/ricezione datagramma e `close`. Evita di portare lo stato di sessione `Rc<RefCell<_>>` fuori dal thread del reactor.

### `HioMpMux` e `MuxSessionHandle`

`HioMpMux` riusa una porta UDP condivisa e una porta TCP di ascolto in base all'ID di sessione offuscato:

- `new(udp_li, tcp_listener_li)`: avvia il multiplexer a thread singolo.
- `register(key, cfg)`: registra una sessione con `ObfsKey` e restituisce `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: aggancia un vettore di roaming o fallback a una sessione esistente.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: query del piano di gestione.
- `send_punch`: invia un pacchetto di perforazione offuscato dal socket UDP condiviso.
- `dial_mux_tcp`: effettua il dial sulla porta TCP condivisa del peer e completa l'autenticazione.

`MuxSessionHandle` è la maniglia di sessione singola registrata in `HioMpMux`:

- `session_id()`: numero della sessione registrata.
- `path_cnt()`: numero corrente di path registrate tramite il multiplexer.
- Gli altri metodi per flussi, datagramma, handshake e statistiche riusano `MpSessionHandle` tramite `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` e `tcp_rx_cap` forniscono la configurazione consigliata per il server.

### Host di perforazione

`HioPunchHost` implementa `PunchHost` di [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), fornendo binding UDP, pool di porte, TCP simultaneous open, sleep e clock, consentendo alle strategie di perforazione di girare direttamente su socket reali.

`ObfsPunchHost::new(key, dir_client)` aggiunge un livello [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) sopra, rendendo tutte le strategie di perforazione trasparenti su link offuscati; `new_aead256` utilizza una chiave AES-256-GCM direzionale.

### Crate correlate

- [hio](https://atomgit.com/net3/hio): runtime asincrono a completamento e socket sottostanti.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): macchina a stati del protocollo multipath.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): astrazione del link e trait di buffering.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): offuscamento e wrapper AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): strategie e coordinamento della perforazione.

## Dettaglio della valutazione delle prestazioni

${ ./bench/detail.md }
