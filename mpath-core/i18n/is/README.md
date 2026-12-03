# Fjölvegna áreiðslusamþyttingarprótóll

`MpSession` er I/O-frí fjölvegna áreiðslusamþyttingar ástandavél: kallandi sendir inn móttöknum datagram og `Instant`, og tekur út datagram í bið. Handföst, sjálfstæð pakkanúmergeira fyrir hvern vega, valkruf endurframsending milli vegna, straumskipulagning og tæpistýring eru allgerðar innan ástandavélarinnar.

Í sömu samkallun má velja `Control` / `Highspeed` / `Smooth` sendingarrás strómi; hver vega viðheldur tveimur tæpistýringarrás, hrað- og slæð; vega má bæta við, loka, taka við á staðnum og endertengja, fyrir fjöl netgervirki, umferð og bjargaútreiðslu.

Kjarninn er frágenginn ósamstilltum keyrslustóli. Línusniðið endurnýtir [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), tæpialgórítminn endurnýtir [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), ósamstillta stjórnun sjá í [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) og [hio](https://atomgit.com/net3/hio).

## Afköst

${ ./bench/overview.md }

## Notkun og gátta

```rust
//! Sýnir hvernig tveimur `MpSession` mótaðilum án keyrslustóls er stofnað á innminnis-hringrásiröð og skipt gögnum milli þeirra.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Taka út datagram í bið í þessari úrskurði, gefa pakka fyrir pakka til mótaðila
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

  // Serverinn stillir staðbundna gátt, krefjandi bætir sjálft við vega serversins
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Handföst fram og til baka, þar til báðir mótaðilar eru í Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Opna hraðarun raðaðan straum, skrifa og loka
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Drifa mótaðila endurbyggingu, taka út heila einingu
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

`new(role, cfg, local_port_li, now)` býr til samkallun; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` spyrja um tengistöðu.

Gagnaingangur er `on_datagram(path_id, &[u8], now)` og núlýskurðar `on_datagram_bytes(path_id, Bytes, now)`, skráningsgildi er notað byltistærð. Gagnaútgangur er `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, eða nota `poll_transmit_into` frá `TxSink` til að skrafa á staðnum í búningarpóli kallanda. `next_timer(now)` skrárir næstu stund sem krefst afliðs.

Straumgátta: `open_stream(class, ordered)` býr til straum, `queue_send` / `queue_send_or_return` skrárir, `finish_stream` lokar sendingu, `poll_chunk` tekur út `Chunk { stream, data, fin }`, `set_stream_class` getur skipt um rás á virkum straum á staðnum.

Samkallunarstigs óreiðslulegir datagram eru hafðir með `max_datagram_payload`, `queue_datagram` og `poll_datagram`.

### Vegastýring

`add_path` / `add_path_with_caps` / `add_path_with_meta` bætir við vega og skráir veganúmer. `add_path_with_meta` velur upphaflegan MTU og skoðunarhlöð samkvæmt vistgerð: IPv4 byrjar á 1340 byltum, hlöð 1472, IPv6 byrjar á 1200 byltum, hlöð 1452, stórskurðarvísun getur náð 8972. Með `MAY_FRAGMENT` er sprettið yfir skoðun; þegar óskurðunarstefna er studd er `on_path_emsgsize` notað til að skerða efri mörk með núll RTT, síðan skoðað upp með staðbundnum og fyrri stöðvunartakmörkum. Þegar smápakkar ganga en stórir pakkar tapa í röð er ákveðið að sé svarti hólur, lækkað niður á 1200 og endurskoðað með afturhliðrun 3, 8, 15, 30 sekúndum.

- `add_path_at` tekur við afsalnu sæti á staðnum með nýjum tengilið, varðveiti pakkanúmerstöðu línu.
- `retire_path` / `retire_stale_path` afsalar tilgreind eða lengi svarlausa vega, `free_path_slot_cnt` spyr um endurnýtanlegir sætir.
- `rebind_path` endertengir mótaðila eftir vistbreyting, `find_rebind_path` leitar að endertengjanlegum vega.
- `on_path_lost` merkir vega tap, `drain_path` lokar eftir því að tæma ferðandi pakka.
- `register_peer_addr` / `is_known_peer` viðheldur viðtengjanlegum mótaðila vistum, `observed_addr` / `announce_observed_addr` meðhöndlar NAT uppgrunnar vistir.

### Straumar, tæping og datagram

`StreamClass` skiptir í `Control` (skilaboð og einkrá), `Highspeed` (fyrirsjáð flutningur) og `Smooth` (bakgrunnur og lág bið); skipulagsröð er `Control > Highspeed > Smooth`, `Smooth` varðveitir neðri mörk gegn sultun. `set_congestion_mode(mode, now)` skiptir um `mpath-cc` ham á öllum óreiðslulegum vögum.

`PathState` er `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` ákvarðar hvort voga sé enn hægt að berja rita. `CloseReason` greinir eðlilega lokuð, tímaupphaf, upptekinn, prótöllvilla, hafið, úrgerið sem ekki passar og samkallun sem ekki passar.

### Uppgrunnir

`stats()` skrárir `SessionStats`, inniheldur stöðu, samkallunarnúmer, fjölda vegna, fjölda virkra vegna, glugga og ferðandi byltir, aflunarhraða og hlutfallsins hraða, lægsta `srtt`, hámarkið röðunarbíð, versta pakkatapshlutfall, fjölda endurframsendingarpakka, móttöku búning og sendi röð.

`path_stat_into(&mut Vec<PathStat>)` fyllir vega-skyrisni, reitir innihalda `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` veita einstaklingsupplýsingar.

### Línusnið og FEC

`wire` eining gefur út 11 byltir pakkahöfuð, samanfarandi ramma, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` og `PacketKind` mbl. gerðir, má mygja fram eða athuga gagna pakkann óháð samkallun.

`fec` eining gefur út `FecEncoder`, `FecDecoder` og `FecParityFrame`, veitir flokkt forréttunarskýringar utan samkallunar; `fec_group_len` og `fec_parity_cnt` í `MpConfig` stjórna sjálfgefnum hlutfalli innan samkallunar.

### Stillanir

| Reitur                             | Sjálfgefið gildi | Merking                             |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472      | Upphafleg og efri mörk MTU          |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB   | Samkallunar gluggi                  |
| `path_max`                         | 32               | Efri mörk vegna                     |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16        | Bíð og lægri tíðni staðfestun       |
| `keepalive` / `idle_timeout`       | 15 s / 60 s      | Lifskynjun og tómstunda tímaupphaf  |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0            | FEC flokkur og athugaða pakkafjöldi |
| `cc`                               | Sjálfgefið       | Voga tæpistýring stillanir          |

## Afkösts mat í smáatriðum

${ ./bench/detail.md }
