# Multicestný spoľahlivý prenosový protokol

`MpSession` je multicestný spoľahlivý prenosový stavový automat bez I/O: volajúca strana doň podáva prijaté datagramy a `Instant`, a z neho vyberá odosielané datagramy. Handshake, nezávislý priestor čísiel paketov pre každú cestu, selektívne opätovné odosielanie medzi cestami, plánovanie tokov a riadenie kongestie sa vykonávajú vo vnútri stavového automatu.

Rovnaká relácia môže podľa toku vybrať odošlacie kanály `Control` / `Highspeed` / `Smooth`; každá cesta udržiava dva kanály riadenia kongestie – rýchly a hladký; cesty možno pridávať, vylučovať, prevzierať na mieste a znova prepojiť, pre viacero sieťových kariet, roaming a prepínanie pri výpadku.

Jadro nezávisí na asynchrónnom runtime. Držiavový formát využíva [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), algoritmus kongestie využíva [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), asynchrónny ovládač vizuajte v [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) a [hio](https://atomgit.com/net3/hio).

## Výkon

${ ./bench/overview.md }

## Použitie a rozhranie

```rust
//! Demo: Vytvorenie dvoch protiklód `MpSession` bez runtime v pamäťovej slučnej fronti a výmena dát.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Získanie odosielaných datagramov pre toto kolo, odoslanie po jednom protikládu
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

  // Server predzostanú lokálny port, klient aktívne pridá cestu servera
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Dvojsmerný handshake, kým obe strany neprejdú do stavu Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Otvorenie rýchleho usporiadaného toku, zápis a ukončenie
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Ovládanie rekonštrukcie na protikláde, získanie kompletného bloku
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

`new(role, cfg, local_port_li, now)` vytvorí reláciu; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` pýtajú si stav spojenia.

Dátový vstup je `on_datagram(path_id, &[u8], now)` a zero-copy `on_datagram_bytes(path_id, Bytes, now)`; návratová hodnota je počet konzumovaných bajtov. Dátový výstup je `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, alebo pomocou `poll_transmit_into` v `TxSink` pre zápis na mieste do bufferu volajúcej strany. `next_timer(now)` vráti nasledujúci čas na ovládanie.

Rozhranie tokov: `open_stream(class, ordered)` vytvorí tok, `queue_send` / `queue_send_or_return` zapisuje, `finish_stream` ukončí odosielanie, `poll_chunk` získa `Chunk { stream, data, fin }`, `set_stream_class` umožňuje prepnúť kanál aktívneho toku na mieste.

Nespoľahlivé datagramy na úrovni relácie sú spracované cez `max_datagram_payload`, `queue_datagram` a `poll_datagram`.

### Správa ciest

`add_path` / `add_path_with_caps` / `add_path_with_meta` pridá cestu a vráti číslo cesty. `add_path_with_meta` podľa adresnej rodiny vyberie počiatočné MTU a hornú hranicu prieskumu: IPv4 od 1340 bajtov, horná hranica 1472; IPv6 od 1200 bajtov, horná hranica 1452; nápovec pre jumbo rámy až 8972. Ak je nastavené `MAY_FRAGMENT`, preskočí sa výšový prieskum; ak sa rozštiepenie nepodporuje, `on_path_emsgsize` zužuje hornú hranicu so nulovým RTT, potom sa výšový prieskum vykonáva s krokmi podľa etáp a so skorým zastavením. Ak malé pakety fungujú normálne, ale veľké pakety sa nepretržite strácajú, určí sa čierná diera, zníži sa na 1200 a opätovný prieskum sa vykoná s odklonom 3, 8, 15, 30 sekúnd.

- `add_path_at` prevzme vylúčený slot na mieste novým spojením, zachováva stav čísiel paketov spojov.
- `retire_path` / `retire_stale_path` vylúči zadané alebo dlhodobo bezodpovedné cesty; `free_path_slot_cnt` pýta si zotaviateľné sloty.
- `rebind_path` znova prepojí protikládu po zmene adresy; `find_rebind_path` nájde cesty, ktoré sa dajú znova prepojiť.
- `on_path_lost` označí cestu ako stratenú; `drain_path` ukončí po vyprázdnení paketov v prenosu.
- `register_peer_addr` / `is_known_peer` udržiava prijateľné adresy protiklód; `observed_addr` / `announce_observed_addr` spracováva adresy pozorované cez NAT.

### Toky, kongestia a datagramy

`StreamClass` sa delí na `Control` (signálovanie a adresár), `Highspeed` (predný plán, šarže) a `Smooth` (zadný plán a nízka latencia); poradie plánovania je `Control > Highspeed > Smooth`, `Smooth` si rezervuje dolnú hranicu proti vyhladovaniu. `set_congestion_mode(mode, now)` prepnue režim `mpath-cc` pre všetky nespoľahlivé cesty.

`PathState` je `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` určuje, či cesta ešte môže niesť prevádzku. `CloseReason` rozlišuje normálne ukončenie, time-out, zaneprázdnenosť, chybu protokolu, zamietnutie, n zhodu verzií a n zhodu relácie.

### Sledovanie

`stats()` vráti `SessionStats`, vrátane stavu, čísla relácie, počtu ciest, počtu aktívnych ciest, okna a bajtov v prenosu, rýchlosti doručenia a rýchlosti pacingu, minimálneho `srtt`, maximálneho odkazu v poradí, najhoršej miery strát, počtu opätovne odoslaných paketov, prijímačského bufferu a odosielače fronty.

`path_stat_into(&mut Vec<PathStat>)` vyplní okamžitú snímku pre každú cestu; polia zahŕňajú `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` poskytujú dopyty jednotlivých položiek.

### Držiavový formát a FEC

Modul `wire` exportuje 11-bajtovú hlavičku, kombinovateľné rámce a typy `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` a `PacketKind`; dá sa konštruovať alebo skúmať pakety nezávisle od relácie.

Modul `fec` exportuje `FecEncoder`, `FecDecoder` a `FecParityFrame`; poskytuje prediktívnu korekciu chýb v blokoch mimo relácie. `fec_group_len` a `fec_parity_cnt` v `MpConfig` riadia predvolmený pomer v relácii.

### Konfigurácia

| Pole                               | Predvolená hodnota | Význam                                        |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472        | Počiatočné a horná hranica MTU                |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB     | Okno relácie                                  |
| `path_max`                         | 32                 | Horná hranica počtu ciest                     |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16          | Oneskorenie a znižovanie frekvencie potvrdení |
| `keepalive` / `idle_timeout`       | 15 s / 60 s        | Keepalive a time-out nečinnosti               |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0              | Dĺžka FEC bloku a počet parity paketov        |
| `cc`                               | predvolené         | Konfigurácia riadenia kongestie cesty         |

## Podrobnosti výkonnostného hodnotenia

${ ./bench/detail.md }
