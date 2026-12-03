# Protokol za zanesljiv večpotni prenos

`MpSession` je stroj stanja za zanesljiv večpotni prenos brez I/O: klicatelj vstavi prejete datagram in `Instant`, ter izloči datagrami za oddajo. Posnetje, neodvisni prostori paketnih številk na vsako pot, selektivno ponovno posredovanje med potmi, razporejanje tokov in krmiljenje zamašenosti se izvedejo znotraj stroja stanja.

V isti seji se po toku izbere kanal za oddajo `Control` / `Highspeed` / `Smooth`; vsaka pot vzdržuje dva kanala krmiljenja zamašenosti, hitrega in gladkega. Poti se lahko dodajo, upokojijo, prevzamejo na licu ter ponovno pripnejo – uporabno za več mrežnih kartic, rovanje in preklapljanje ob okvari.

Jedro ne odvisuje od asinhronega okolja delovanja. Žični format reuporabi [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), algoritem zamašenosti reuporabi [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), asinhrono gonilo glej [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) in [hio](https://atomgit.com/net3/hio).

## Zmogljivost

${ ./bench/overview.md }

## Uporaba in vmesnik

```rust
//! Vzorčna uporaba: vzpostavi dva vrstna para `MpSession` brez okolja delovanja na zanke v pomnilniku in izmenjaj podatke.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Izloči datagrami za oddajo v tej krogli, vsak paket daj vrstnjemu paru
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

  // Strežnik vnaprej nastavi lokalni port, odjemalek aktivno doda pot strežnika
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Posnetje v obeh smereh, dokler oba ne vstopita v stanje Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Odpri hitri urejen tok, zapiši in zaključi
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Poganjaj sestavljanje na vrstnem paru, izloči celoten delček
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

`new(role, cfg, local_port_li, now)` ustvari sejo; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` povrnejo stanje povezave.

Vhod podatkov je `on_datagram(path_id, &[u8], now)` in brez kopičenja `on_datagram_bytes(path_id, Bytes, now)`, povrnjena vrednost je število porabljenih bajtov. Izhod podatkov je `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` ali `poll_transmit_into` prek `TxSink` za pisanje na licu v pufno območje klicatelja. `next_timer(now)` vrne naslednji trenutek, ko je treba goniti.

Vmesnik tokov: `open_stream(class, ordered)` ustvari tok, `queue_send` / `queue_send_or_return` zapiše, `finish_stream` zaključi oddajo, `poll_chunk` izloči `Chunk { stream, data, fin }`, `set_stream_class` omogoči preklop kanala na licu za aktivni tok.

Sejni nezanesljivi datagrami obdelujejo z `max_datagram_payload`, `queue_datagram` in `poll_datagram`.

### Upravljanje poti

`add_path` / `add_path_with_caps` / `add_path_with_meta` doda pot in vrne številko poti. `add_path_with_meta` glede na družino naslovov izbere začetno MTU in raziskovalno zgornjo mejo: IPv4 začenja pri 1340 bajtih, zgornja meja 1472; IPv6 začenja pri 1200 bajtih, zgornja meja 1452; obveščanje o velikih okvirih omogoči do 8972. Z `MAY_FRAGMENT` se preskoči raziskovanje navzgor; ko je podprto brez razdeljevanja, `on_path_emsgsize` z eno nič RTT zoži zgornjo mejo, nato pa raziskuje navzgor po terasah in zgodnjih korakih ustavitve. Ko so majhni paketi normalni, a veliki paketi zaporedoma izgubljeni, se določi črna luknja; po znižanju nazaj na 1200 se ponovno raziskuje z umikom po 3, 8, 15 in 30 sekundah.

- `add_path_at` prevzame upokojeno vrsto na licu z novo povezavo, ohrani stanje paketnih številk na povezavi.
- `retire_path` / `retire_stale_path` upokoji določeno ali dolgo neodziven pot, `free_path_slot_cnt` povprašuje število povratnih vrst.
- `rebind_path` ponovno pripne vrstnjega para po spremembi naslova, `find_rebind_path` poiše pot za ponovno pripinjanje.
- `on_path_lost` označi izgubo poti, `drain_path` zapre po izpraznitvi paketov v tranzitu.
- `register_peer_addr` / `is_known_peer` vzdržuje sprejemljive naslove vrstnjega para, `observed_addr` / `announce_observed_addr` obravnava opazovane NAT naslove.

### Tokovi, zamašenost in datagrami

`StreamClass` razdeli na `Control` (signalizacija in imenik), `Highspeed` (sprednjiška serija) in `Smooth` (ozadje in nizka zakasnitev); vrstni red razporejanja je `Control > Highspeed > Smooth`, `Smooth` ohranja spodnjo mejo proti lašnosti. `set_congestion_mode(mode, now)` preklopi način `mpath-cc` za vse nezanesljive poti.

`PathState` je `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` preveri, ali lahko še nosi promet. `CloseReason` loči normalno zapiranje, potek rokovanja, zasedenost, protokolsko napako, zavračanje, neskladnost različic in neskladnost seje.

### Opazovanje

`stats()` vrne `SessionStats`, ki vsebuje stanje, številko seje, število poti, število aktivnih poti, okno in byte v tranzitu, hitrost dostave in hitrost uravnavanja, najmanjši `srtt`, največjo zakasnitev v vrsti, najslabšo stopnjo izgube paketov, število ponovno posredovanih paketov, prejemni puf in oddajna vrsta.

`path_stat_into(&mut Vec<PathStat>)` zapolni posnetek po vsaki poti; polja vključujejo `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` zagotovijo posamično povpraševanje.

### Žični format in FEC

Modul `wire` izvozi 11-bajtno glavo paketa, sestavljive okvirje, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` in `PacketKind` ter druge tipe, omogoča gradnjo ali preverjanje paketov neodvisno od seje.

Modul `fec` izvozi `FecEncoder`, `FecDecoder` in `FecParityFrame`, zagotovi skupinsko napredujočo korekcijo napak zunaj seje; `fec_group_len` in `fec_parity_cnt` v `MpConfig` določita privzeti razmerji znotraj seje.

### Nastavitev

\| Polje \| Privzeta vrednost \| Pomen \|
| ---------------------------------- | -------------- | ------------------ |
\| `mtu_base` / `mtu_max` \| 1340 / 1472 \| Začetno in zgornja meja MTU \|
\| `init_wnd` / `max_wnd` \| 4 MiB / 64 MiB \| Okno seje \|
\| `path_max` \| 32 \| Zgornja meja števila poti \|
\| `ack_delay` / `ack_every_pkt` \| 4 ms / 16 \| Zakasnitev in zmanjšanje pogostosti potrditve \|
\| `keepalive` / `idle_timeout` \| 15 s / 60 s \| Održanje življenja in časovno omejitev v mirovanju \|
\| `fec_group_len` / `fec_parity_cnt` \| 8 / 0 \| Velikost FEC skupine in število preverovalnih paketov \|
\| `cc` \| Privzeto \| Nastavitev krmiljenja zamašenosti poti \|

## Podrobnosti ocene zmogljivosti

${ ./bench/detail.md }
