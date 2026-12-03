# Daudzceļu uzticams pārsūtīšanas protokols

`MpSession` ir bez I/O daudzceļu uzticamas pārsūtīšanas stāvokļu automāts: izsaucesis ievieto saņemtos datumgrammas un `Instant`, un izņem gaidāmās nosūtīšanas datumgrammas. Rokasdzīšņas, katra ceļa neatkarīgā pakas numuru telpa, selektīvā pārsūta starp ceļiem, plūsmas grafiks un kongestijas kontrole tiek pabeigti stāvokļu automātā.

Tajā pašā sesijā pēc plūsmas var izvēlēties `Control` / `Highspeed` / `Smooth` sūtīšanas kanālu; katrs ceļš uztur ātruma un gluduma kongestijas kontroles kanālus; ceļus var pievienot, atcelt, uz vietas pārņemt un pārsaitēt, izmantojot vairākas tīkla saskarnes, pārvietošanos un avārijas pārslēgšanos.

Kodols nav atkarīgs no asinhronās izpildes vides. Vadu formātu atkārtoti izmanto [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), kongestijas algoritmu atkārtoti izmanto [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), asinhrono vadītāju skatīt [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) un [hio](https://atomgit.com/net3/hio).

## Veiktspēja

${ ./bench/overview.md }

## Lietošana un saskarne

```rust
//! Pērnators: uz atmiņas atpakaļsaistes rindas izveido divus bez izpildes vides `MpSession` galus un apmainās ar datiem.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Izņem šīs kļūdas gaidāmās datumgrammas un pakārpakā nodod pretim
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

  // Servera pusē iepriekš iestatīts lokālais ports, klients aktīvi pievieno servera ceļu
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Turpina-uz priekšu rokaszdzīšņa, kamēr abi ienāk Active stāvoklī
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Atver ātru sakārtotu plūsmu, raksta un pabeidz
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Vadī pretim pārkopojumā, izņem pilnu bloku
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

`new(role, cfg, local_port_li, now)` izveido sesiju; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` vaicā savienības stāvokli.

Datu ievade ir `on_datagram(path_id, &[u8], now)` un bez kopijas `on_datagram_bytes(path_id, Bytes, now)`, atgrieztā vērtība ir patērēto baitu skaits. Datu izvade ir `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` vai ar `TxSink` `poll_transmit_into` vietas rakstīšanu izsaucesis bufera pulkā. `next_timer(now)` atgriež nākamo vadīšanas brīdi.

Plūsmas saskarne: `open_stream(class, ordered)` izveido plūsmu, `queue_send` / `queue_send_or_return` raksta, `finish_stream` pabeidz sūtīšanu, `poll_chunk` izņem `Chunk { stream, data, fin }`, `set_stream_class` var uz vietas pārslēgt kanālu aktīvai plūsmai.

Sesijas līmeņa neuzticamas datumgrammas apstrādā `max_datagram_payload`, `queue_datagram` un `poll_datagram`.

### Ceļu pārvaldība

`add_path` / `add_path_with_caps` / `add_path_with_meta` pievieno ceļu un atgriež ceļa numuru. `add_path_with_meta` pēc adreses ģimenes izvēlās sākotnējo MTU un izpētes robežu: IPv4 no 1340 baitiem, robeža 1472, IPv6 no 1200 baitiem, robeža 1452, milzu kadrera indikators līdz 8972. Ar `MAY_FRAGMENT` lekt pāri augšup izpētei; ja nav fragmentācijas, `on_path_emsgsize` nulles RTT sašaurina augšējo robežu, tad ar vietas un agras apstāšanās soļiem pēta augšup. Mazas pakas normālas, bet lielas pakas nepārtraukti zaudētas – noteikt melno caurumu, samazināt līdz 1200 un ar 3, 8, 15, 30 sekunžu atkāpies pārpētīt.

- `add_path_at` ar jaunu kanālu uz vietas pārņem atcelto slotu, saglabājot līnijas pakas numuru stāvokli.
- `retire_path` / `retire_stale_path` atceļ norādīto vai ilgu laiku bez atbildes ceļu, `free_path_slot_cnt` vaicā atgūstamos slotus.
- `rebind_path` pēc adreses izmaiņas pārsaitē pretim, `find_rebind_path` meklē pārsaitējamus ceļus.
- `on_path_lost` apzīmē zaudētu ceļu, `drain_path` aizver pēc ceļā esošo paku iztukšošanas.
- `register_peer_addr` / `is_known_peer` uztur pieņemamos pretīna adreses, `observed_addr` / `announce_observed_addr` apstrādā NAT novēroto adresi.

### Plūsmas, kongestija un datumgrammas

`StreamClass` iedalās `Control` (sinyals un katalogi), `Highspeed` (priekšplāna partijas) un `Smooth` (fona zema latences); grafikšanas secība ir `Control > Highspeed > Smooth`, `Smooth` saglabā izsalkuma novēršam apakšējo robežu. `set_congestion_mode(mode, now)` visiem neuzticamiem ceļiem pārslēdz `mpath-cc` režīmu.

`PathState` ir `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` nosaka, vai ceļš vēl var nesēt datplūsmu. `CloseReason` atšķir normālu aizvērt, laika limitu, aizņemtību, protokola kļūdu, atteikumu, versijas neatbilstību un sesijas neatbilstību.

### Novērošana

`stats()` atgriež `SessionStats`, kas satur stāvokli, sesijas numuru, ceļu skaitu, aktīvo ceļu skaitu, logu un ceļā esošos baitus, nodošanas ātrumu un pacing ātrumu, minimālo `srtt`, maksimālo rindas aizkavu, sliktāko zudumu koeficientu, pārsūtīto pakas skaitu, uztvere buferi un sūtīšanas rindu.

`path_stat_into(&mut Vec<PathStat>)` aizpilda ceļu konkrētus momentuzņēmumus, lauki ietver `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` sniedz vienīgas vaicājumus.

### Vadu formāts un FEC

`wire` modulis eksportē 11 baitu pakas virsrakstu, savienojamus kadrus, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` un `PacketKind` tipus, kas var tikt izveidoti vai pārbaudīti neatkarīgi no sesijas.

`fec` modulis eksportē `FecEncoder`, `FecDecoder` un `FecParityFrame`, piedāvājot grupētu priekšskatīšanas kļūdu labošanu sesijas ārpusē; `MpConfig` `fec_group_len` un `fec_parity_cnt` kontrolē sesijas iekšējo noklusējuma attiecību.

### Konfigurācija

| Lauks                              | Noklusētais    | Nozīme                                             |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Sākotnējais un augšējais MTU                       |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Sesijas logs                                       |
| `path_max`                         | 32             | Ceļu robeža                                        |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Aizkavēts un samazinātas frekvences apstiprinājums |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Dzīves turpināšana un tukšgaitas laika limits      |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC grupas un pārbaudes pakas skaits               |
| `cc`                               | Noklusētais    | Ceļa kongestijas kontroles konfigurācija           |

## Veiktspējas izpētes detalizācijas

${ ./bench/detail.md }
