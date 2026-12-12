# Deterministická sieť a emulátor NAT

`mpath-sim` umožňuje spúšťať viacestové protokoly výlučne v pamäti: virtuálne hodiny posúvajú diskrétne udalosti, 9-stavová NAT brána určuje mapovanie a filtrovanie, spojenia podľa konfigurácie zavádzajú oneskorenie, stratu paketov či obmedzenie rýchlosti. Rovnaký kód dokáže za milisekundy zvládnuť minútové scenáre WAN a výsledky sú reprodukovateľné.

Nepripája sa k skutočným sieťovým rozhraniam ani nespoľehá na asynchrónny runtime. Prostredníctvom `SimWorld` poskytuje uzly, sokety, spojenia a hostiteľa pre prerážanie tunelov, ktoré môžu priamo ovládať jednotkové aj regresné testy.

## Použitie a rozhrania

```rust
//! Ukážka dokončenia trojrutného rukoväťovania a prenosu jedného toku v deterministickej virtuálnej sieti.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Fixná semienka zaručujú úplnú reprodukovateľnosť straty paketov, chvenia aj časovania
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

  // Pripojte virtuálny soket a získajte verejnú adresu servera
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Každý krok posúva virtuálny čas o 2 ms, kým obe strany nedokončia rukoväťovanie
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

  // Odošlite tok, prečítajte ho na druhej strane a nakoniec ukončite pomocou FIN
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
  println!("Virtuálny čas {:?} – prijatých {} B", world.elapsed(), got.len());
  Ok(())
}
```

Úplný kód nájdete v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` vytvorí kopírovateľnú rukoväť sveta; rovnaká semienka a rovnaké poradie operácií vždy vygenerujú rovnaký výsledok.

- `add_node` / `add_node_with_nat`: pridá uzol vrátane jeho správania NAT a vráti ID uzla.
- `bind_socket` / `bind_socket_with_mtu`: na uzle pripojí virtuálny UDP alebo TCP soket.
- `node_pub_addr`: získa verejnú adresu uzla po NAT mapovaní.
- `set_node_profile` / `set_socket_profile`: nahradí parametre spojenia.
- `set_blackout` / `set_socket_blackout`: simuluje prerušenie spojenia.
- `rebind_nat`: nútí uzol zmeniť verejnú IP adresu, čím sa pokrývajú scenáre roamingu.
- `node_stat`: prečíta kumulatívne počty odoslaných a prijatých dát, stratených paketov a značiek ECN.
- `now` / `elapsed` / `advance_by` / `step`: posúva virtuálny čas.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: zachytávanie paketov a sledovanie hlavičiek jednotlivých paketov.

### `LinkProfile`

Opisuje fyzické a prevádzkové vlastnosti jednosmerného spojenia; predvolené hodnoty predstavujú čisté spojenie s oneskorením 20 ms:

- `prop_delay`, `jitter`: oneskorenie šírenia a rovnomerné chvenie.
- `bw_bps`, `queue_byte_cap`: priepustnosť úzkeho hrdla DropTail a horná hranica frontu.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: jednosadzbový alebo dvojsadzbový tokenový kôš, ktorý môže pakety odhadzovať alebo označovať ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: nezávislá strata paketov a nárazová strata podľa Gilbertovho–Elliottovho modelu.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: nesprávne usporiadanie a špičky oneskorenia s ťažkým chvostom.
- `ack_compress_span`: spája malé potvrdenia ACK.
- `blackout`, `block_udp`, `mtu`: prerušenie spojenia, blokovanie iba UDP a čierna diera cestnej hodnoty MTU.
- `codel_target`, `codel_interval`, `codel_ecn`: aktívne riadenie frontu CoDel.
- `tcp_rto`: čakacia doba na opätovné odoslanie po strate segmentu spoľahlivého prenosu TCP.

`SimLinkStat` súhrnne zaznamenáva počet odoslaných a prijatých bajtov a paketov v každom smere, príčiny straty paketov (náhodné, frontové, tokenového koša, NAT, MTU, CoDel, čierna diera), označenia ECN aj počty opätovných odoslaní TCP.

### `SimNat`

`SimNat` je skutočná stavová brána smerujúca podľa `NatType`: pri kužeľovom NAT udržiava mapovanie nezávislé od koncových bodov, pri symetrickom NAT prideľuje porty podľa cieľového tuple a implementuje filtrovanie prichádzajúceho prevádzky nezávislé od koncových bodov, závislé od adresy alebo závislé od portu. `with_port_range` môže zúžiť alebo rozšíriť priestor mapovaných portov, čím umožňuje vytvoriť prísne symetrické scenáre.

### Ovládanie relácií

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: posúva odosielanie, prijímanie a časovače dvojice relácií.
- `drive_flow_li(world, flow_li, step)`: súčasne posúva viacero skupín `SimFlow`, ktoré zdieľajú rovnaký uzol s úzkym hrdlom.
- `run_pair(world, future_a, future_b, max_sim_dur)`: v jednom virtuálnom čase paralelne vyvoláva dva future, čo je vhodné pre asynchrónne postupy ako prerážanie tunelov.

### Prerážanie tunelov a sprostredkovanie

`world.host(node_id)` vráti `SimPunchHost`, ktorý implementuje `mpath_punch::PunchHost`, takže skutočné stratégie prerážania tunelov možno spúšťať na simulovaných uzloch. `SimControlPair::new(world, ep_a, ep_b, one_way)` vytvorí dvojicu riadiacich kanálov s oneskorením šírenia a zároveň implementuje `ControlChannel` aj `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` pridá do ľubovoľného spojenia 4-bajtovú hlavičku `ChannelData` a podľa kanála multipleksuje sprostredkovanú prevádzku; `RelayQueue::push_drop_oldest` a `PushOutcome` poskytujú front s obmedzenou kapacitou a stratégiu odhadzovania, zatiaľ čo `ChannelDataHdr` zabezpečuje kódovanie a dekódovanie hlavičiek.

### Zachytávanie paketov a trasovanie

`PcapWriter` dokáže zapisovať do formátu libpcap, čo uľahčuje skúmanie pomocou Wiresharku; `SimPacketTrace` zaznamenáva uzol, typ paketu, poradové číslo a dĺžku každého odoslaného paketu, čo slúži na overovanie nákladov aj pomeru FEC.

### Súvisiace crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Testovaná sans-I/O relácia.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstrakcia prepojenia a vyrovnávacej pamäte.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Definície typov NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Spúšťanie stratégie prekonávania NAT na simulovanom hostiteľovi.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Implementácia tej istej relácie v reálnom prostredí vykonávania.
