# Tora diyarkirî û Simulatora NAT

`mpath-sim` protokola pir-rêyî li bîra saf de dikare bimeşîne: saeta vîrtûel bûyerên to-ve pêşve dibe, gata NAT-a 9 rewşan nûnîsîn û filtreyî diyar dike, girêdan li gorî mîhengê derengbûn, windahîbûna pakêtan û sînor-bûna lezê daguhêze; heman kod dikare senaryoyên WAN-a deqîyeyî di çend milîsaniyeyî de bi encamên dubarebar biqeşimîne.

Ew ne girêdayî karta tora rastîn e û ne jî serkewîna runtime-a asînkron; bi rêya `SimWorld` guzer, socket, girêdan û xwezka lêdan-dinavbirinê derdixe, ji bo testên yekîneyî û testên veguhestinê rasterast bikarîne.

## Bikaranîn û Navber

```rust
//! Nîşandana temamkirina dest-danê û veguhestina yek çêk di tora vîrtûel-a diyarkirî de.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Dana gihê sabît dike ku windahîbûna pakêtan, lê-dinû û rêze-dema bi tevahî dubarebar be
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

  // Girandina socket-a vîrtûel û standina navnîşa tora giştî ya aliyê xizmetê
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Bi her gav 2 ms dema vîrtûel pêşve bide, heta ku her du aliyan dest-danê temam bikin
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

  // Bişînin yek çêk û li aliyê din bixwînin, dawî bike bi FIN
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
  println!("Dema vîrtûel {:?} {} byte hatin wergirtin", world.elapsed(), got.len());
  Ok(())
}
```

Kod-a tevahî li [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) ye.

### `SimWorld`

`SimWorld::new(seed)` karevîna cîhan-a clone-ker çêdike; heman gih û rêzeya lêzêdekirinan bi encamên wekhev tevdigihînin.

- `add_node` / `add_node_with_nat`: Guzer û tevgera NAT zêde dike, ID-yê guzer vedigere.
- `bind_socket` / `bind_socket_with_mtu`: Li guzerê socket-a vîrtûel-a UDP an TCP digire.
- `node_pub_addr`: Navnîşa tora giştî ya guzer piştî nûnîsîna NAT digire.
- `set_node_profile` / `set_socket_profile`: Parametreyên girêdanê guhêrîne.
- `set_blackout` / `set_socket_blackout`: Qutbûna girêdanê simûle dike.
- `rebind_nat`: Guzer destûr dike ku IP-yê tora giştî biguherîne, senaryoyên geştûgûstînê vedigire.
- `node_stat`: Hejmarên kumûlatîf ên şandin/wergirtin, windahîbûna pakêtan û ECN bixwîne.
- `now` / `elapsed` / `advance_by` / `step`: Dema vîrtûel pêşve bibe.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: Girtina pakêtan û rêje-keriyê serêna pakêtan.

### `LinkProfile`

Taybetmendiyên fîzîkî û xizmetkar-a yek-alî ya girêdanekê diyar dike; nirxên ji bo dema yekem girêdanek paqijkirî ya 20 ms e:

- `prop_delay`, `jitter`: Derengbûna belavbûnê û lê-dinû-yê wekhev.
- `bw_bps`, `queue_byte_cap`: Leza xwarî-bûn-a DropTail û sînora jîndar.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: Tok-kevên lez yek an du lez; pakêtan winda bike an ECN lê bike.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: Windahîbûna pakêtên serxwebûyî û windahîbûna bertîşê Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: Rêzbûna xerab û çiya-derengbûnên dilî.
- `ack_compress_span`: ACK-yên biçûk bi hev de bike.
- `blackout`, `block_udp`, `mtu`: Qutbûna girêdanê, tenê astengkirina UDP, cihê reşê MTU-yê rêyê.
- `codel_target`, `codel_interval`, `codel_ecn`: Birêvebirina jîndar-a çalak a CoDel.
- `tcp_rto`: Çawa-dîtina nûşandînê piştî windahîbûna perçeyê li ser TCP-yê bi bawerî.

`SimLinkStat` hejmarên bayt/pakêtên şandin û wergirtin ji bo her aliyê komeleye, û sedemên windahîbûna pakêtan wek rasthatinî, jîndar, tok-kev, NAT, MTU, CoDel, cihê reş û nîşanên ECN, hejmarê nûşandîna TCP.

### `SimNat`

`SimNat` gata rewşdar-a rastîn e ku li gorî `NatType` rêdide: ji bo NAT-a konîk nûnîsîna bê-têkildarî-berhê destpêkê parastin dike, ji bo NAT-a simetrîk perçeyên li gorî 5-tuple-ya armancê belav dike, û filtreyî têgihiştinê ya bê-têkildarî-berhê, têkildarî-adresê û têkildarî-perçeyê bi taybetî çêdike. `with_port_range` dikare cihê nûnîsîna perçeyan teng bike an fireh bike, ji bo çêkirina senaryoyên simetrîk-a hişk.

### Birêvebirina civatî

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: Şandin/wergirtin û dem-sajînên cot-civatê pêşve bide.
- `drive_flow_li(world, flow_li, step)`: Çend koma `SimFlow` bi hev re pêşve bide, xwezka xwarî-bûn-a heman parve bike.
- `run_pair(world, future_a, future_b, max_sim_dur)`: Du future li ser dema vîrtûel bi hev re bigere, guncav e ji bo pêvajoyên asînkron wek lêdan-dinavbirinê.

### Lêdan-dinavbirin û Navberî

`world.host(node_id)` `SimPunchHost` vedigere, `mpath_punch::PunchHost` temam dike, destûrê dide ku taktîka lêdan-dinavbirin-a rastîn li ser guzerên simûleyê bimeşe. `SimControlPair::new(world, ep_a, ep_b, one_way)` cot-kanala kontrolê bi derengbûna belavbûnê çêdike, bi hev re `ControlChannel` û `PunchSignal` temam dike.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` li ser her girêdanekê serê 4 byte `ChannelData` zêde dike, li gorî çana wê veguhestina navberî bi hev re bikarîne; `RelayQueue::push_drop_oldest` û `PushOutcome` jîndar-a sînorkirî û rêbûna windakirinê peyda dike, `ChannelDataHdr` ji bo koder/şiferê serê berpirs e.

### Girtina pakêtan û Rêje-kerî

`PcapWriter` dikare format-a libpcap binivîse, hêsankirina kontrolê bi Wireshark; `SimPacketTrace` guzer, cureya pakêtê, hejmara rêzê û dirêjahiya her pakêt-a şandî tomar dike, ji bo bawerkirina lêk-xwendin û rêjeya FEC.

### Crate-yên têkildar

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Danasîna sans-I/O ya ku tê ceribandin.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstraksiyona girêdanê û bîferê.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Pênaseyên cureyên NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Rêbazên derbaskirinê li ser hosteyê simulekirî têne meşandin.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Pêkanîna heman danasînê li ser dema pêkanîna rastîn.
