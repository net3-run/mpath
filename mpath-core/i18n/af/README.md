# Multi-pad betrouwbare oordragprotokkol

`MpSession` is 'n I/O-vrye multi-pad betrouwbare oordragtoestem: die aanroeper stuur die ontvangde datagrams en `Instant` in en kry die te-stuur datagrams uit. Handdruk, onafhanklike paknommerromte per pad, selektiewe herstuur oor paaie, stroombeskikking en kongestiebestuuring word binne die toestem voltooi.

Die selfde sesie kan per stroom 'n `Control` / `Highspeed` / `Smooth` stuurkanaal kies; elke pad handhaaf 'n hoëspoed- en 'n vlotte kongestiebestuuringskanaal. Paaie kan bygevoeg, afgedank, op die plek oorgeneem en hergebond word, vir meervoudige netwerkkaarte, rooiement en storieling.

Die kern is onafhanklik van 'n asinkroniese tydloop. Die lynvormaat hergebruik [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), kongestiealgoritmes hergebruik [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc); asinkroniese afdrywing sien [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) en [hio](https://atomgit.com/net3/hio).

## Prestasie

${ ./bench/overview.md }

## Gebruik en koppelvlak

```rust
//! Demonstreer hoe twee sonder-tydloop `MpSession`-teenpartye op 'n geheue-lusskoe gevestig word en data uitgewis word.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Kry die te-stuur datagrams van hierdie ronde, gee pak per pak aan die teenkant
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

  // Die bediener stel die plaaslike poort voor; die kliënt voeg die bediener se pad aktief by
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Wring-handdruk totdat beide kante na Aktief oorgaan
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Open 'n hoëspoed-geordeerde stroom, skryf en eindig
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Dryf die teenkant se hersameling, kry die volledige blok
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

`new(role, cfg, local_port_li, now)` vest 'n sesie; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` queryer die verbindingsstatus.

Die data-ingang is `on_datagram(path_id, &[u8], now)` en die nul-afkopie `on_datagram_bytes(path_id, Bytes, now)`; die terugkeerwaarde is die verbruikte bytegetal. Die data-uitgang is `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, of `poll_transmit_into` van `TxSink` skryf op die plek in die aanroeper se bufferpoel. `next_timer(now)` gee die volgende tydstip terug wat aangedryf moet word.

Stroomkoppelvlak: `open_stream(class, ordered)` skep 'n stroom; `queue_send` / `queue_send_or_return` skryf; `finish_stream` eindig stuur; `poll_chunk` kry `Chunk { stream, data, fin }`; `set_stream_class` kan 'n aktiewe stroom op die plek na 'n ander kanaal skakel.

Sesievlak onbetroubare datagrams word deur `max_datagram_payload`, `queue_datagram` en `poll_datagram` hanteer.

### Padministrasie

`add_path` / `add_path_with_caps` / `add_path_with_meta` voeg paaie by en gee die padnommer terug. `add_path_with_meta` kies die aanvanklike MTU en soekingslimiet volgens die adresgesin: IPv4 begin by 1340 byte, limiet 1472; IPv6 begin by 1200 byte, limiet 1452; reuse-wenk kan tot 8972. Met `MAY_FRAGMENT` word die opwaartse soek oorslaan; as nie-fragmentsasie ondersteun word, vermaak `on_path_emsgsize` die boonste grens met nul RTT, dan soek op in stap- en vroeë-opskakelgrootte. As klein pakkies normaal loop maar groot pakkies aaneen verloor, word 'n swartgat gevind; teruggeval na 1200, dan her-soek met 3, 8, 15, 30 sekonde terugevalling.

- `add_path_at` neem 'n nuwe skakel op die plek oor 'n afgedankte slot, behoue die lyn-paknommerstatus.
- `retire_path` / `retire_stale_path` dank 'n spesifieke of lank-onantwoordende pad af; `free_path_slot_cnt` queryer herwinbare slots.
- `rebind_path` herbind die teenkant na 'n adresverandering; `find_rebind_path` soek 'n herbinderbare pad.
- `on_path_lost` merk 'n pad as verlore; `drain_path` sluit nadat uitstaande pakkies geëskorteer is.
- `register_peer_addr` / `is_known_peer` handhaaf aanvaarbare teenkant-adresse; `observed_addr` / `announce_observed_addr` hanteer NAT-waargenome adresse.

### Stroms, kongestie en datagrams

`StreamClass` verdeel in `Control` (sein en katalogus), `Highspeed` (voorkant-bulk) en `Smooth` (agterkant en lae vertragting); beskikkingvolgorde is `Control > Highspeed > Smooth`, `Smooth` behou 'n swakhulplimiet. `set_congestion_mode(mode, now)` skakel die `mpath-cc`-modus oor vir alle onbetroubare paaie.

`PathState` is `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` bepaal of die pad steeds verkeer kan dra. `CloseReason` onderskei normale sluiting, tydsverloop, besig, protokol-fout, weiering, weergawerkonflik en sesie-werkonflik.

### Waarneming

`stats()` gee `SessionStats` terug, insluitend status, sesienommer, padgetal, aktiewe padgetal, venster en in-vlug bytes, leweringstempo en tempo-tempo, minimum `srtt`, maksimum resikragtyd, slegste verlieskoers, herstuurpakgetal, ontvangsbuff en stuurkoe.

`path_stat_into(&mut Vec<PathStat>)` vul 'n per-pad snapshot, velds insluit `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` bied individuele queries.

### Lynvormaat en FEC

Die `wire`-moduleks lei 'n 11-byte kophoof, samestelbare raamwerkse, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` en `PacketKind`-tipes uit; pakkies kan buite die sesie gevestig of nagegaan word.

Die `fec`-moduleks lei `FecEncoder`, `FecDecoder` en `FecParityFrame` uit en bied groeperings-vorewaartse foutkorreksie buite die sesie; `MpConfig` se `fec_group_len` en `fec_parity_cnt` beheer die standaardverhouding binne die sesie.

### Konfigurasie

| Veld                               | Standaardwaarde | Betekenis                                     |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472     | Aanvanklike en limiet MTU                     |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB  | Sesiervenster                                 |
| `path_max`                         | 32              | Padlimiet                                     |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16       | Vertragde en frekwensie-afgebonde bevestiging |
| `keepalive` / `idle_timeout`       | 15 s / 60 s     | Lewendehou en idle-tydsverloop                |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0           | FEC-groep en pariteitpakgetal                 |
| `cc`                               | Standaard       | Pad-kongestiebestuur-konfigurasie             |

## Prestasie-toetsbesonderhede

${ ./bench/detail.md }
