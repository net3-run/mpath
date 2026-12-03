# Flervägsreliabelt transportprotokoll

`MpSession` är en I/O-fri statmaskin för flervägsreliabel transport: anroparen matar in mottagna datagram och `Instant`, och hämtar utväntedatagram. Handskakning, oberoende paketnumreringarum per väg, selektiv omtvingning över vägar, flödesschemaläggning och kongestionskontroll hanteras alla inom statmaskinen.

Samma session kan per flöde välja sändningskanal `Control` / `Highspeed` / `Smooth`, och varje väg upprätthåller två kongestionskontrollkanaler – hög-hastighet och jämn; vägar kan läggas till, retireras, tas över på plats och ombindas, för flera nätverkskort, roaming och felskifte.

Kärnan förlitar sig inte på någon asynkron runtime. Kabelformatet återanvänder [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), kongestionsalgoritmen återanvänder [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), asynkron drivning se [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) och [hio](https://atomgit.com/net3/hio).

## Prestanda

${ ./bench/overview.md }

## Användning och gränssnitt

```rust
//! Demonstrerar hur två runtime-fria `MpSession`-motparter etableras över en minneslooplek och utbyter data.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Hämta utväntedatagram för denna omgång och skicka paket för paket till motparten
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

  // Servern förinställer lokal port, klienten lägger proaktivt till serverns väg
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Handskakning fram och tillbaka tills båda parter har nått Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Öppna en hög-hastighet ordnad ström, skriv och avsluta
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Driv motpartens ombyggnad, hämta ut komplett block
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

`new(role, cfg, local_port_li, now)` skapar sessionen; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` hämtar anslutningstillstånd.

Dataingång är `on_datagram(path_id, &[u8], now)` och nollkopies `on_datagram_bytes(path_id, Bytes, now)`, returvärdet är antalet förbrukade byte. Datautgång är `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, eller `TxSink:s poll_transmit_into` för att skriva direkt i anroparens buffertpool. `next_timer(now)` returnerar nästa tidpunkt som kräver drivning.

Flödesgränssnitt: `open_stream(class, ordered)` skapar flöde, `queue_send` / `queue_send_or_return` skriver, `finish_stream` avslutar sändning, `poll_chunk` hämtar `Chunk { stream, data, fin }`, `set_stream_class` byter kanal på ett aktivt flöde på plats.

Sessionsnivåns otrygga datagram hanteras av `max_datagram_payload`, `queue_datagram` och `poll_datagram`.

### Vägshantering

`add_path` / `add_path_with_caps` / `add_path_with_meta` lägger till en väg och returnerar vägnumret. `add_path_with_meta` väljer start-MTU och upptäcktningsövre gräns efter adressfamilj: IPv4 startar vid 1340 byte, övre gräns 1472, IPv6 startar vid 1200 byte, övre gräns 1452, jätteram-hint kan gå upp till 8972. Med `MAY_FRAGMENT` hoppas uppgående upptäckt över; när ofragmenterbarhet stöds försvagas övre gränsen via `on_path_emsgsize` med noll RTT, varefter uppgående upptäckt sker med terrass- och early-stop-steg. Om småpaket fungerar men stora paket tappas i följd bedöms ett svart hål, och efter nedjustering till 1200 görs återupptäckt med backoff 3, 8, 15, 30 sekunder.

- `add_path_at` tar över en retirad slot på plats med en ny länk och bevarar länkens paketnumreringstillstånd.
- `retire_path` / `retire_stale_path` retirar en angiven eller länge osvarande väg, `free_path_slot_cnt` hämtar antalet återvinnbara slotar.
- `rebind_path` om binder motparten efter ändrad adress, `find_rebind_path` letar efter vägar som kan ombindas.
- `on_path_lost` markerar vägen som förlorad, `drain_path` stänger efter att ha tömt paket på väg.
- `register_peer_addr` / `is_known_peer` underhåller accepterade motpartsadresser, `observed_addr` / `announce_observed_addr` hanterar NAT-observerade adresser.

### Flöde, kongestion och datagram

`StreamClass` delas in i `Control` (signalering och katalog), `Highspeed` (förgrundsmassöverföring) och `Smooth` (bakgrund och låg fördröjning); schemaläggningsordning är `Control > Highspeed > Smooth`, `Smooth` behåller en svälteskyddsgolv. `set_congestion_mode(mode, now)` byter `mpath-cc`-läge för alla otrygga vägar.

`PathState` är `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` avgör om vägen fortfarande kan bära trafik. `CloseReason` skiljer på normal stängning, tidsgränsoverträdelser, upptagen, protokollfel, avvisning, versionsmiss och sessionsmiss.

### Observation

`stats()` returnerar `SessionStats`, som innehåller tillstånd, sessionsnummer, antal vägar, antalet aktiva vägar, fönster och byte på väg, leveranshastighet och pacing-hastighet, minsta `srtt`, största köfördröjning, sämsta tappningsgrad, antalet omtvingade paket, mottagningsbuffert och sändkö.

`path_stat_into(&mut Vec<PathStat>)` fyller i en per-vägs snapshot, fälten är `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ger enkla förfrågningar.

### Kabelformat och FEC

`wire`-modulen exporterar 11-bytes pakethuvud, sammansättbara ramar, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` och `PacketKind` bland annat, så att paket kan konstrueras eller inspekteras oberoende av session.

`fec`-modulen exporterar `FecEncoder`, `FecDecoder` och `FecParityFrame`, och tillhandahåller gruppvis framåtgående felkorrigering utanför sessionen; `MpConfig:s fec_group_len` och `fec_parity_cnt` styr standardproportionen inom sessionen.

### Konfiguration

| Fält                               | Standardvärde  | Betydelse                                  |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Start- och max-MTU                         |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Sessionsfönster                            |
| `path_max`                         | 32             | Max antal vägar                            |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Fördröjd och frekvensreducerad ack         |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Håll aktiv och inaktiv tidsgräns           |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC-gruppstorlek och antalet paritetspaket |
| `cc`                               | Standard       | Vägs kongestionskontrollkonfiguration      |

## Prestandutestningsdetaljer

${ ./bench/detail.md }
