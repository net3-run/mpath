# Multipath-pålidelig transportprotokol

`MpSession` er en I/O-fri multipath-pålidelig transportstatsmaskine: kallesiden indgiver modtagne datagrammer og `Instant`, og henter datagrammer til afsendelse. Håndtryk, uafhængige pakkenummersområder pr. path, selektiv retransmission tværs over paths, strømscheduling og købelastningsstyring udføres alle i statsmaskinen.

Samme session kan vælge `Control` / `Highspeed` / `Smooth` afsendelseskantale pr. strøm, og hver path vedligeholder en højhastigheds- og en jævn købelastningsstyringskanal; paths kan tilføjes, pensioneres, overtages på stedet og genbindes – anvendes til multiple netkort, roaming og fejlomkaldelse.

Kernekomponenten er uafhængig af asynkrone runtime. Wireformatet genbruger [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), købelastningsalgoritmerne genbruger [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), asynkron drivseej [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og [hio](https://atomgit.com/net3/hio).

## Ydeevne

${ ./bench/overview.md }

## Brug og grænseflader

```rust
//! Demo viser, hvordan to `MpSession`-modpartere oprettes på en hukommelsessløjfequeue uden runtime, og udveksler data.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Henter datagrammer til afsendelse i denne runde og giver hver pakke videre til modparten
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

  // Serveren har forudindstillet lokal port, klienten tilføjer serverens path aktivt
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Rundsomgang håndtryk, indtil begge parter er i Active-tilstand
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Åbner en hurtig, ordnet strøm, skriver og afslutter
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Driver modpartens reassemblering, henter den fulde blok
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

`new(role, cfg, local_port_li, now)` opretter en session; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` spørger efter forbindelsesstatus.

Dataindgang er `on_datagram(path_id, &[u8], now)` og nul-kopieringens `on_datagram_bytes(path_id, Bytes, now)`, returnværdien er forbrugte bytes. Dataudgang er `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, eller brug af `TxSink`'s `poll_transmit_into` til at skrive direkte i kallesidens bufferpulje. `next_timer(now)` returnerer det næste tidspunkt, hvor der skal drives.

Strøminterface: `open_stream(class, ordered)` opretter en strøm, `queue_send` / `queue_send_or_return` skriver, `finish_stream` afslutter afsendelse, `poll_chunk` henter `Chunk { stream, data, fin }`, `set_stream_class` kan skifte kanal på stedet for aktive strømme.

Sessionniveau uforlidelige datagrammer håndteres af `max_datagram_payload`, `queue_datagram` og `poll_datagram`.

### Path-management

`add_path` / `add_path_with_caps` / `add_path_with_meta` tilføjer en path og returnerer path-nummeret. `add_path_with_meta` vælger indledende MTU og opdagelsesgrænse baseret på adressefamilie: IPv4 starter fra 1340 bytes, grænse 1472; IPv6 starter fra 1200 bytes, grænse 1452; jumbo-frame-hint kan nå 8972. Med `MAY_FRAGMENT` overhopper opadsondethed; hvis fragmentering understøttes, snævrer `on_path_emsgsize` den øvre grænse med nul RTT, hvorefter der sondes opad med lokalitet og tidlig-stop-størrelse. Når små pakker virker normalt, men store pakker tabes konsekvent, identificeres en sort hule, nedsættes til 1200 og sondes med 3, 8, 15, 30 sekunders forsinkelse.

- `add_path_at` overtager en pensioneret slot på stedet med en ny link og bevarer linjens pakkenummer-tilstand.
- `retire_path` / `retire_stale_path` pensionerer en angivet eller langvarigt responsløs path, `free_path_slot_cnt` undersøger genbrugsbare slots.
- `rebind_path` genbinder modparten efter en adresseændring, `find_rebind_path` finder paths, der kan genbindes.
- `on_path_lost` markerer en path som tabt, `drain_path` lukker efter at have drænet pakker undervejs.
- `register_peer_addr` / `is_known_peer` vedligeholder accepterede modpartsadresser, `observed_addr` / `announce_observed_addr` håndterer NAT-observerede adresser.

### Strømme, købelastning og datagrammer

`StreamClass` opdeles i `Control` (signalering og katalog), `Highspeed` (forgrundsbatch) og `Smooth` (baggrund og lav forsinkelse); scheduling-rækkefølgen er `Control > Highspeed > Smooth`, `Smooth` bevarer en hungersdødsbunden. `set_congestion_mode(mode, now)` skifter `mpath-cc`-tilstand for alle ikke-pålidelige paths.

`PathState` er `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` afslører, om pathen stadig kan bære trafik. `CloseReason` skelner mellem normal lukning, timeout, travlhed, protokollejlæg, afvisning, versionsmismatch og sessionsmismatch.

### Observabilitet

`stats()` returnerer `SessionStats`, der indeholder tilstand, sessionnummer, antal paths, aktive paths, vinduer og in-flight-bytes, leveringsrate og pacing-rate, minimum `srtt`, maksimum køforsinkelse, værste tabrate, retransmitterede pakker, modtagebuffer og afsendeskø.

`path_stat_into(&mut Vec<PathStat>)` udfylder per-path-snapshot, felterne omfatter `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` giver enkeltfelter.

### Wireformat og FEC

`wire`-modulet eksporterer 11-bytes pakkehead, sammensætbare rammer, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` og `PacketKind`-typer, der kan konstrueres eller inspiceres uden session.

`fec`-modulet eksporterer `FecEncoder`, `FecDecoder` og `FecParityFrame`, og giver gruppebaseret fremadrettede fejlkorrektion uden for sessionen; `MpConfig`'s `fec_group_len` og `fec_parity_cnt` styrer standardforholdet i sessionen.

### Konfiguration

| Felt                               | Standardværdi  | Betydning                               |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Indledende og maks. MTU                 |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Sessionvindue                           |
| `path_max`                         | 32             | Path-grænse                             |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Forsinket og nedspilget anerkendelse    |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Keepalive og idle-timeout               |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC-gruppe og parity-pakker             |
| `cc`                               | Standard       | Path-købelastningsstyringskonfiguration |

## Ydeevnemålingsdetaljer

${ ./bench/detail.md }
