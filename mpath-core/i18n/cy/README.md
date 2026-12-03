# Protocol Trawsfer Diogel Aml-llwybr

Mae `MpSession` yn beiriant cyflwr trawsfer diogel aml-llwybr heb I/O: mae'r cysylltydd yn pasio datagramau a dderhawyd a `Instant` i mewn, ac yn tynnu datagramau i'w anfon allan. Llwyddo nwydded, gofod rhifau pecyn annibynnol fesul llwybr, ail-anfon dewisol g draws-llwybr, trawiad llif a rheolaeth gwerthfedd — i gyd o fewn y peiriant cyflwr.

Gall un sesiwn ddewis `Control` / `Highspeed` / `Smooth` sianel anfon fesul llif; mae pob llwybr yn cadw dwy sianel rheolaeth gwerthfedd, un ar gyfer cyflymder a un ar gyfer llyfn; gellir ychwanegu, treiddio, amgenyn yn lleol a ail-basio llwybrau, ar gyfer aml-gerdyn rhwyd, cerdded a switshio gwall.

Nid yw'r craidd yn dibynnu ar weithredydd anghynhwysol. Mae'r fformat llinell yn ail-ddefnyddio [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), mae'r algortym gwerthfedd yn ail-ddefnyddio [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), a gellir gweld gyrru anghynhwysol yn [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) a [hio](https://atomgit.com/net3/hio).

## Perfformiad

${ ./bench/overview.md }

## Defnydd a Rhyngwynebau

```rust
//! Dangos creu pâr o `MpSession` heb weithredydd ar gwestiwn dolen mewn atgof, a chyfnewid data.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Tynnu datagramau ar awr i'w anfon, pasio pecyn wrth becyn i'r gwrthwyneb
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

  // Gosod porth lleol y gweinydd yn gynharlawn; ychwanegu llwybr y gweinydd gan y clicient
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Llwyddo nwydded yn ôl a adrefn, hyd nes bod y ddau ochr mewn Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Agor llif cyflym trefnus, ysgrifennu a chau
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Gyrru ail-gyfuno'r gwrthwyneb, tynnu bloc llawn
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

`new(role, cfg, local_port_li, now)` yn creu sesiwn; mae `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` yn holi cyflwr y cysylltiad.

Mewnbwn data yw `on_datagram(path_id, &[u8], now)` a `on_datagram_bytes(path_id, Bytes, now)` heb gopyu; y gwerth dychwelyd yw nifer y beid sydd eu caethu. Allbwn data yw `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, neu ddefnyddio `poll_transmit_into` gyda `TxSink` i ysgrifennu yn lleol i bae beidiau'r cysylltydd. Mae `next_timer(now)` yn dychwelyd y pryd nesaf i'w gyrru.

Rhyngwyneb llif: mae `open_stream(class, ordered)` yn creu llif, mae `queue_send` / `queue_send_or_return` yn ysgrifennu, mae `finish_stream` yn gorffen anfon, mae `poll_chunk` yn tynnu `Chunk { stream, data, fin }`, gall `set_stream_class` newid sianel llif weithredol yn lleol.

Mae datagramau anghywir ar lefel sesiwn yn cael eu processu gan `max_datagram_payload`, `queue_datagram` a `poll_datagram`.

### Rheoli Llwybrau

Mae `add_path` / `add_path_with_caps` / `add_path_with_meta` yn ychwanegu llwybr ac yn dychwelyd rhif llwybr. Mae `add_path_with_meta` yn dewis MTU cychwynnol a chymder archwilio fesul teulu cyfeiriad: mae IPv4 yn dechrau o 1340 beid, uchaf 1472; mae IPv6 yn dechrau o 1200 beid, uchaf 1452, gellir cyrraedd 8972 gyda gwybodaeth ffrâm enfawr. Gyda `MAY_FRAGMENT`, mae archwilio i fyny yn cael ei hepgor; pan fo cynnal peilio heb ddrino, mae `on_path_emsgsize` yn crynu'r uchaf mewn 0 RTT, yna archwilio i fyny fesul cam a stop sochnol. Pan fo pecynnau bach yn gweithio'n arferol ond pecynnau mawr yn collid yn ddilys, penderfynir ffos du, newid yn ôl i 1200 yna ail-archwilio gyda 3, 8, 15, 30 eiliad o adferu.

