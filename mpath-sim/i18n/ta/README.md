# நிர்ணய நெட்வொர்க் மற்றும் NAT உருவகப்படுத்தி

`mpath-sim` பல்குழாய் நெறிமுறைகளை முழுமையாக நினைவகத்திலேயே இயக்குகிறது: மெய்யியல் கடிகாரம் தனித்தனி நிகழ்வுகளை முன்னேற்றுகிறது, 9 நிலை NAT கேட்வே மாப்பையும் வடிகட்டலையும் தீர்மானிக்கிறது, இணைப்புகள் அமைப்பின்படி தாமதம், பொட்டல் இழப்பு மற்றும் வேகக் கட்டுப்பாட்டை விதிக்கின்றன; அதே குறியீடு மில்லிவினாடிகளில் நிமிட அளவிலான WAN காட்சிகளை இயக்கி மறுஉருவாக்கக்கூடிய முடிவுகளைத் தரும்.

இது உண்மையான நெட்வொர்க் அட்டைகளுடன் இணைக்கவோ அசமமான இயக்க நேரத்தைச் சார்ந்திருக்கவோ இல்லை; `SimWorld` மூலம் நோடு, socket, இணைப்பு மற்றும் பஞ்சிங் ஹோஸ்ட் ஆகியவற்றை வெளிப்படுத்தி, அலகுச் சோதனைகள் மற்றும் மீள்சோதனை வழக்குகள் நேரடியாக இயக்க அனுமதிக்கிறது.

## பயன்பாடு மற்றும் இடைமுகங்கள்

```rust
//! நிர்ணய மெய்யியல் நெட்வொர்க்கில் கைகுலுக்கலை நிறைவு செய்து ஒரு ஓட்டத்தைப் பரிமாறுவதைக் காட்டுகிறது.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // நிலையான விதை பொட்டல் இழப்பு, அதிர்வு மற்றும் நேரவரிசை ஆகியவற்றை முழுமையாக மறுஉருவாக்கக்கூடியதாக்குகிறது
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

  // மெய்யியல் socket-ஐ இணைத்து, சேவையாளரின் பொது முகவரியைப் பெறுகிறது
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // இருபுறமும் கைகுலுக்கல் நிறைவடையும் வரை ஒவ்வொரு முறையும் 2 ms மெய்யியல் நேரத்தை முன்னேற்றுகிறது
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

  // ஒரு ஓட்டத்தை அனுப்பி எதிர்ப்புறத்தில் வாசித்து, இறுதியில் FIN-உடன் முடிக்கிறது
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
  println!("மெய்யியல் நேரம் {:?} இல் {} பைட்டுகள் பெறப்பட்டன", world.elapsed(), got.len());
  Ok(())
}
```

முழுமையான குறியீடு [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) இல் காணலாம்.

### `SimWorld`

`SimWorld::new(seed)` பிரதிகளாக்கக்கூடிய உலகக் கையேட்டை உருவாக்குகிறது; ஒரே விதை மற்றும் செயல்முறை வரிசை ஒரே முடிவைத் தரும்.

- `add_node` / `add_node_with_nat`: நோடு மற்றும் NAT நடத்தைகளைச் சேர்த்து, நோடு ID-ஐத் திருப்பித் தருகிறது.
- `bind_socket` / `bind_socket_with_mtu`: நோட்டில் மெய்யியல் UDP அல்லது TCP socket-ஐ இணைக்கிறது.
- `node_pub_addr`: NAT மாப்பு வழியாக நோட்டின் பொது முகவரியைப் பெறுகிறது.
- `set_node_profile` / `set_socket_profile`: இணைப்பு அளவுருக்களை மாற்றுகிறது.
- `set_blackout` / `set_socket_blackout`: இணைப்புத் துண்டிப்பை உருவகப்படுத்துகிறது.
- `rebind_nat`: நோட்டின் பொது IP-ஐ மாற்றி, நகர்வு காட்சிகளை உள்ளடக்கிறது.
- `node_stat`: குவிக்கப்பட்ட அனுப்பல்-பெறல், பொட்டல் இழப்பு மற்றும் ECN எண்ணிக்கைகளைப் படிக்கிறது.
- `now` / `elapsed` / `advance_by` / `step`: மெய்யியல் நேரத்தை முன்னேற்றுகிறது.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: பொட்டல் பிடித்தல் மற்றும் ஒவ்வொரு பொட்டலின் தலைப்புப் பாதைப் பதிவு.

### `LinkProfile`

ஒருதிசை இணைப்பின் இயற்பியல் மற்றும் சேவையாளர் பண்புகளை விவரிக்கிறது; இயல்புநிலை மதிப்பு 20 ms தூய இணைப்பு:

