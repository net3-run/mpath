# നിർണായക നെറ്റ്‌വർക്കും NAT സിമുലേറ്ററും

`mpath-sim` മൾട്ടിപാത്ത് പ്രോട്ടോക്കോളുകൾ പൂർണമായും മെമ്മറിയിൽ പ്രവർത്തിപ്പിക്കുന്നു: വെർച്വൽ ക്ലോക്ക് ഡിസ്ക്രീറ്റ് ഇവന്റുകൾ മുന്നോട്ട് നയിക്കുന്നു, 9-സ്റ്റേറ്റ് NAT ഗേറ്റ്‌വേ മാപ്പിങ്ങും ഫിൽട്ടറിങ്ങും നിർണയിക്കുന്നു, ലിങ്കുകൾ കോൺഫിഗറേഷൻ പ്രകാരം ഡിലേ, പാക്കറ്റ് നഷ്ടം, ബാൻഡ്‌വിഡ്ത്ത് പരിമിതി എന്നിവ ഏർപ്പെടുത്തുന്നു; അതേ കോഡ് മിനിറ്റുകൾ നീളുന്ന WAN സാഹചര്യങ്ങൾ മില്ലിസെക്കൻഡുകൾക്കുള്ളിൽ പൂർത്തിയാക്കി ആവർത്തിക്കാവുന്ന ഫലങ്ങൾ നൽകുന്നു.

ഇത് യഥാർത്ഥ നെറ്റ്‌വർക്ക് ഇന്റർഫേസുകളുമായി ബന്ധിപ്പിക്കുകയോ അസിങ്കി രൺടൈമുകളെ ആശ്രയിക്കുകയോ ചെയ്യുന്നില്ല. `SimWorld` വഴി നോഡുകൾ, സോക്കറ്റുകൾ, ലിങ്കുകൾ, പഞ്ചിംഗ് ഹോസ്റ്റുകൾ എന്നിവ പുറത്തേക്ക് വെളിപ്പെടുത്തി യൂണിറ്റ് ടെസ്റ്റുകളും റിഗ്രഷൻ കേസുകളും നേരിട്ട് ഡ്രൈവ് ചെയ്യാൻ അനുവദിക്കുന്നു.

## ഉപയോഗവും ഇന്റർഫേസുകളും

```rust
//! നിർണായക വെർച്വൽ നെറ്റ്‌വർക്കിൽ ഹാൻഡ്‌ഷേക്ക് പൂർത്തിയാക്കി ഒരു ഫ്ലോ കൈമാറുന്നതിന്റെ ഉദാഹരണം.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // സ്ഥിരമായ സീഡ് പാക്കറ്റ് നഷ്ടവും ജിറ്ററും ടൈമിങ്ങും പൂർണമായി ആവർത്തിക്കാവുന്നതാക്കുന്നു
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

  // വെർച്വൽ സോക്കറ്റ് ബൈൻഡ് ചെയ്ത് സർവർ ഭാഗത്തെ പബ്ലിക് വിലാസം നേടുക
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ഓരോ തവണയും 2 ms വെർച്വൽ സമയം മുന്നോട്ട് നയിക്കുക, ഇരുവശവും ഹാൻഡ്‌ഷേക്ക് പൂർത്തിയാകുന്നതുവരെ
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

  // ഒരു ഫ്ലോ അയച്ച് എതിർവശത്ത് വായിക്കുക; അവസാനം FIN ഉപയോഗിച്ച് അവസാനിപ്പിക്കുക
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
  println!("വെർച്വൽ സമയം {:?} ൽ {} ബൈറ്റുകൾ ലഭിച്ചു", world.elapsed(), got.len());
  Ok(())
}
```

മുഴുവൻ കോഡും [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs)-ൽ കാണുക.

### `SimWorld`

`SimWorld::new(seed)` ക്ലോൺ ചെയ്യാവുന്ന വേൾഡ് ഹാൻഡിൽ സൃഷ്ടിക്കുന്നു; ഒരേ സീഡും ഓപ്പറേഷൻ ക്രമവും ഒരേ ഫലം നൽകും.

