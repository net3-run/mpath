# Protokol pouzdanog prijenosa po višestrukim stazama

`MpSession` je konačni automat pouzdanog prijenosa po višestrukim stazama bez I/O: pozivač proslijeđuje primljene datagrami i `Instant`, a izvlači datagrami namijenjene slanju. Rukovanje, neovisni prostori brojeva paketa po stazi, selektivna retransmisija preko staza, raspoređivanje tokova i upravljanje gušenjem obavljaju se unutar konačnog automata.

Unutar iste sesije može se po toku odabrati kanal slanja `Control` / `Highspeed` / `Smooth`, a svaka staza održava dva kanala upravljanja gušenjem — brzi i glatki. Staze se mogu dodati, povući, preuzeti na licu mjesta i ponovno vezati; primjenjuje se kod više mrežnih kartica, rovanja i prebacivanja u slučaju kvara.

Središnji dio ne ovisi o asinkronom runtimeu. Žični format se ponovno koristi iz [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), algoritmi gušenja iz [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc); za asinkrone pogone vidi [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) i [hio](https://atomgit.com/net3/hio).

## Performanse

${ ./bench/overview.md }

## Upotreba i sučelje

```rust
//! Demonstracija: postavljanje dva krajnika `MpSession` bez runtimea preko memorijalne petlje i razmjena podataka.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Izvadi datagrami za slanje u ovoj rundi i proslijedi ih paketi po paket krajniku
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

  // Poslužitelj unaprijed postavi lokalni port, klijent aktivno doda stazu poslužitelja
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Rukovanje tamo i nazad dok obje strane ne uđu u stanje Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Otvori brzi uređeni tok, upiši i završi
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Pokreni rekonstrukciju na krajniku i izvadi kompletan blok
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

`new(role, cfg, local_port_li, now)` stvara sesiju; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` upituju stanje veze.

Ulaz podataka je `on_datagram(path_id, &[u8], now)` te bez-kopiranja `on_datagram_bytes(path_id, Bytes, now)`; povratna vrijednost je broj potrošenih bajtova. Izlaz podataka je `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` ili `poll_transmit_into` putem `TxSink`-a, koji na licu mjesta upisuje u bubažni bazen pozivača. `next_timer(now)` vraća sljedeći trenutak koji zahtijeva pokretanje.

Sučelje tokova: `open_stream(class, ordered)` stvara tok, `queue_send` / `queue_send_or_return` upisuju, `finish_stream` završava slanje, `poll_chunk` izvadi `Chunk { stream, data, fin }`, `set_stream_class` omogućuje prebacivanje kanala na aktivnom toku na licu mjesta.

Neosigurni datagrami razina sesije obrađuju se pomoću `max_datagram_payload`, `queue_datagram` i `poll_datagram`.

### Upravljanje stazama

`add_path` / `add_path_with_caps` / `add_path_with_meta` dodaju stazu i vraćaju njezin broj. `add_path_with_meta` odabire početni MTU i gornju granicu otkrivanja prema obitelji adresa: IPv4 počinje s 1340 B, gornja granica 1472; IPv6 počinje s 1200 B, gornja granica 1452; oznaka velikog okvira može ići do 8972. Uz zastavicu `MAY_FRAGMENT` otkrivanje prema gore preskače se; kod podrške bez fragmentacije `on_path_emsgsize` sužava gornju granicu uz nula RTT, a zatim se prema gore traži po stupcima terena i ranom zaustavljanju. Kada mali paketi prolaze, a veliki se redovito gube, detektira se crna rupa — nakon povratka na 1200, ponovno otkrivanje s povlačenjem od 3, 8, 15 i 30 s.

- `add_path_at` preuzima povučeni ured s novim vezom na licu mjesta, zadržavajući stanje brojeva paketa staze.
- `retire_path` / `retire_stale_path` povlači određenu stazu ili stazu koja dugo ne odgovara; `free_path_slot_cnt` upituje broj dostupnih ureda za povrat.
- `rebind_path` ponovno veže krajnika nakon promjene adrese; `find_rebind_path` traži stazu koja se može ponovno vezati.
- `on_path_lost` označi stazu kao izgubljenu; `drain_path` zatvara stazu nakon pražnjenja paketa u tranzitu.
- `register_peer_addr` / `is_known_peer` održava prihvatljive adrese krajnika; `observed_addr` / `announce_observed_addr` obrađuje adrese opažene kroz NAT.

### Tokovi, gušenje i datagrami

`StreamClass` podijeljen je u `Control` (signalizacija i imenik), `Highspeed` (prednji plan, grupno slanje) i `Smooth` (pozadina i niska latencija); redoslijed raspoređivanja je `Control > Highspeed > Smooth`, a `Smooth` zadržava donju granicu protiv izgladnjivanja. `set_congestion_mode(mode, now)` prebacuje način `mpath-cc` na sve staze koje nisu pouzdane.

`PathState` uzima vrijednosti `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` određuje može li staza još primiti promet. `CloseReason` razlikuje normalno zatvaranje, istek vremena, zauzetost, pogrešku protokola, odbijanje, nesklad verzije i nesklad sesije.

### Nadzor

`stats()` vraća `SessionStats` koji sadrži stanje, broj sesije, broj staza, broj aktivnih staza, prozor i byte u tranzitu, brzinu isporuke i pacing brzinu, minimalni `srtt`, maksimalno kašnjenje u redovima, najgori omgaj gubitka paketa, broj retransmitiranih paketa, primaopći bubaž i red za slanje.

`path_stat_into(&mut Vec<PathStat>)` popunjava snimke po stazi; polja uključuju `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` omogućuju upite pojedinačnih vrijednosti.

### Žični format i FEC

Modul `wire` izvozi tipove poput 11-bajtne zaglavlja paketa, kompozabilnih okvira, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` i `PacketKind`; omogućuje izgradnju ili provjeru paketa nezavisno o sesiji.

Modul `fec` izvozi `FecEncoder`, `FecDecoder` i `FecParityFrame`, osiguravajući grupno naprijed usmjereno ispravljanje pogrešaka izvan sesije; `fec_group_len` i `fec_parity_cnt` u `MpConfig`-u kontroliraju zadanu razmjernost unutar sesije.

### Konfiguracija

| Polje                              | Zadana vrijednost | Značenje                                   |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472       | Početni i gornji MTU                       |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB    | Prozor sesije                              |
| `path_max`                         | 32                | Gornja granica staza                       |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16         | Kašnjenje i prigušena potvrda              |
| `keepalive` / `idle_timeout`       | 15 s / 60 s       | Održavanje veze i istek praznog hoda       |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0             | Duljina FEC grupe i broj kontrolnih paketa |
| `cc`                               | zadano            | Konfiguracija upravljanja gušenjem staza   |

## Detalji evaluacije performansi

${ ./bench/detail.md }
