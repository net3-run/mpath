# Flersti påliteleg overføringsprotokoll

`MpSession` er ein utan I/O statusmaskin for flersti påliteleg overføring: kallar sender inn mottatte datagram og `Instant`, og hentar ut datagram til sending. Handslag, uavhengig pakkenummerserium per sti, selektivt gjensending over stiar, straumskeding og kønstrørkontroll blir alle utfyrde innan statusmaskina.

Same sesjon kan velje `Control` / `Highspeed` / `Smooth` sendekanalar per straum, kvar sti vedlikeheld to kønstrørkanalar, rask og jamn; stiar kan leggjast til, avlønast, te over på staden og bindast om, for fleire netkort, vandring og feilovergang.

Kernen er ikkje avhengig av asynkron kjøringsramme. Linjeformatet gjenbrukar [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), kønstrøralgoritmen gjenbrukar [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), asynkron drivar finn ein i [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og [hio](https://atomgit.com/net3/hio).

## Prestasjon

${ ./bench/overview.md }

## Bruk og grensesnitt

```rust
//! Demonstrerer å opprette to kjøringsramme-frie `MpSession`-motparter over ein minne-loopp-ko, og utskifte data.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Henta ut datagram til sending denne runden, leverer pakke for pakke til motparten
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

  // Tenaren presetter lokal port, klienten legg aktivt til tenarstien
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Handslag fram og til baks, inntil begge partar kome inn i Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Opne rask ordenleg straum, skriv og avslutt
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Driv motparten sin gjenoppbygging, hent ut heile blokka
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

`new(role, cfg, local_port_li, now)` oppretter sesjon; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` spør om tilkonningsstatus.

Datatilgang er `on_datagram(path_id, &[u8], now)` og nullkopiering `on_datagram_bytes(path_id, Bytes, now)`, retneverdi er talet på forbrukte byte. Datagjeng er `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, eller bruk `TxSink` sin `poll_transmit_into` for å skrive på staden i kallar sin bufferpulje. `next_timer(now)` gir neste tidspunkt som krev driv.

Straumgrensesnitt: `open_stream(class, ordered)` oppretter straum, `queue_send` / `queue_send_or_return` skriv, `finish_stream` sluttar sending, `poll_chunk` hentar `Chunk { stream, data, fin }`, `set_stream_class` kan skifte kanal for aktiv straum på staden.

Sessjonsnivå upåliteleg datagram handterast av `max_datagram_payload`, `queue_datagram` og `poll_datagram`.

### Stihantering

`add_path` / `add_path_with_caps` / `add_path_with_meta` legg til stiar og gjev att stinummer. `add_path_with_meta` vel start MTU og utdjuksingstak etter adressefamilie: IPv4 startar frå 1340 byte, tak 1472, IPv6 startar frå 1200 byte, tak 1452, jomfrutak kan gå opp til 8972. Ved `MAY_FRAGMENT` hoppast oppdjuksing over; ved stotte for ikkje fragmentering krympar `on_path_emsgsize` taket null RTT, deretter oppdjuksing etter terass og tidleg stopp. Ved normale småpakke men kontinuerleg tap av store pakke blir det fastslått svart hol, senkt til 1200 før gjennomsyn med 3, 8, 15, 30 sekund avtak.

- `add_path_at` tar over avlørta slot på staden med ny lenke, bevarer linjepakkenummerstatus.
- `retire_path` / `retire_stale_path` avlørar spesifikke eller stiar utan svar over lang tid, `free_path_slot_cnt` spør etter gjenbruksbare slot.
- `rebind_path` bindar om motparten etter adresseendring, `find_rebind_path` finn stiar som kan bindast om.
- `on_path_lost` markerer stien som tapt, `drain_path` stengjer etter å ha tømde inngåande pakke.
- `register_peer_addr` / `is_known_peer` vedlikeheld godtekne motpartsadressar, `observed_addr` / `announce_observed_addr` handterer NAT-observerte adressar.

### Straum, kønstrør og datagram

`StreamClass` er delt i `Control` (signalering og katalog), `Highspeed` (forsidebulk) og `Smooth` (bakgrunn og låg forstyrring); skeduleringsordning er `Control > Highspeed > Smooth`, `Smooth` bevare ein sultegrense. `set_congestion_mode(mode, now)` bytter `mpath-cc`-modus for alle upålitelege stiar.

`PathState` er `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` testar om stien framleis kan bære trafik. `CloseReason` skil mellom normal luting, tidsut, opptatt, protokollfeil, avvising, versjonsmismot og sessjonsmismot m.m.

### Observasjon

`stats()` gir `SessionStats`, inneheld status, sessjonsnummer, stital, aktive stiar, vindu og byte i ferds, leveringsrate og pacing-rate, minste `srtt`, høgast køventing, verst taprate, gjensendingstalet, mottaksbuffer og sendekø.

`path_stat_into(&mut Vec<PathStat>)` fyller ut per-sti-snapshot, felta inneheld `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` gir enkeltspørgsmål.

### Linjeformat og FEC

`wire`-modulen eksporterer 11 byte pakkehovud, kombinerbare rammefelt, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` og `PacketKind` og andre typar, kan byggje eller inspisere datapakke utanom sesjon.

`fec`-modulen eksporterer `FecEncoder`, `FecDecoder` og `FecParityFrame`, gir gruppering framoverfeilkorreksjon utanom sesjon; `MpConfig` sin `fec_group_len` og `fec_parity_cnt` styrer standardproporsjon innan sesjon.

### Konfigurasjon

| Felt                               | Standardverdi  | Tyding                                 |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Start- og tak MTU                      |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Sessjonsvindu                          |
| `path_max`                         | 32             | Statak                                 |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Forsinkelse og frekvenssanking for ACK |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Hold levande og inaktivtids tidsut     |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC-gruppestørrelse og partittytal     |
| `cc`                               | Standard       | Stikønstrørkonfig                      |

## Prestasjonstest detaljar

${ ./bench/detail.md }
