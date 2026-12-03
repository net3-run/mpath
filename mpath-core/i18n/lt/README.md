# Daugiakelės patikimo duomenų perdavimo protokolas

`MpSession` yra be I/O daugiakelės patikimo duomenų perdavimo būsenų mašina: kvietimo šalis įdeda gautus duomenų gramus ir `Instant`, o išima laukiančius duomenų gramus. Rankų suspaudimas, kiekvieno kelio nepriklausoma paketo numerių erdvė, tarpkelių selektyvus perkartojimas, srautų planavimas ir perkraučių kontrolė atliekami būsenų mašinoje.

Toje pačioje sesijoje srautui galima pasirinkti `Control` / `Highspeed` / `Smooth` siuntimo kanalą, kiekvienas kelias palaiko greito ir lygaus perkraučių kontrolės kanalus; kelius galima pridėti, išimti, perimti vietoje ir perjungti, naudojant daugelį tinklo adaptatorių, migravimą ir perjungimą gedimo atveju.

Branduolys nepriklauso asinchroninei vykdomajai aplinkai. Linijos formatas pasitelkia [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), perkraučių algoritmas – [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), asinchroninis variklis – [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ir [hio](https://atomgit.com/net3/hio).

## Našumas

${ ./bench/overview.md }

## Naudojimas ir sąsajos

```rust
//! Pavyzdys, kaip atminties kilpos eilutėje sukurti du be vykdomosios aplinkos `MpSession` galus ir keistis duomenimis.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Išimti šio ciklo laukiančius duomenų gramus, pakasą po paketo perduoti priešingajam galui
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

  // Serveris iš anksto nustato vietinį portą, klientas aktyviai prideda serverio kelio
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Dvigubas rankų suspaudimas, kol abu perėja į Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Atidaryti greitą tvarkingą srautą, užrašyti ir užbaigti
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Varstyti priešingą galą persikrovimui, išimti pilną dalį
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

`new(role, cfg, local_port_li, now)` sukuria sesiją; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` – ryšio būsenos užklausos.

Duomenų įėjimas – `on_datagram(path_id, &[u8], now)` ir be kopijavimo `on_datagram_bytes(path_id, Bytes, now)`, grąžinamas suvartotų baitų skaičius. Duomenų išėjimas – `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` arba, naudojant `TxSink` `poll_transmit_into`, vietoje rašymas į kvietimo šalies buferių base. `next_timer(now)` grąžina kitą reikiamą varstymo momentą.

Srauto sąsaja: `open_stream(class, ordered)` sukuria srautą, `queue_send` / `queue_send_or_return` rašo, `finish_stream` užbaigia siuntimą, `poll_chunk` išima `Chunk { stream, data, fin }`, `set_stream_class` leidžia veikiamam srautui vietoje perjungti kanalą.

Sesijos lygio nepatikimi duomenų gramai tvarkomi per `max_datagram_payload`, `queue_datagram` ir `poll_datagram`.

### Kelių valdymas

`add_path` / `add_path_with_caps` / `add_path_with_meta` prideda kelį ir grąžina kelio numerį. `add_path_with_meta` pagal adreso šeimą renkasi pradadinį MTU ir tyrimo viršutinę ribą: IPv4 – nuo 1340 baitų, viršutinė riba 1472, IPv6 – nuo 1200 baitų, viršutinė riba 1452, didelio rėmo žymėjimas iki 8972. Turint `MAY_FRAGMENT` praleidžiamas aukštyn tyrimas; kai palaikomas be dalijimo, `on_path_emsgsize` nuliniu RTT sumažina viršutinę ribą, tada pagal lygį ir ankstyvo sustabdymo žingsnį tyrinėja aukštyn. Kai maži paketai perduodami normaliai, o dideli pakartotinai prarandami, nustatoma tuščioji ertmė (black hole), sumažinama iki 1200, o vėl tyrinėjama atsisakant po 3, 8, 15, 30 sekundžių.

- `add_path_at` nauju ryšiu vietoje perima ištirpusią lizdo vietą, išsaugodamas linijos paketo numerių būseną.
- `retire_path` / `retire_stale_path` ištiria nurodytą ar ilgą laiką neatsakantį kelią, `free_path_slot_cnt` užklausia atstatomus lizdus.
- `rebind_path` adreso pasikeitus perjungia priešingą galą, `find_rebind_path` ieško perjungiamo kelio.
- `on_path_lost` pažymi, kad kelias prarastas, `drain_path` po napakliotų paketų išvalymo uždaromas.
- `register_peer_addr` / `is_known_peer` palaiko priimtus priešingų galų adresus, `observed_addr` / `announce_observed_addr` tvarko NAT stebimo adresus.

### Srautai, perkrovos ir duomenų gramai

`StreamClass` skirsto `Control` (signalizavimas ir katalogas), `Highspeed` (pirmojo plano masinis) ir `Smooth` (fonas ir žemas uždelis); planavimo eilė – `Control > Highspeed > Smooth`, `Smooth` išlaiko nuo badavimo apsaugančią mažiausią ribą. `set_congestion_mode(mode, now)` visoms nepatikimoms kelioms perjungia `mpath-cc` režimą.

`PathState` – `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` nustato, ar kelias vis dar gali nešti srautą. `CloseReason` skiria normalų uždarymą, laiko pasiekimą, užimtumą, protokolo klaidą, atsisakymą, versijos neatitikimą ir sesijos neatitikimą.

### Stebėjimas

`stats()` grąžina `SessionStats`, kuriame yra būsena, sesijos numeris, kelių skaičius, aktyvių kelių skaičius, langas ir napaklioti baitai, pristatymo greitis ir tempo greitis, mažiausias `srtt`, didžiausias eilės laukimo uždelis, blogiausias paketų praradimo dažnis, perkartotinai perduotų paketų skaičius, įėjimo buferis ir siuntimo eilė.

`path_stat_into(&mut Vec<PathStat>)` užpildo kiekvieno kelio momentinę nuotrauką, laukai apima `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` suteikia vieneto užklausas.

### Linijos formatas ir FEC

`wire` modulis eksportuoja 11 baitų paketo antraštę, derinamus rėmus, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` ir `PacketKind` tipus, leidžiančius konstruktuoti ar tikrinti duomenų paketus nepriklausomai nuo sesijos.

`fec` modulis eksportuoja `FecEncoder`, `FecDecoder` ir `FecParityFrame`, sesijos išorėje teikia grupinį išankstinį paklaidų koregavimą; `MpConfig` `fec_group_len` ir `fec_parity_cnt` valdo numatytą proporciją sesijoje.

### Konfigūracija

| Laukas                             | Numatytoji reikšmė | Reikšmė                                          |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472        | Pradinis ir viršutinė MTU riba                   |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB     | Sesijos langas                                   |
| `path_max`                         | 32                 | Kelių skaičiaus viršutinė riba                   |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16          | Patvirtinimo uždelis ir dažnio mažinimas         |
| `keepalive` / `idle_timeout`       | 15 s / 60 s        | Gyvumo tikrinimas ir neaktyvumo laiko pasiekimas |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0              | FEC grupės ir kontrolinių paketų skaičius        |
| `cc`                               | Numatytoji         | Kelių perkraučių kontrolės konfigūracija         |

## Našumo vertinimo detalės

${ ./bench/detail.md }
