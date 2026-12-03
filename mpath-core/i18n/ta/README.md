# பல்வழி நம்பகமான பரிமாற்ற சார்பியல்

`MpSession` என்பது I/O இல்லாத பல்வழி நம்பகமான பரிமாற்ற நிலை இயந்திரம்: அழைப்பாளர் பெறப்பட்ட டேட்டாகிராம்களையும் `Instant`-ஐயும் உள்ளிட்டு, அனுப்பத் தயார் டேட்டாகிராம்களை எடுக்கிறார். கைசேர்க்கை, பாதைவாரி தனிப்பட்ட பெட்டி எண் இடம், பாதைகளுக்கு கடந்த தேர்வு மறுஅனுப்பு, ஓட்ட அமைப்பும் நெரிசல் கட்டுப்பாடும் — இவை அனைத்தும் நிலை இயந்திரத்திற்குள் நிறைவடைகின்றன.

ஒரே அமர்வில் ஓட்டம் வாரியாக `Control` / `Highspeed` / `Smooth` அனுப்பு தடங்களைத் தேர்ந்தெடுக்கலாம்; ஒவ்வொரு பாதையும் உயர் வேகமும் மென்மையானதுமான நெரிசல் கட்டுப்பாட்டுத் தடங்களை இரண்டையும் பராமரிக்கிறது; பாதைகளைச் சேர்த்தல், விடுவிப்பு, இடப்பெயர்ச்சி இல்லாமல் எடுத்தல், மீட்டொட்பு — இவை பல நெட்வொர்க் அட்டங்கள், ஆர்க்கும்பிங், தவறு மாற்றம் ஆகியவற்றிற்குப் பயன்படுகின்றன.

