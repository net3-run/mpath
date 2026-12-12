# Deterministiško tinklo ir NAT simuliatorius

`mpath-sim` leidžia daugiakeliams protokolams veikti grynoje atmintyje: virtualus laikrodis stumia diskrečiuosius įvykius, 9 būsenų NAT vartai nustato susiejimą ir filtravimą, grandys pagal konfigūraciją taiko delsą, paketų praradimą, greičio ribojimą, tas pats kodas per milisekundes įvykdo minučių trukmės WAN scenarijus, o rezultatai atkuriami.

Jis nesusietas su tikrais tinklo adapteriais ir nepriklauso nuo asinchroninės vykdymo aplinkos; per `SimWorld` atskleidžia mazgus, socket'us, grandis ir skylės perdirbimo (punching) hostus, kad juos galėtų tiesiogiai valdyti vienetų testai ir regresijos atvejai.

## Naudojimas ir sąsaja

```rust
//! Demonstruoja rankos paspaudimą deterministiniame virtualiame tinkle ir vieno srauto perdavimą.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Fiksuotas seed'as leidžia visiškai atkurti paketų praradimą, drebėjimą ir laiko seką
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Susiejamas virtualus socket'as ir gaunamas serverio viešasis adresas
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Kiekvieną kartą stumiama 2 ms virtualaus laiko, kol abi pusės užbaigia rankos paspaudimą
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Siunčiamas vienas srautas ir skaitomas priešingoje pusėje, galiausiai baigiama su FIN
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Virtualus laikas {:?} gauta {} baitų", world.elapsed(), got.len());
  Ok(())
}
```

Visas kodas rasite [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` sukuria klonuojamą pasaulio handle'į; tas pats seed'as ir operacijų seka duoda tuos pačius rezultatus.

- `add_node` / `add_node_with_nat`: prideda mazgą ir NAT elgesį, grąžina mazgo ID.
- `bind_socket` / `bind_socket_with_mtu`: mazge susieja virtualų UDP arba TCP socket'ą.
- `node_pub_addr`: gauna mazgo viešąjį adresą po NAT susiejimo.
- `set_node_profile` / `set_socket_profile`: pakeičia grandies parametrus.
- `set_blackout` / `set_socket_blackout`: imituoja grandies nutrūkimą.
- `rebind_nat`: leidžia mazgui pakeisti viešąjį IP, aprėpiant roamingo scenarijus.
- `node_stat`: nuskaito sukauptus siuntimo/priėmimo, paketų praradimo ir ECN skaitiklius.
- `now` / `elapsed` / `advance_by` / `step`: stumia virtualų laiką.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: paketų gaudymas ir kiekvieno paketo antraštės pėdsakai.

### `LinkProfile`

Aprašo vienkryptės grandies fizines ir operatoriaus charakteristikas; numatytosios reikšmės atitinka 20 ms švarią grandį:

- `prop_delay`, `jitter`: sklidimo delsa ir tolygus drebėjimas.
- `bw_bps`, `queue_byte_cap`: DropTail siaurosios vietos pralaidumas ir eilės riba.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: vieno arba dviejų greičių žetonų kibiras, galintis mesti paketus arba žymėti ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: nepriklausomas paketų praradimas ir Gilbert-Elliott protrūkių paketų praradimas.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: pertvarkymas ir sunkiųjų uodegų delsos šuoliai.
- `ack_compress_span`: mažų ACK sujungimas.
- `blackout`, `block_udp`, `mtu`: grandies nutrūkimas, blokuojamas tik UDP, kelio MTU juodoji skylė.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel aktyvus eilių valdymas.
- `tcp_rto`: patikimo TCP nešiklio laukimas pakartotiniam siuntimui po segmento praradimo.

`SimLinkStat` apibendrina kiekvienos krypties siųstų/gautų baitų/paketų skaičių, taip pat atsitiktinio, eilės, žetonų kibiro, NAT, MTU, CoDel, juodosios skylės ir kitų paketų praradimo priežasčių, ECN žymėjimų bei TCP pakartotinio siuntimo skaitiklius.

### `SimNat`

`SimNat` yra tikrų būsenų vartai, nukreipiantys pagal `NatType`: kūginiam NAT palaiko nuo galinio taško nepriklausomą susiejimą, simetriniam NAT pagal paskirties eilutę paskiria portus ir atitinkamai įgyvendina nuo galinio taško nepriklausomą, nuo adreso priklausomą ir nuo porto priklausomą įeinančių jungčių filtravimą. `with_port_range` gali susiaurinti arba išplėsti susiejimo portų erdvę, naudojamą griežtam simetriniam scenarijui sukurti.

### Sesijų valdymas

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: stumia poros sesijų siuntimą/priėmimą ir laikmačius.
- `drive_flow_li(world, flow_li, step)`: vienu metu stumia kelias `SimFlow` grupes, besidalijančias tuo pačiu siaurosios vietos mazgu.
- `run_pair(world, future_a, future_b, max_sim_dur)`: lygiagrečiai apklausia du future'us virtualiame laike, tinka asinchroniniams procesams, tokiems kaip skylės perdirbimas.

### Skylės perdirbimas ir perdavimas

`world.host(node_id)` grąžina `SimPunchHost`, įgyvendinantį `mpath_punch::PunchHost`, leidžiantį tikroms skylės perdirbimo strategijoms veikti imituotuose mazguose. `SimControlPair::new(world, ep_a, ep_b, one_way)` sukuria porą valdymo kanalų su sklidimo delsa, kartu įgyvendinančių `ControlChannel` ir `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` bet kurioje grandyje prideda 4 baitų `ChannelData` antraštę ir pagal kanalą multipleksuoja perdavimo srautą; `RelayQueue::push_drop_oldest` ir `PushOutcome` suteikia ribotą eilę ir metimo strategiją, `ChannelDataHdr` atsakingas už antraštės kodavimą/dekodavimą.

### Paketų gaudymas ir pėdsakai

`PcapWriter` gali rašyti libpcap formatu, patogu tikrinti su Wireshark; `SimPacketTrace` įrašo kiekvieno išsiųsto pranešimo mazgą, paketo tipą, eilės numerį ir ilgį, naudojamus sąnaudų ir FEC proporcijos patikrinimams.

### Susiję crate'ai

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：testuojama sans-I/O sesija.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：sąsajos ir buferiavimo abstrakcijos.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT tipų apibrėžimai.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：pralaužimo strategijos vykdymas imituotoje prieglobos sistemoje.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：tos pačios sesijos įgyvendinimas realioje vykdymo aplinkoje.
