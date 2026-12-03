# Protocollo di trasmissione affidabile multipath

`MpSession` è una macchina a stati di trasmissione affidabile multipath senza I/O: il chiamante fornisce i datagrammi ricevuti e `Instant`, e ne estrae i datagrammi da inviare. Handshake, spazi di numeri di pacchetto indipendenti per percorso, ritrasmmissione selettiva inter-percorso, schedulazione dei flussi e controllo della congestione sono tutti completati all'interno della macchina a stati.

Nella stessa sessione è possibile selezionare per flusso il canale di invio `Control` / `Highspeed` / `Smooth`; ogni percorso mantiene due canali di controllo della congestione (ad alta velocità e smooth). I percorsi possono essere aggiunti, dismessi, riassegnati in place e ri-bindati, per multi-NIC, roaming e failover.

Il core non dipende da un runtime asincrono. Il formato wire riutilizza [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), gli algoritmi di congestione riutilizzano [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc); il driver asincrono si trova in [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) e [hio](https://atomgit.com/net3/hio).

## Prestazioni

${ ./bench/overview.md }

## Uso e interfaccia

```rust
//! Demo: stabilisce due peer `MpSession` senza runtime su una coda loopback in memoria e scambia dati.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Estrae i datagrammi da inviare in questo giro e li passa al peer un pacchetto alla volta
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // Il server preconfigura la porta locale; il client aggiunge attivamente il percorso del server
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Handshake di andata e ritorno finché entrambi non entrano in Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Apre uno stream ad alta velocità ordinato, scrive e termina
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Guida il peer a riassemblare e ne estrae i chunk completi
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` crea la sessione; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` interrogano lo stato della connessione.

L'ingresso dati è `on_datagram(path_id, &[u8], now)` e la versione zero-copy `on_datagram_bytes(path_id, Bytes, now)`; il valore restituito è il numero di byte consumati. L'uscita dati è `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, oppure `poll_transmit_into` con `TxSink` per scrivere in place nel buffer pool del chiamante. `next_timer(now)` restituisce il prossimo istante in cui è necessario attivare il timer.

Interfaccia flussi: `open_stream(class, ordered)` crea uno stream, `queue_send` / `queue_send_or_return` scrive, `finish_stream` termina l'invio, `poll_chunk` estrae `Chunk { stream, data, fin }`, `set_stream_class` consente di cambiare canale in place su uno stream attivo.

I datagrammi non affidabili a livello di sessione sono gestiti da `max_datagram_payload`, `queue_datagram` e `poll_datagram`.

### Gestione percorsi

`add_path` / `add_path_with_caps` / `add_path_with_meta` aggiungono un percorso e restituiscono il numero del percorso. `add_path_with_meta` seleziona il MTU iniziale e il limite di probe in base alla famiglia di indirizzi: IPv4 parte da 1340 byte con limite 1472, IPv6 parte da 1200 byte con limite 1452; con hint di frame jumbo fino a 8972. Con `MAY_FRAGMENT` si salta la probe in salita; se si supporta il no-fragment, `on_path_emsgsize` restringe il limite superiore a zero RTT, poi si probe in salita con step di plateau e early stopping. Se i pacchetti piccoli passano normalmente ma quelli grandi vengono persi in modo consecutivo, si rileva un black hole: si riporta a 1200 e si riprobe con backoff di 3, 8, 15, 30 secondi.

- `add_path_at` riassegna in place uno slot dismesso con un nuovo link, preservando lo stato dei numeri di pacchetto del percorso.
- `retire_path` / `retire_stale_path` dismettono un percorso specificato o con assenza di risposta prolungata; `free_path_slot_cnt` interroga gli slot recuperabili.
- `rebind_path` ri-binda il peer dopo un cambio di indirizzo; `find_rebind_path` cerca percorsi ri-bindebili.
- `on_path_lost` marca il percorso come perso; `drain_path` chiude dopo aver svuotato i pacchetti in transito.
- `register_peer_addr` / `is_known_peer` mantengono gli indirizzi peer accettabili; `observed_addr` / `announce_observed_addr` gestiscono gli indirizzi osservati NAT.

### Flussi, congestione e datagrammi

`StreamClass` distingue `Control` (segnalazione e directory), `Highspeed` (batch in primo piano) e `Smooth` (background e bassa latenza); l'ordine di schedulazione è `Control > Highspeed > Smooth`, `Smooth` mantiene un floor anti-starvation. `set_congestion_mode(mode, now)` cambia la modalità `mpath-cc` per tutti i percorsi non affidabili.

`PathState` è `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` verifica se il percorso può ancora trasportare traffico. `CloseReason` distingue chiusura normale, timeout, busy, errore di protocollo, rifiuto, mismatch di versione e mismatch di sessione.

### Osservabilità

`stats()` restituisce `SessionStats`, contenente stato, numero di sessione, numero di percorsi, numero di percorsi attivi, finestra e byte in transito, velocità di delivery e velocità di pacing, `srtt` minimo, latenza di coda massima, perdita di pacchetti peggiore, numero di ritrasmessi, buffer di ricezione e coda di invio.

`path_stat_into(&mut Vec<PathStat>)` popola uno snapshot per percorso; i campi includono `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` forniscono query su singoli campi.

### Formato wire e FEC

Il modulo `wire` esporta l'header di 11 byte, frame componibili, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` e il tipo `PacketKind`, consentendo di costruire o ispezionare pacchetti al di fuori della sessione.

Il modulo `fec` esporta `FecEncoder`, `FecDecoder` e `FecParityFrame`, fornendo FEC a blocchi al di fuori della sessione; `fec_group_len` e `fec_parity_cnt` in `MpConfig` controllano il rapporto predefinito all'interno della sessione.

### Configurazione

| Campo                              | Valore predefinito | Significato                                                 |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472        | MTU iniziale e limite                                       |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB     | Finestra di sessione                                        |
| `path_max`                         | 32                 | Limite massimo percorsi                                     |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16          | Riconoscimento ritardato e a frequenza ridotta              |
| `keepalive` / `idle_timeout`       | 15 s / 60 s        | Keepalive e timeout di inattività                           |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0              | Dimensione gruppo FEC e numero di pacchetti di parità       |
| `cc`                               | predefinito        | Configurazione del controllo della congestione per percorso |

## Dettaglio benchmark prestazionali

${ ./bench/detail.md }