- Mae `add_path_at` yn amgenyn slot wedi'i treiddio ar gysylltiad newydd, gan gadw cyflwr rhifau pecyn y llwybr.
- Mae `retire_path` / `retire_stale_path` yn treiddio llwybr penodol neu llwybr heb ateb am amser hir; mae `free_path_slot_cnt` yn holi slotau adgyferadwy.
- Mae `rebind_path` yn ail-basio'r gwrthwyneb ar newid cyfeiriad; mae `find_rebind_path` yn darganfod llwybrau ar gyfer ail-basio.
- Mae `on_path_lost` yn naddio llwybr coll; mae `drain_path` yn cau ar ôl gwahardd y pecynnau ar y ffordd.
- Mae `register_peer_addr` / `is_known_peer` yn cadw cyfeiriadau gwrthwyneb derbyniol; mae `observed_addr` / `announce_observed_addr` yn prosesu cyfeiriadau gwrthwyneb NAT a welwyd.

### Llifoedd, Gwerthfedd a Datagramau

Mae `StreamClass` yn gwahanu `Control` (signalu a chatalog), `Highspeed` (gorsafol mawr) a `Smooth` (cynnen a anarbedd isel); trefn trawiad yw `Control > Highspeed > Smooth`, mae `Smooth` yn cadw isafswm gwrth-drywanu. Mae `set_congestion_mode(mode, now)` yn newid modd `mpath-cc` ar gyfer pob llwybr anghywir.

Mae `PathState` yn `Probe`, `Active`, `Standby`, `Draining`, `Closed`; mae `is_live` yn penderfynu os gall llwybr dal gario traffig. Mae `CloseReason` yn gwahanu cau arferol, goramser, bwrus, gwall protocol, gwrthod, anghydnawsdeb fersiwn ac anghydnawsdeb sesiwn.

### Gwybodaeth

Mae `stats()` yn dychwelyd `SessionStats`, gan gynnwys cyflwr, rhif sesiwn, nifer llwybrau, nifer llwybrau gweithredol, ffenestr a beidiau ar y ffordd, cyfradd cyflwyno a chyfradd llyfnhau, `srtt` lleiaf, oedi trefn fwyaf, cyfradd collfwn waet, nifer pecynnau ail-anfon, byffer derbyn a cheid anfon.

Mae `path_stat_into(&mut Vec<PathStat>)` yn llenwi snapshot fesul llwybr, mae meysydd yn cynnwys `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. Mae `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` yn darparu holi unigol.

### Fformat Llinell a FEC

Mae'r modul `wire` yn allforio pennyn 11 beid, fframau cyfunadwy, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` a mathau `PacketKind`, gellir eu adeiladu neu eu gwirio heb sesiwn.

Mae'r modul `fec` yn allforio `FecEncoder`, `FecDecoder` a `FecParityFrame`, gan darparu gwall-ghyfrif blaenllawn grŵp y tu allan i sesiwn; mae `fec_group_len` a `fec_parity_cnt` mewn `MpConfig` yn rheoli'r gymhareb rhagosodedig o fewn y sesiwn.

### Cyfansoddi

| Mae                                | Gwerth rhagosodedig | Ystyr                                    |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472         | MTU cychwynnol a uchaf                   |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB      | Ffenestr sesiwn                          |
| `path_max`                         | 32                  | Uchafswm llwybr                          |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16           | Oedi a chadarnhau gwan                   |
| `keepalive` / `idle_timeout`       | 15 s / 60 s         | Cadw mewn byw a goramser yn annibynnol   |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0               | Grŵp FEC a nifer pecynnau hafalder       |
| `cc`                               | Rhagosodedig        | Cyfansoddiad rheolaeth gwerthfedd llwybr |

## Manylebau Perfformiad Archwilio

${ ./bench/detail.md }
