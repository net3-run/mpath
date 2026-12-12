# Insamhlóir Líonra Cinntitheach agus NAT

`mpath-sim` cuireann prótacail ilbhealaigh ag rith i gcuimhne amháin: clog fíorúil a thionóil eachtraí ar leith, geata NAT 9-staid a chinneann naisc agus scagadh, agus naisc a chuireann moill, caillteanas pacáistí agus srian luas i bhfeidhm de réir an tsocraithe. Is féidir cás WAN a mhaireann nóiméid a rith laistigh de mhilleasoicindí leis an gcód céanna, agus tá na torthaí inathdhéanta.

Ní bhaineann sé le cártaí líonra fíor ná ní bhraitheann sé ar rithim asionasach. Trí `SimWorld` cuireann sé nóid, socéid, naisc agus óstáin tolláin ar fáil chun iad a thiomáint go díreach i dtástálacha aonaid agus i gcásanna athbhreithnithe.

## Úsáid agus Comhéadain

```rust
//! Léiríonn sé seo láimhseáil a chríochnú agus sruth a sheoladh i líonra fíorúil cinntitheach.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Síolta seasta a dhéanann caillteanas pacáistí, crith agus ord ama inathdhéanta go hiomlán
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

  // Naisc socéad fíor
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Cuir 2 ms den am fíorúil chun cinn gach uair, go dtí go mbeidh crannlámh an dá thaobh críochnaithe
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

  // Seol sruth agus léigh ag an bpiara é; críochnaigh le FIN sa deireadh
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
  println!("Am fíorúil {:?} fuarthas {} beart", world.elapsed(), got.len());
  Ok(())
}
```

Tá an cód iomlán le fáil in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

Cruthaíonn `SimWorld::new(seed)` hanla domhain in-chlónáilte; tugann an síol céanna agus an seicheamh oibríochtaí céanna an toradh céanna.

- `add_node` / `add_node_with_nat`: Cuir nóid agus iompar NAT leis; filleann sé ID an nóid.
- `bind_socket` / `bind_socket_with_mtu`: Ceangail socóg fhíorúil UDP nó TCP ar nód.
- `node_pub_addr`: Faigh seoladh poiblí an nóid tar éis mapála NAT.
- `set_node_profile` / `set_socket_profile`: Ionadaigh paraiméadair an naisc.
- `set_blackout` / `set_socket_blackout`: Simúlálann briseadh an naisc.
- `rebind_nat`: Ligfidh sé don nód IP poiblí a athrú, chun cásanna fánaíochta a chlúdach.
- `node_stat`: Léann sé comhairí carnacha seolta agus glactha, caillteanais phacáistí agus ECN.
- `now` / `elapsed` / `advance_by` / `step`: Cuireann sé an t-am fíorúil chun cinn.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: Gabháil pacáistí agus rian ceanntásca de réir pacáiste.

### `LinkProfile`

Cur síos ar shaintréithe fisiceacha agus oibritheora naisc aontreoch, agus is é an luach réamhshocraithe nasc glan 20 ms:

- `prop_delay`, `jitter`: Moill phropagáide agus crith aonfhoirmeach.
- `bw_bps`, `queue_byte_cap`: Bandaleithead buailte DropTail agus uasteorainn scuaine.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: Buicéad comharthaí aonráta nó déráta, a fhéadfaidh pacáistí a chaitheamh amach nó ECN a mharcáil.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: Caillteanas pacáistí neamhspleách agus caillteanas pacáistí pléisceach Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: Asordú agus buaicphointí moille earrthroma.
- `ack_compress_span`: Comhcheanglaíonn sé ACKanna beaga.
- `blackout`, `block_udp`, `mtu`: Briseadh naisc, blocáil UDP amháin, agus poll dubh MTU an bhealaigh.
- `codel_target`, `codel_interval`, `codel_ecn`: Bainistíocht ghníomhach scuaine CoDel.
- `tcp_rto`: Fanacht athsheolta tar éis deighleog a chailleadh ar iompróir iontaofa TCP.

`SimLinkStat` achoimríonn líon na mbeart agus na bpacáistí a seoladh agus a glacadh i ngach treo, chomh maith le cúiseanna caillteanais pacáistí amhail randamacht, scuaine, buicéad comharthaí, NAT, MTU, CoDel agus poll dubh, mar aon le marcálacha ECN agus comhairí athsheolta TCP.

### `SimNat`

Is geata staideach é `SimNat` a ndéantar é a ródú de réir `NatType`: coinníonn sé mapálacha neamhspleácha ar chríochphointe do NAT cón, roinneann sé portanna de réir theistil chinn scríbe do NAT siméadrach, agus cuireann sé scagadh isteach neamhspleách ar chríochphointe, ag brath ar sheoladh agus ag brath ar phort i bhfeidhm faoi seach. Féadann `with_port_range` spás port mapála a chúngú nó a leathnú, chun cásanna siméadracha crua a chruthú.

### Tiomáint seisiúin

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: Cuireann sé seoladh/glacadh agus lasc-amadóirí péire seisiún chun cinn.
- `drive_flow_li(world, flow_li, step)`: Cuireann sé roinnt `SimFlow` chun cinn ag an am céanna, agus iad ag roinnt an nóid bhuailte chéanna.
- `run_pair(world, future_a, future_b, max_sim_dur)`: Vótaíonn sé go comhuaineach ar dhá future ar an am fíorúil, oiriúnach do phróisis neamhshioncronacha ar nós polladh.

### Polladh agus sealaí

Filleann `world.host(node_id)` `SimPunchHost`, a chuireann `mpath_punch::PunchHost` i bhfeidhm, rud a ligeann do straitéisí fíorpolladh rith ar nóid shamhlaithe. Gineann `SimControlPair::new(world, ep_a, ep_b, one_way)` péire cainéal rialaithe le moill phropagáide, agus cuireann sé `ControlChannel` agus `PunchSignal` araon i bhfeidhm.

Cuireann `RelayLink::new(inner, relay_addr, peer_addr, channel)` ceanntásc 4 bheart `ChannelData` le haon nasc, agus ilphléacsálann sé trácht sealaí de réir cainéil; soláthraíonn `RelayQueue::push_drop_oldest` agus `PushOutcome` scuaine theoranta agus beartas caithimh amach, agus láimhseálann `ChannelDataHdr` ionchódú agus díchódú na gceanntásc.

### Gabháil pacáistí agus rianú

Is féidir le `PcapWriter` formáid libpcap a scríobh, rud atá áisiúil le haghaidh seiceáil le Wireshark; taifeadann `SimPacketTrace` nód, cineál pacáiste, uimhir sheichimh agus fad gach pacáiste a seoladh, chun forchostas agus cóimheas FEC a dhearbhú.

### Crateanna gaolmhara

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：Seiseán sans-I/O atá faoi thástáil.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：Abstrachtaí naisc agus buafaireachta.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：Sainmhínithe cineál NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Straitéis buailte á rith ar óstán insamhlaithe.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Cur i bhfeidhm an tséise céanna ar réamhaisnéis fíor.