- `add_node` / `add_node_with_nat`: നോഡുകളും NAT പെരുമാറ്റവും ചേർത്ത് നോഡ് ID തിരികെ നൽകുന്നു.
- `bind_socket` / `bind_socket_with_mtu`: നോഡിൽ വെർച്വൽ UDP അല്ലെങ്കിൽ TCP സോക്കറ്റ് ബൈൻഡ് ചെയ്യുന്നു.
- `node_pub_addr`: NAT മാപ്പിങ്ങിനുശേഷം നോഡിന്റെ പബ്ലിക് വിലാസം നേടുന്നു.
- `set_node_profile` / `set_socket_profile`: ലിങ്ക് പരാമീറ്ററുകൾ മാറ്റിസ്ഥാപിക്കുന്നു.
- `set_blackout` / `set_socket_blackout`: ലിങ്ക് തകരാർ സിമുലേറ്റ് ചെയ്യുന്നു.
- `rebind_nat`: നോഡിന്റെ പബ്ലിക് IP മാറ്റി റോമിംഗ് സാഹചര്യങ്ങൾക്ക് അനുയോജ്യമാക്കുന്നു.
- `node_stat`: സഞ്ചിത സെൻഡ/റിസീവ്, പാക്കറ്റ് നഷ്ടം, ECN കൗണ്ടുകൾ എന്നിവ വായിക്കുന്നു.
- `now` / `elapsed` / `advance_by` / `step`: വെർച്വൽ സമയം മുന്നോട്ട് നയിക്കുന്നു.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: പാക്കറ്റ് ക്യാപ്ചറും ഓരോ പാക്കറ്റിന്റെയും ഹെഡർ ട്രേസും നൽകുന്നു.

### `LinkProfile`

ഒരു ഏകദിശ ലിങ്കിന്റെ ഭൗതികവും ഓപ്പറേറ്റർ-സംബന്ധിതവുമായ സവിശേഷതകൾ വിവരിക്കുന്നു; ഡിഫോൾട്ട് മൂല്യം 20 ms ഡിലേയുള്ള ശുദ്ധമായ ലിങ്കാണ്:

- `prop_delay`, `jitter`: പ്രൊപ്പഗേഷൻ ഡിലേയും യൂണിഫോം ജിറ്ററും.
- `bw_bps`, `queue_byte_cap`: DropTail ബോട്ടിൽനെക്ക് ബാൻഡ്‌വിഡ്ത്തും ക്യൂ പരിധിയും.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: ഏക-നിരക്ക് അല്ലെങ്കിൽ ഇരട്ട-നിരക്ക് ടോക്കൺ ബക്കറ്റ്; പാക്കറ്റുകൾ നഷ്ടപ്പെടുത്തുകയോ ECN മാർക്ക് ചെയ്യുകയോ ചെയ്യാം.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: സ്വതന്ത്ര പാക്കറ്റ് നഷ്ടവും Gilbert-Elliott ബർസ്റ്റ് പാക്കറ്റ് നഷ്ടവും.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: റീഓർഡറിങ്ങും ഹെവി-ടെയിൽ ഡിലേ സ്പൈക്കുകളും.
- `ack_compress_span`: ചെറിയ ACK-കൾ സംയോജിപ്പിക്കുന്നു.
- `blackout`, `block_udp`, `mtu`: ലിങ്ക് തകരാർ, UDP മാത്രം തടസ്സപ്പെടുത്തൽ, പാത MTU ബ്ലാക്ക്‌ഹോൾ.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel ആക്ടീവ് ക്യൂ മാനേജ്മെന്റ്.
- `tcp_rto`: വിശ്വസനീയമായ TCP കാരിയറിൽ സെഗ്മെന്റ് നഷ്ടപ്പെട്ട ശേഷമുള്ള റീട്രാൻസ്മിഷൻ കാത്തിരിപ്പ്.

`SimLinkStat` ഓരോ ദിശയിലും കൈമാറിയ ബൈറ്റ്/പാക്കറ്റ് എണ്ണങ്ങൾ, കൂടാതെ റാൻഡം, ക്യൂ, ടോക്കൺ ബക്കറ്റ്, NAT, MTU, CoDel, ബ്ലാക്ക്‌ഹോൾ എന്നിവയാൽ കാരണമായ പാക്കറ്റ് നഷ്ടങ്ങൾ, ECN മാർക്കുകൾ, TCP റീട്രാൻസ്മിഷൻ എണ്ണം എന്നിവ സംഗ്രഹിക്കുന്നു.

### `SimNat`

`SimNat` എന്നത് `NatType` അനുസരിച്ച് റൂട്ട് ചെയ്യുന്ന യഥാർത്ഥ സ്റ്റേറ്റ് ഗേറ്റ്‌വേയാണ്: കോണിക്കൽ NAT-ക്ക് എൻഡ്‌പോയിന്റ്-സ്വതന്ത്ര മാപ്പുകൾ നിലനിർത്തുന്നു; സിമ്മെട്രിക് NAT-ക്ക് ലക്ഷ്യ ട്യൂപ്പിളുകൾ അനുസരിച്ച് പോർട്ടുകൾ അലോക്ക് ചെയ്യുന്നു; ക്രമമായി എൻഡ്‌പോയിന്റ്-സ്വതന്ത്ര, വിലാസ-സംബന്ധിത, പോർട്ട്-സംബന്ധിത എന്നീ ഇൻകമിംഗ് ഫിൽട്ടറിങ്ങുകൾ നടപ്പിലാക്കുന്നു. `with_port_range` മാപ്പിംഗ് പോർട്ട് സ്പേസ് ചുരുക്കുകയോ വികസിപ്പിക്കുകയോ ചെയ്ത് കഠിനമായ സിമ്മെട്രിക് സാഹചര്യങ്ങൾ സൃഷ്ടിക്കാം.