மைய அமைப்பு இயங்குநேரத்தை நம்பவில்லை. வயர் வடிவம் [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-ஐ மறுபயன்படுத்துகிறது; நெரிசல் அளவிடம் [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc)-ஐ மறுபயன்படுத்துகிறது; இயங்குநேர இயக்கிக்கு [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) மற்றும் [hio](https://atomgit.com/net3/hio) ஆகியவற்றைக் காண்க.

## செயல்திறன்

${ ./bench/overview.md }

## பயன்பாடு மற்றும் இடைமுகம்

```rust
//! மெமரி மீள்வருமுறை வரிசையில் இயங்குநேரம் இல்லாத இரு `MpSession` எதிர்ப்பக்கங்களை உருவாக்கி, தரவைப் பரிமாறுகிறது.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // இந்த முறையின் அனுப்பத் தயார் டேட்டாகிராம்களை எடுத்து, பெட்டி பெட்டியாக எதிர்ப்பக்கத்திற்குப் பரிமாற்றம் செய்க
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

  // சேவைப் பக்கம் இயல்பு துறையை முன்னிருக்கை செய்கிறது; வாடிகைப் பக்கம் சேவைப் பக்கத்தின் பாதையைத் தன்னிச்சையாகச் சேர்க்கிறது
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // இருபுறமும் கைசேர்க்கை; இருபக்கமும் `Active` நிலைக்கு வரும் வரை
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // உயர் வேக வரிசைப்படுத்தப்பட்ட ஓட்டத்தைத் திறந்து, எழுதி முடிக்கிறது
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // எதிர்ப்பக்கத்தின் மீளமைப்பினை இயக்கி, முழுமையான துண்டுகளை எடுக்கிறது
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

`new(role, cfg, local_port_li, now)` அமர்வை உருவாக்குகிறது; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` மூலம் இணைப்பு நிலையை விசையூரலாம்.

தரவு அகரம் `on_datagram(path_id, &[u8], now)` மற்றும் பதிப்பு இல்லாத `on_datagram_bytes(path_id, Bytes, now)`; திரும்பு மதிப்பு செலவு செய்யப்பட்ட பைட்டு எண்ணிக்கை. தரவு வெளியேற்றம் `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`; அல்லது `TxSink`-ன் `poll_transmit_into` மூலம் அழைப்பாளர் அமிக்கைத் தொகுப்பில் இடப்பெயர்ச்சி இல்லாமல் எழுதுகிறது. `next_timer(now)` அடுத்த இயக்கத் தருணத்தைத் தருகிறது.

ஓட்ட இடைமுகம்: `open_stream(class, ordered)` ஓட்டத்தை உருவாக்குகிறது, `queue_send` / `queue_send_or_return` எழுதுகிறது, `finish_stream` அனுப்பலை முடிக்கிறது, `poll_chunk` மூலம் `Chunk { stream, data, fin }`-ஐ எடுக்கிறது, `set_stream_class` செயலில் உள்ள ஓட்டத்தில் இடப்பெயர்ச்சி இல்லாமல் தடத்தை மாற்றுகிறது.

அமர்வு நிலையின் நம்பகமற்ற டேட்டாகிராம்களை `max_datagram_payload`, `queue_datagram` மற்றும் `poll_datagram` கையால்கின்றன.

### பாதை மேலாண்மை

`add_path` / `add_path_with_caps` / `add_path_with_meta` பாதையைச் சேர்த்து பாதை எண்ணைத் தருகிறது. `add_path_with_meta` முகவரி குடும்பத்தின் அடிப்படையில் தொடக்க MTU-வைமும் தேடல் எல்லையையும் தேர்ந்தெடுக்கிறது: IPv4 1340 பைட்டு முதல், எல்லை 1472; IPv6 1200 பைட்டு முதல், எல்லை 1452; பெரிய உருக்குறிப்பு 8972 வரை. `MAY_FRAGMENT` இருந்தால் மேல் நோக்கித் தேடலை விடுகிறது; பகுப்படுத்தாமை ஆதரிக்கப்படும்போது `on_path_emsgsize` பூஜ்ஜிய RTT-ல் மேல் எல்லைகளைச் சுருக்கி, பின்னர் மேடை மற்றும் முன்கூடாய் நிறுத்தும் அளவுகளில் மேல் தேடுகிறது. சிறிய பெட்டிகள் இயல்பாகவும் பெரிய பெட்டிகள் தொடர்ச்சியாக இழக்கப்படுவதும் கண்டறியப்படின் கரும்பள்ளம் எனத் தீர்மானித்து, 1200-க்குக் குறைக்க, பின் 3, 8, 15, 30 வினாடி தள்ளுபடி இடைவெளிகளில் மீண்டும் தேடுகிறது.

- `add_path_at` புதிய இணைப்பால் விடுவிக்கப்பட்ட இடத்தை இடப்பெயர்ச்சி இல்லாமல் எடுத்துக்கொள்ளும்; நெறி பெட்டி எண் நிலையைப் பாதுகாக்கிறது.
- `retire_path` / `retire_stale_path` குறிப்பிட்ட அல்லது நீண்ட நேரம் பதிலளிக்காத பாதையை விடுவிக்கும்; `free_path_slot_cnt` மீட்கக்கூடிய இடங்களை விசையூரும்.
- `rebind_path` முகவரி மாற்றத்திற்குப் பின் எதிர்ப்பக்கத்தை மீட்டொட்டுகிறது; `find_rebind_path` மீட்டொட்டக்கூடிய பாதையைத் தேடுகிறது.
- `on_path_lost` பாதை இழப்பைக் குறிக்கிறது; `drain_path` பாதையில் உள்ள பெட்டிகளை அனைத்தும் அகற்றிய பின் மூடுகிறது.
- `register_peer_addr` / `is_known_peer` ஏற்கத்தக்க எதிர்ப்பக்க முகவரிகளைப் பராமரிக்கிறது; `observed_addr` / `announce_observed_addr` NAT அவதானிக்கப்பட்ட முகவரிகளைக் கையால்கிறது.

### ஓட்டம், நெரிசல் மற்றும் டேட்டாகிராம்

`StreamClass` என்பது `Control` (சீட்டல் மற்றும் வகைப்பாடு), `Highspeed` (முன்பக்கக் கூட்டு), `Smooth` (பின்பக்கம் மற்றும் குறைந்த தாமதம்) எனப் பிரிக்கிறது; அமைப்பு வரிசை `Control > Highspeed > Smooth`; `Smooth` பசி தடுப்பு குறைபட்சத்தைப் பாதுகாக்கிறது. `set_congestion_mode(mode, now)` அனைத்து நம்பகமற்ற பாதைகளிலும் `mpath-cc` முறைகளை மாற்றுகிறது.

`PathState` என்பது `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` இன்னும் பரிமாற்ற ஓட்டத்தைச் சுமக்க முடியுமோ எனத் தீர்மானிக்கிறது. `CloseReason` இயல்பு மூடல், காலப்பூர்தி, நெருக்கடி, சார்பியல் பிழை, நிராகரிப்பு, பதிப்பு பொருந்தாமை, அமர்வு பொருந்தாமை ஆகியவற்றை வேறுபடுத்துகிறது.

### அவதானிப்பு

`stats()` `SessionStats`-ஐத் தருகிறது; இதில் நிலை, அமர்வு எண், பாதை எண்ணிக்கை, செயலில் உள்ள பாதை எண்ணிக்கை, சாளரம் மற்றும் பாதையில் உள்ள பைட்டுகள், வழங்கல் வேகமும் தாபிடு வேகமும், குறைபட்ச `srtt`, அதிகபட்ச வரிசை தாமதம், மோசமான பெட்டி இழப்பு விகிதம், மறுஅனுப்பு பெட்டி எண்ணிக்கை, சேகரிப்பு அமிக்கை மற்றும் அனுப்பு வரிசை ஆகியவை அடங்கும்.

`path_stat_into(&mut Vec<PathStat>)` பாதைவாரி விபரப் படங்களை நிரப்புகிறது; புலங்கள் `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` தனிபுல விசையை வழங்குகின்றன.

### வயர் வடிவமும் FEC

`wire` தொகுப்பு 11 பைட்டு நெட்வொர்க் தலை, சேர்த்துக்கொள்ளக்கூடிய படைகள், `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` மற்றும் `PacketKind` ஆகிய வகைகளை எகுச்சு செய்கிறது; அமர்விலிருந்து தனித்துவமாகத் தரவுப் பெட்டிகளை உருவாக்கவோ சோதிக்கவோ பயன்படுத்தலாம்.

`fec` தொகுப்பு `FecEncoder`, `FecDecoder` மற்றும் `FecParityFrame`-ஐ எகுச்சு செய்கிறது; அமர்விற்கு வெளியே தொகுதி முன்னோக்கு பிழை சரிசெய்தலை வழங்குகிறது. `MpConfig`-ன் `fec_group_len` மற்றும் `fec_parity_cnt` அமர்வு உள் முன்னிருக்கை விகிதத்தைக் கட்டுப்படுத்துகின்றன.

### அமைப்பு

| புலம்                              | முன்னிருக்கை மதிப்பு | பொருள்                                       |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472          | தொடக்கமும் மேல் எல்லை MTU                    |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB       | அமர்வு சாளரம்                                |
| `path_max`                         | 32                   | பாதை எல்லை                                   |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16            | தாமதமும் குறைவான அதிர்வெண் உறுதிப்படுத்தலும் |
| `keepalive` / `idle_timeout`       | 15 s / 60 s          | செயலிருப்பும் வெகுவேகமும்                    |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0                | FEC தொகுப்பும் சரிபார்ப்பு பெட்டி எண்ணும்    |
| `cc`                               | முன்னிருக்கை         | பாதை நெரிசல் கட்டுப்பாட்டு அமைப்பு           |

## செயல்திறன் மதிப்பீட்டு விவரங்கள்

${ ./bench/detail.md }
