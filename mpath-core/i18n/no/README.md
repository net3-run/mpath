# Flerstieret pålitelig transportprotokoll

`MpSession` er en I/O-fri flerstieret pålitelig transporttilstandsmaskin: kalleren sender inn mottatte datagram og `Instant`, og henter ut datagram som skal sendes. Håndtrykk, uavhengig pakkenummerområde per sti, selektiv gjenutsendelse mellom stier, strømplanlegging og tranglekontroll håndteres alle i tilstandsmaskinen.

Samme sesjon kan velge `Control` / `Highspeed` / `Smooth` sendekanaler per strøm, og hver sti vedlikeholder to tranglekontrollkanaler: en for høyhastighet og én for jevn drift; stier kan tilføyes, avvikles, overtas på plass og gjenbindes, for flercast, roving og feilsøkt overtagelse.

Kjernen er uavhengig av asynkron kjørering. Wireformat gjenbruker [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), tranglealgoritmer gjenbruker [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), asynkron drift se [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og [hio](https://atomgit.com/net3/hio).

## Ytelse

${ ./bench/overview.md }

## Bruk og grensesnitt

```rust
//! Demonstrerer to kjøringsfrie `MpSession`-ender i en minnens loopback-kø og bytter ut data.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Henter ut datagram som skal sendes denne runden, og leverer pakke for pakke til motparten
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

  // Serveren forbelegger lokal port, klienten tilføyer serverstien aktivt
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Fram-og-tilbake håndtrykk, til begge parter har gått inn i Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Åpner høyhastighets ordnet strøm, skriver og avslutter
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Driver motpartens gjenoppbygging, henter ut hele blokken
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

`new(role, cfg, local_port_li, now)` oppretter sesjon; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` forespør tilkoblingstilstand.

Datainngang er `on_datagram(path_id, &[u8], now)` og nullkopierende `on_datagram_bytes(path_id, Bytes, now)`, returnerer antall konsumerte byte. Datautgang er `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, eller bruk av `TxSink` sin `poll_transmit_into` for å skrive direkte i kallerens bufferpool. `next_timer(now)` returnerer neste tidspunkt som krever drift.

Strømgrensesnitt: `open_stream(class, ordered)` oppretter strøm, `queue_send` / `queue_send_or_return` skriver, `finish_stream` avslutter sending, `poll_chunk` henter `Chunk { stream, data, fin }`, `set_stream_class` kan bytte kanal for aktiv strøm på plass.

Sesjonsnivå upålitelige datagram håndteres av `max_datagram_payload`, `queue_datagram` og `poll_datagram`.

### Stistedelse

`add_path` / `add_path_with_caps` / `add_path_with_meta` tilføyer sti og returnerer stinummer. `add_path_with_meta` velger start-MTU og utforskningsgrense basert på adressefamilie: IPv4 starter fra 1340 byte, grense 1472, IPv6 starter fra 1200 byte, grense 1452, jumbo-ramme-hint kan nå 8972. Med `MAY_FRAGMENT` hopper oppover-utforskning; når ikke-fragmentering støttes, krymper øvre grense med null RTT via `on_path_emsgsize`, deretter utforsker oppover med platå og tidlig-stans stegstørrelse. Når små pakker er i orden men store pakker kontinuerlig forsvinner, avgjøres det som svart hul, senkes til 1200 og gjenutforsker med 3, 8, 15, 30 sek. tilbakehold.

- `add_path_at` overtar avviklet plass på nytt med ny lenke, bevarer linjepakkenumtilstand.
- `retire_path` / `retire_stale_path` avvikler spesifisert eller langvarig svarsluttet sti, `free_path_slot_cnt` forespør gjenbruksbare plasser.
- `rebind_path` gjenbinder motparten etter endring av adresse, `find_rebind_path` søker gjenbindbare stier.
- `on_path_lost` markerer tapt sti, `drain_path` lukker etter å ha drænt pakker i flukt.
- `register_peer_addr` / `is_known_peer` vedlikeholder godkjente motpartsadresser, `observed_addr` / `announce_observed_addr` håndterer NAT-observerte adresser.

### Strømmer, trangle og datagram

`StreamClass` deles i `Control` (signalering og katalog), `Highspeed` (forgrunn-partier) og `Smooth` (bakgrunn og lav forsinkelse); planleggingsrekkefølgen er `Control > Highspeed > Smooth`, `Smooth` beholder sultningsvern underst. `set_congestion_mode(mode, now)` bytter `mpath-cc` modus for alle upålitelige stier.

`PathState` er `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` avgjør om stien fortsatt kan bære trafikken. `CloseReason` skiller normal avslutting, tidsutløp, opptatt, protokollfeil, avslått, versjonssvikt og sesjonssvikt.

### Observasjon

`stats()` returnerer `SessionStats`, inneholder tilstand, sesjonsnummer, antall stier, aktive stier, vindu og byte i flukt, leveringshastighet og pacinghastighet, laveste `srtt`, maksimal køforsinkel, verste pakkeforfall, gjenutsendte pakker, mottakbuffer og sendekø.

`path_stat_into(&mut Vec<PathStat>)` fyller ut pr-sti snapshot, felter inkluderer `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` gir enkeltforespørringer.

### Wireformat og FEC

`wire` modulen eksporterer 11 byte pakkehode, kombinerbare rammer, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` og `PacketKind` m.fl. typer, kan konstruere eller inspisere datagram utenfor sesjonen.

`fec` modulen eksporterer `FecEncoder`, `FecDecoder` og `FecParityFrame`, gir grupperbasert fremoverrettende kode utenfor sesjonen; `MpConfig` sin `fec_group_len` og `fec_parity_cnt` styrer standardproportjon i sesjonen.

### Konfigurasjon

| Felt                               | Standardverdi  | Forklaring                                 |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Start- og maks-MTU                         |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Sesjonsvindu                               |
| `path_max`                         | 32             | Stigrense                                  |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Forsinket og frekvensreduksert bekreftelse |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Keepalive og inaktivitetstidsutløp         |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC-gruppelengde og paritetspakker         |
| `cc`                               | Standard       | Stitranglekontroll-konfigurasjon           |

## Detaljer for ytelsesvurdering

${ ./bench/detail.md }
