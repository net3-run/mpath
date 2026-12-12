# નિશ્ચિત નેટવર્ક અને NAT એમ્યુલેટર

`mpath-sim` બહુ-માર્ગી પ્રોટોકોલને સંપૂર્ણપણે મેમરીમાં ચલાવે છે: વર્ચ્યુઅલ ઘડિયાળ અસતત ઘટનાઓને આગળ ધપાવે છે, 9-સ્ટેટ NAT ગેટવે મેપિંગ અને ફિલ્ટરિંગ નક્કી કરે છે, અને કનેક્શનો કૉન્ફિગરેશન પ્રમાણે વિલંબ, પેકેટ-લોસ અને ગતિ-સીમા લાગુ કરે છે; એક જ કોડ મિલિસેકન્ડમાં મિનિટ-માનના WAN પરિદૃશ્યો ચલાવી શકે અને પરિણામો પુનરાવર્તનીય રહે છે.

આ વાસ્તવિક નેટવર્ક કાર્ડ સાથે બંધાયેલું નથી અને એસિંક્રોનસ રનટાઇમ પર નિર્ભર પણ નથી. `SimWorld` દ્વારા નોડ, સોકેટ, કનેક્શન અને પંચિંગ હોસ્ટ ઉપલબ્ધ કરાવે છે, જેથી યુનિટ ટેસ્ટ અને રિગ્રેશન કેસ તેને સીધાં ચલાવી શકે.

## ઉપયોગ અને ઇન્ટરફેસ

```rust
//! નિશ્ચિત વર્ચ્યુઅલ નેટવર્કમાં હેન્ડશેક પૂર્ણ કરી એક ફ્લો ટ્રાન્સમિટ કરવાનું દર્શાવે છે.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // સ્થિર સીડ પેકેટ-લોસ, જિટર અને ક્રમ-કાળને સંપૂર્ણપણે પુનરાવર્તનીય બનાવે છે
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

  // વર્ચ્યુઅલ સોકેટ બાઇન્ડ કરો અને સર્વરનો પબ્લિક સરનામો મેળવો
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // દરેક વખતે વર્ચ્યુઅલ સમય 2 ms આગળ ધપાવો, જ્યાં સુધી બંને બાજુઓની હેન્ડશેક પૂર્ણ ન થાય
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

  // એક ફ્લો મોકલો અને સામેના છેડે તે વાંચો, અંતે FIN સાથે સમાપ્ત કરો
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
  println!("વર્ચ્યુઅલ સમય {:?} પર {} બાઇટ પ્રાપ્ત", world.elapsed(), got.len());
  Ok(())
}
```

સંપૂર્ણ કોડ માટે [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) જુઓ.

### `SimWorld`

`SimWorld::new(seed)` એ ક્લોન કરી શકાય તેવું વર્લ્ડ હેન્ડલ બનાવે છે; સમાન સીડ અને ઓપરેશન-ક્રમ સમાન પરિણામ આપે છે.

- `add_node` / `add_node_with_nat`: નોડ અને તેનું NAT વર્તન ઉમેરે છે, નોડ ID પરત કરે છે.
- `bind_socket` / `bind_socket_with_mtu`: નોડ પર વર્ચ્યુઅલ UDP અથવા TCP સોકેટ બાઇન્ડ કરે છે.
- `node_pub_addr`: NAT મેપિંગ પછીનું નોડનું પબ્લિક સરનામો પ્રાપ્ત કરે છે.
- `set_node_profile` / `set_socket_profile`: કનેક્શનના પ્રોફાઇલ પરિમાણો બદલે છે.
- `set_blackout` / `set_socket_blackout`: કનેક્શન-વિચ્છેદનનું અનુકરણ કરે છે.
- `rebind_nat`: નોડનું પબ્લિક IP બદલે છે, જે રોમિંગ પરિદૃશ્યોને કવર કરે છે.
- `node_stat`: સંચિત ટ્રાન્સમિટ/રિસીવ, પેકેટ-લોસ અને ECN ગણતરીઓ વાંચે છે.
- `now` / `elapsed` / `advance_by` / `step`: વર્ચ્યુઅલ સમય આગળ ધપાવે છે.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: પેકેટ કેપ્ચર અને દરેક પેકેટના હેડર-ટ્રેસ.

### `LinkProfile`

એકવાહી કનેક્શનના ભૌતિક અને ઓપરેટર-સંબંધિત લક્ષણો વર્ણવે છે; ડિફૉલ્ટ મૂલ્ય એટલે 20 ms ની ક્લીન કનેક્શન:

- `prop_delay`, `jitter`: પ્રસારણ વિલંબ અને સમાન જિટર.
- `bw_bps`, `queue_byte_cap`: DropTail બૉટલનેક બેન્ડવિડ્થ અને ક્યૂ મહત્તમ ક્ષમતા.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: એક-ગતિ અથવા બે-ગતિ ટોકન બકેટ; પેકેટ ડ્રોપ અથવા ECN માર્ક કરી શકાય.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: સ્વતંત્ર પેકેટ-લોસ અને Gilbert-Elliott બર્સ્ટ પેકેટ-લોસ.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: રીઓર્ડરિંગ અને હેવી-ટેઇલ વિલંબ-શિખર.
- `ack_compress_span`: નાના ACKને સંકલિત કરે છે.
- `blackout`, `block_udp`, `mtu`: કનેક્શન-વિચ્છેદન, માત્ર UDP અવરોધ, પાથ MTU બ્લેક-હોલ.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel એક્ટિવ ક્યૂ મેનેજમેન્ટ.
- `tcp_rto`: વિશ્વસનીય TCP ટ્રાન્સપોર્ટમાં સેગમેન્ટ ગુમ થયા પછીનું પુનઃપ્રસારણ-પ્રતિકારણ.

`SimLinkStat` દરેક દિશામાં ટ્રાન્સમિટ/રિસીવ બાઇટ/પેકેટ-ગણતરી, તેમજ રેન્ડમ, ક્યૂ, ટોકન બકેટ, NAT, MTU, CoDel, બ્લેક-હોલ જેવા પેકેટ-લોસ કારણો, ECN માર્ક અને TCP પુનઃપ્રસારણ-ગણતરીનો સારંશ આપે છે.

### `SimNat`

`SimNat` એ `NatType` અનુસાર રૂટ થતું વાસ્તવિક-સ્ટેટ ગેટવે છે: કોનિક NAT માટે એન્ડપોઇન્ટ-અસંબંધિત મેપિંગ જાળવે છે, સિમેટ્રિક NAT માટે ડેસ્ટિનેશન ટુપલ પ્રમાણે પોર્ટ ફાળવે છે, અને અનુક્રમે એન્ડપોઇન્ટ-અસંબંધિત, એડ્રેસ-સંબંધિત, પોર્ટ-સંબંધિત ઇનકમિંગ ફિલ્ટરિંગ અમલમાં મૂકે છે. `with_port_range` મેપિંગ પોર્ટ-સ્પેસને સાંકડો અથવા વિસ્તૃત કરી શકે છે, જેથી કઠોર સિમેટ્રિક પરિદૃશ્યો બનાવવામાં આવે.

### સેશન ચલાવવું

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: સેશન-જોડીના ટ્રાન્સમિટ/રિસીવ અને ટાઇમરને આગળ ધપાવે છે.
- `drive_flow_li(world, flow_li, step)`: એક જ બૉટલનેક નોડ શેર કરતાં અનેક `SimFlow` સમકાળે આગળ ધપાવે છે.
- `run_pair(world, future_a, future_b, max_sim_dur)`: વર્ચ્યુઅલ સમયમાં બે futureને સમકાળે પોલ કરે છે; પંચિંગ જેવી એસિંક્રોનસ પ્રક્રિયાઓ માટે યોગ્ય છે.

### પંચિંગ અને રિલે

`world.host(node_id)` `SimPunchHost` પરત કરે છે, જે `mpath_punch::PunchHost` અમલમાં મૂકે છે અને વાસ્તવિક પંચિંગ વ્યૂહરચનાઓને અનુકરણ-નોડ પર ચલાવવા દે છે. `SimControlPair::new(world, ep_a, ep_b, one_way)` પ્રસારણ-વિલંબવાળી નિયંત્રણ-ચેનલની જોડી બનાવે છે અને એકસાથે `ControlChannel` તથા `PunchSignal` અમલમાં મૂકે છે.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` કોઈપણ કનેક્શનમાં 4 બાઇટનું `ChannelData` હેડર ઉમેરે છે અને ચેનલ પ્રમાણે રિલે ટ્રાફિકને મલ્ટિપ્લેક્સ કરે છે; `RelayQueue::push_drop_oldest` અને `PushOutcome` મર્યાદિત ક્યૂ તથા ડ્રોપ વ્યૂહરચના પૂરી પાડે છે, `ChannelDataHdr` હેડરના એન્કોડિંગ/ડિકોડિંગનું સંચાલન કરે છે.

### પેકેટ કેપ્ચર અને ટ્રેસ

`PcapWriter` libpcap ફોર્મેટમાં લખી શકે છે, જેથી Wireshark વડે તપાસવું સહેલું બને; `SimPacketTrace` દરેક મોકલાયેલા પેકેટનો નોડ, પેકેટ-પ્રકાર, સીક્વન્સ-નંબર અને લંબાઈ રેકોર્ડ કરે છે, જે ઓવરહેડ અને FEC પ્રમાણની પુષ્ટિ માટે વપરાય છે.

### સંબંધિત crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：પરીક્ષણ હેઠળનું sans-I/O સત્ર.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：લિંક અને બફર એબ્સ્ટ્રેક્શન.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT પ્રકાર વ્યાખ્યાઓ.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：સિમ્યુલેટેડ હોસ્ટ પર પંચિંગ વ્યૂહરચના ચલાવવી.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：વાસ્તવિક રનટાઇમ પર તે જ સત્રનું અમલીકરણ.