- `prop_delay`, `jitter`: பரவல் தாமதம் மற்றும் சீரான அதிர்வு.
- `bw_bps`, `queue_byte_cap`: DropTail இடைஞ்சல் வேகம் மற்றும் வரிசைக் கொள்ளளவு.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: ஒற்றை- அல்லது இரு-வேக டோக்கன் பக்கி; பொட்டல்களைக் கைவிடலாம் அல்லது ECN குறியிடலாம்.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: சுயாதீனப் பொட்டல் இழப்பு மற்றும் Gilbert-Elliott தொடர்ச்சியானப் பொட்டல் இழப்பு.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: தவறான வரிசை மற்றும் கனமான வால் தாமதக் கூர்முனைகள்.
- `ack_compress_span`: சிறிய ACK-களை ஒருங்கிணைத்தல்.
- `blackout`, `block_udp`, `mtu`: இணைப்புத் துண்டிப்பு, UDP மட்டுமே தடுத்தல், பாதை MTU கருமண்பிறை.
- `codel_target`, `codel_interval`, `codel_ecn`: CoDel செயலில் உள்ள வரிசை மேலாண்மை.
- `tcp_rto`: நம்பகமான TCP தகவல்மூலம் பொட்டல் இழந்த பிறகு மறுஅனுப்பலுக்கான காத்திருப்பு.

`SimLinkStat` ஒவ்வொரு திசையிலும் அனுப்ப/பெறப்பட்ட பைட்டுகள்/பொட்டல் எண்ணிக்கைகளை, மேலும் சீரற்ற, வரிசை, டோக்கன் பக்கி, NAT, MTU, CoDel, கருமண்பிறை போன்ற பொட்டல் இழப்புக் காரணங்களை, ECN குறிப்புகளை மற்றும் TCP மறுஅனுப்பல் எண்ணிக்கைகளை ஒருங்கிணைக்கிறது.

### `SimNat`

`SimNat` என்பது `NatType` படி வழிநடக்கும் உண்மையான நிலை கேட்வே: கோணி NAT-க்கு முனை-சார்ந்தது அல்லாத மாப்புகளைப் பராமரிக்கிறது; சமச்சீர் NAT-க்கு இலக்கு-மூலத் தொகுதியின் அடிப்படையில் துறைகளை ஒதுக்குகிறது; முனை-சார்ந்தது அல்லாத, முகவரி-சார்ந்த, துறை-சார்ந்த உள்வரும் வடிகட்டல்களை முறையே செயல்படுத்துகிறது. `with_port_range` மூலம் மாப்புத் துறை வரம்பைக் குறைக்கவோ விரிவுபடுத்தவோ பயன்படுத்தி, தளராத சமச்சீர் காட்சிகளை உருவாக்கலாம்.

### அமர்வுகளை இயக்குதல்

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: ஒரு ஜோடி அமர்வுகளின் அனுப்பல்-பெறல் மற்றும் நேரவைகளை முன்னேற்றுகிறது.
- `drive_flow_li(world, flow_li, step)`: ஒரே இடைஞ்சல் நோட்டைப் பகிர்ந்துகொள்ளும் பல `SimFlow` குழுக்களை ஒரே நேரத்தில் முன்னேற்றுகிறது.
- `run_pair(world, future_a, future_b, max_sim_dur)`: மெய்யியல் நேரத்தில் இரண்டு future-களை ஒரே நேரத்தில் கண்காணிக்கிறது; பஞ்சிங் போன்ற அசமான செயல்முறைகளுக்கு ஏற்றது.

### பஞ்சிங் மற்றும் மீள்வழி

`world.host(node_id)` `SimPunchHost`-ஐத் திருப்பித் தருகிறது; இது `mpath_punch::PunchHost`-ஐ செயல்படுத்தி, உண்மையான பஞ்சிங் உத்திகளை உருவகப்படுத்தப்பட்ட நோடுகளில் இயக்க அனுமதிக்கிறது. `SimControlPair::new(world, ep_a, ep_b, one_way)` பரவல் தாமதமுள்ள ஒரு ஜோடி கட்டுப்பாட்டுச் சேனல்களை உருவாக்குகிறது; அதேபோல் `ControlChannel` மற்றும் `PunchSignal` ஆகியவற்றையும் செயல்படுத்துகிறது.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` எந்த இணைப்பிலும் 4 பைட்டு `ChannelData` தலைப்பைச் சேர்த்து, சேனல் அடிப்படையில் மீள்வழி போக்குவரத்தைப் பகிர்கிறது; `RelayQueue::push_drop_oldest` மற்றும் `PushOutcome` வரம்புள்ள வரிசை மற்றும் கைவிடல் உத்திகளை வழங்குகின்றன; `ChannelDataHdr` தலைப்பு குறியாக்க-விலக்குருவாக்கத்தைக் கையாளுகிறது.

### பொட்டல் பிடித்தல் மற்றும் பாதைப் பதிவு

`PcapWriter` libpcap வடிவத்தில் எழுத முடியும்; Wireshark மூலம் ஆய்வு செய்ய எளிதானது; `SimPacketTrace` அனுப்பப்பட்ட ஒவ்வொரு செய்தியின் நோடு, பொட்டல் வகை, எண் மற்றும் நீளம் ஆகியவற்றைப் பதிவு செய்து, உறுதிப்பாட்டுச் செலவு மற்றும் FEC விகிதத்தைச் சரிபார்க்க உதவுகிறது.

### தொடர்புடைய crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：சோதனைக்கு உட்படும் sans-I/O அமர்வு.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：இணைப்பு மற்றும் பஃபர் அமூர்த்தங்கள்.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT வகை வரையறைகள்.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：உருவக ஹோஸ்டில் துளைப்பு தந்திரத்தை இயக்குதல்.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：அதே அமர்வின் உண்மையான இயக்கநேர செயலாக்கம்.