### സെഷനുകൾ ഡ്രൈവ് ചെയ്യൽ

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: ഒരു സെഷൻ ജോഡിയുടെ സെൻഡ/റിസീവും ടൈമറുകളും മുന്നോട്ട് നയിക്കുന്നു.
- `drive_flow_li(world, flow_li, step)`: ഒരേ ബോട്ടിൽനെക്ക് നോഡ് പങ്കിടുന്ന ഒന്നിലധികം `SimFlow` ഗ്രൂപ്പുകൾ ഒരേസമയം മുന്നോട്ട് നയിക്കുന്നു.
- `run_pair(world, future_a, future_b, max_sim_dur)`: വെർച്വൽ സമയത്തിൽ രണ്ട് future-കളെ സമാന്തരമായി പോൾ ചെയ്യുന്നു; പഞ്ചിംഗ് പോലുള്ള അസിങ്കി പ്രക്രിയകൾക്ക് അനുയോജ്യം.

### പഞ്ചിംഗും റിലേയും

`world.host(node_id)` `SimPunchHost` തിരികെ നൽകുന്നു; ഇത് `mpath_punch::PunchHost` നടപ്പിലാക്കി യഥാർത്ഥ പഞ്ചിംഗ് സ്ട്രാറ്റജികൾ സിമുലേറ്റഡ് നോഡുകളിൽ പ്രവർത്തിപ്പിക്കാൻ അനുവദിക്കുന്നു. `SimControlPair::new(world, ep_a, ep_b, one_way)` പ്രൊപ്പഗേഷൻ ഡിലേയുള്ള ഒരു കൺട്രോൾ ചാനൽ ജോഡി സൃഷ്ടിക്കുന്നു; ഇത് `ControlChannel`-ഉം `PunchSignal`-ഉം ഇരുവഴികളിലും നടപ്പിലാക്കുന്നു.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` ഏതെങ്കിലും ലിങ്കിൽ 4 ബൈറ്റ് `ChannelData` ഹെഡർ ചേർത്ത് ചാനൽ അനുസരിച്ച് റിലേ ട്രാഫിക് മൾട്ടിപ്ലെക്സ് ചെയ്യുന്നു; `RelayQueue::push_drop_oldest`-ഉം `PushOutcome`-ഉം ബൗണ്ടഡ് ക്യൂവും ഡ്രോപ്പ് സ്ട്രാറ്റജിയും നൽകുന്നു; `ChannelDataHdr` ഹെഡർ എൻകോഡിംഗ്/ഡീകോഡിംഗ് നിർവ്വഹിക്കുന്നു.

### പാക്കറ്റ് ക്യാപ്ചറും ട്രേസും

`PcapWriter` libpcap ഫോർമാറ്റിൽ എഴുതാൻ കഴിയുന്നതിനാൽ Wireshark ഉപയോഗിച്ച് പരിശോധിക്കാൻ എളുപ്പമാണ്; `SimPacketTrace` അയച്ച ഓരോ പാക്കറ്റിന്റെയും നോഡ്, പാക്കറ്റ് തരം, സീക്വൻസ് നമ്പർ, ദൈർഘ്യം എന്നിവ രേഖപ്പെടുത്തി ഓവർഹെഡും FEC അനുപാതവും അസേർട്ട് ചെയ്യാൻ സഹായിക്കുന്നു.

### സംബന്ധിച്ച ക്രേറ്റുകൾ

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：പരീക്ഷണവിധേയമായ sans-I/O സെഷൻ.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：ലിങ്ക്-ബഫർ അബ്‌സ്ട്രാക്ഷൻ.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT ടൈപ്പ് നിർവചനങ്ങൾ.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：സിമുലേറ്റഡ് ഹോസ്റ്റിൽ പഞ്ചിങ് സ്ട്രാറ്റജി പ്രവർത്തിപ്പിക്കൽ.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：യഥാർഥ റൺടൈമിൽ അതേ സെഷന്റെ ഇംപ്ലിമെന്റേഷൻ.
