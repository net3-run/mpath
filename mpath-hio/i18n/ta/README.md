# hio அடிப்படையிலான பலபாதை டிரான்ஸ்‌பியர்டு அடாப்டர் அடுக்கு

`mpath-hio` sans-I/O-இன் [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) சேஷனை [hio](https://atomgit.com/net3/hio) இயக்க நேரத்துக்கு இணைக்கிறது.

ஒரு ரிஅக்டர் பணி சேஷன் நிலையை வைத்திருக்கும்; சில அனுப்பு/பெறு பணிகள் அடிப்படை லிங்குகளை இயக்கும்; நிகழ்நேரக் கடப்பு அழைப்பாளர்கள் எல்லை-வரம்பு கொண்ட பிளாக் ஹேண்டில் மூலம் ரிஅக்டருடன் தொடர்பு கொள்கிறார்கள். இந்த crate அடாப்டேஷன் மட்டுமே: பூஜ்ஜிய-நகல் பக்கத் தொகுப்பு, UDP/TCP தரிசகங்கள், பகிர்வு போர்டு மல்டிப்ளக்ஸிங் மற்றும் பஞ்சிங் ஹோஸ்ட்; hio இயக்க நேரமும் நேர அமைப்பும் மீண்டும் அமல்படுத்தப்படுவதில்லை.

## செயல்திறன் ஒப்பீடு

${ ./bench/overview.md }

## பயன்பாடும் இடைமுகமும்

```rust
//! hio இயக்க நேரத்தில் இரு-லிங்கு UDP பலபாதை சேஷனை உருவாக்கி ஒரு ஸ்ட்ரீம டிரான்ஸ்‌பியர் செய்வதன் காட்சி.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // சர்வர் பக்கம் போர்டு 0-இல் இரண்டு UDP லிங்குகளை பைண்ட் செய்யும்; accept-க்குப் பிறகே போர்ட் உண்மையில் நிரப்பப்படும்
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // கிளையண்ட் ஒரே முகவரியில் இரண்டு லிங்குகளை பைண்ட் செய்து, சர்வரின் உண்மையான முகவரியைப் பயன்படுத்தி சமச்சீர் இரு பாதைகளை உருவாக்கும்
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // ஒழுங்கமைக்கப்பட்ட வேகமான ஸ்ட்ரீம் ஒன்றைத் திறந்து, அனுப்பியவுடன் FIN மூலம் எழுத்து திசையை மூடுகிறது
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("{} பைட்டு பெறப்பட்டன", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

முழு கோடும் [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) இல் காணலாம்.

### `SlabPage` மற்றும் `LocalSlabPool`

`SlabPage` நிகழ்நேர-உள் arena-விலிருந்து வரும் மீண்டும் பயன்படுத்தக்கூடிய பக்கம், `SLAB_CAP` 2 KiB. இது `mpath_link::OwnedBuf`-ஐ அமல்படுத்தி, தலை cursor மூலம் காவல் இடத்தைப் பதிவு செய்கிறது:

- `clear` / `copy_from` / `try_copy_from` : ஒரே நினைவகப் பகுதியை மீண்டும் பயன்படுத்தி உள்ளடக்கத்தை மீண்டும் எழுதுகிறது.
- `reserve_head` / `advance` / `unadvance` : லிங்கில் இடதுறையில் தலை சேர்த்தல், நீத்தல்; பயனுள்ள தரவை நகர்த்துவதில்லை.
- `prepare_for_rx` / `prepare_len` : பெறுமுன் நீளமும் எழுதுதல் இடையையும் திருத்தம் செய்கிறது.

`LocalSlabPool::new(prealloc)` முன்கூட்டியே arena ஒதுக்குகிறது, `take` இயல்புநிலைப் பக்கத்தை எடுக்கிறது, `take_for(cap)` `cap`-ஐ உள்ளடக்கக்கூடிய மிகச் சிறிய பக்கத்தை எடுக்கிறது, `SlabPage` `Drop` ஆகும்போது உடனடியாக pool-க்குத் திரும்புகிறது, `trim_idle_rss` சுமையற்ற நேரத்தில் இயற்பியல் பக்கங்களை முறைமைக்குத் திருப்பித் தருகிறது.

### UDP மற்றும் TCP தரிசகங்கள்

`HioUdpLink` ஒரு சரிசெய்யப்பட்ட UDP சாகெட்டைக் கொண்டுள்ளது, `AsyncLink<SlabPage>`-ஐ அமல்படுத்துகிறது:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li` : ஒற்றை சாகெட் அல்லது வரிசை போர்டு குளம்.
- `bind_reuse_port` : பல-கர்ன் வேர்க்கருக்கு ஒரே போர்டைப் பகிர; கர்னல் ஸ்ட்ரீம் அடிப்படையில் விநியோகிக்கும்.
- உருவாக்கம் போது GSO மற்றும் Linux `UDP_GRO`-ஐக் கண்டறியும்; `with_mtu` அறிவிக்கப்பட்ட பாதை MTU-வை மேலோங்கி எழுதுகிறது.
- `set_ttl` IPv4 TTL அல்லது IPv6 ஹாப்-எண்ணை அமைக்கும்; `set_ecn` வெளியேறும் ECN குறியீட்டை மாற்றும்.

`TcpLink` ஆனது `[u16_be நீளம் | சுமை]` என்ற வடிவில் பிரிக்கப்பட்ட சட்டகங்களைக் கொண்ட நம்பகமான ஓடை சேவையை வழங்குகிறது; `LinkCaps::RELIABLE_STREAM` என்பதை அறிவிப்பதுடன், 2-பைட் முன்னறிவிப்புத் தலையணையும் சுழிய-பிரதி `BytesMut` மூலம் பஃபர் பொருந்துதலும் சட்டகப் பிரிப்புடன் கூடிய அனுப்பல்-ஏற்பு செயல்பாட்டை ஆதரிக்கின்றன (மேலும், கட்டுப்பாட்டுடன் கூடிய `BytesMut` சட்டகங்களை நேரடியாக வெளியேற்ற `recv_frame_bytes_mut` வழங்கப்படுகிறது). `connect` இணைப்பை உருவாக்குகிறது; `connect_reuse` மற்றும் `sim_open_reuse` ஆகியவை ஒரே நேரத்தில் TCP இணைப்புகளைத் திறக்க ஆதரிக்கின்றன; `TcpListener::bind` மற்றும் `accept` ஆகியவை இணைப்புகளை ஏற்றுக்கொள்கின்றன. `TcpError` மற்றும் `TcpResult` ஆகியவை பிழைகளை ஒருங்கிணைக்கின்றன.

### `HioMpConn` மற்றும் `HioMpListener`

`HioMpConn` ஒரு-சேஷன் இணைப்பு ஹேண்டில்; அடிப்படை ரிஅக்டர் மூடுவது வரை இயங்குகிறது:

- `connect(link_li, peer_addr_li, cfg)` : கிளையண்ட் டயல்-இங், பாதைகள் `(link, peer_addr)` ஜோடியாக உருவாக்கப்படும்.
- `listen(link_li, cfg)` : சர்வர் பைண்ட் செய்யப்பட்ட லிங்கில் சேஷனை உருவாக்கும்.
- `from_punched(role, path_li, cfg)` : பஞ்சிங் மூலம் கிடைத்த `PunchedPath`-ஐ நேரடியாகப் பயன்படுத்தி, உள்ளடக்கு/தொலைநிலை ஒரே-ஒரு-அமைப்பை வைத்திருக்கிறது.
- `handle()` : நேர-பங்குக்கு `&MpShardHandle`-ஐப் பெறும்.
- `local_addr_li()` : அடிப்படை லிங்கின் பைண்ட் முகவரி.
- `path_adder()` / `add_punched_path` / `add_punched_path_li` : இயங்கு சேஷனுக்கு நேரத்தில் பாதையைச் சேர்க்கிறது.
- `path_delivered_li()` / `path_rx_byte_li()` : பாதை-அடிப்படையில் மொத்த acked / RX பைட்டு.
- `telemetry()` : வைத்திருக்காத telemetry படிப்பு ஹேண்டில்.
- `into_handle()` : ஹேண்டிலை உட்கொன்று `MpShardHandle`-ஐ நிகழ்நேரத்தைக் கடந்து நகர்த்துவதற்கு எடுக்கிறது.

`HioMpListener::plan(addr, port_cnt, cfg)` பைண்ட் திட்டத்தைப் பதிவு மட்டுமே; `accept` hio இயக்க நேரத்திற்குள் போர்டை பைண்ட் செய்து சர்வர் `HioMpConn<HioUdpLink>`-ஐத் திருப்பும்; `plan_addr_li` குறிப்பிட்ட முகவரியை மீண்டும் பயன்படுத்தலாம்.

### பகிர்வு சேஷன் ஹேண்டில் `MpSessionHandle`

`HioMpConn` மற்றும் `MuxSessionHandle` இரண்டும் `Deref` மூலம் `MpSessionHandle`-ஐ மீண்டும் பயன்படுத்துகின்றன; ஸ்ட்ரீம், டேட்டகிராம், handshaking மற்றும் புள்ளிவிவர முறைகள் ஒரு முறை மட்டுமே அமல்படுத்தப்படுகின்றன:

- `open_stream` / `send` / `recv` : நம்பகமான ஸ்ட்ரீம்.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram` : நம்பகமற்ற டேட்டகிராம்.
- `close` : திருப்திகரமான மூடுதல்.
- `wait_established` / `is_established` : handshaking முடிவை எதிர்பார்க்க அல்லது விசரிக்க.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into` : புள்ளிவிவரங்களும் பாதை snapshot-களும்.
- `handle()` : `MpShardHandle`-ஐப் பெறும்.

### `MpShardHandle`

நிகழ்நேர-பங்கு coroutine மற்றும் ரிஅக்டருக்கு இடையே எல்லை-வரம்பு ஹேண்டில்; `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, டேட்டகிராம் அனுப்பு/பெறு மற்றும் `close` ஆகியவற்றை ஆதரிக்கிறது. இது `Rc<RefCell<_>>` சேஷன் நிலையை ரிஅக்டர் நிகழ்நேரத்திற்கு வெளியே அனுப்புவதைத் தடுக்கிறது.

### `HioMpMux` மற்றும் `MuxSessionHandle`

`HioMpMux` குழப்பமான சேஷன் ID அடிப்படையில் பகிர்வு UDP போர்டும் ஒரு TCP listener போர்டும் மீண்டும் பயன்படுத்துகிறது:

- `new(udp_li, tcp_listener_li)` : ஒற்றை-நிகழ்நேர மல்டிப்ளக்ஸரரைத் தொடங்கும்.
- `register(key, cfg)` : `ObfsKey` மூலம் சேஷனைப் பதிவு செய்து `MuxSessionHandle`-ஐத் திருப்பும்.
- `attach_udp_link` / `attach_tcp_link` : நகரும் அல்லது திருப்பம் தரிசகத்தை இருப்பில் உள்ள சேஷனுக்கு இணைக்கும்.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li` : மேலாண்மை பக்க விசாரணைகள்.
- `send_punch` : பகிர்வு UDP சாகெட்டில் இருந்து குழப்பப்பட்ட பஞ்சிங் கண்டறிப்பு முகவரியை அனுப்பும்.
- `dial_mux_tcp` : எதிர் தரப்பின் பகிர்வு TCP listener போர்டில் டயல் செய்து அங்கீகாரத்தை முடிக்கும்.

`MuxSessionHandle` `HioMpMux`-உள் பதிவு செய்யப்பட்ட ஒரு-சேஷன் ஹேண்டில்:

- `session_id()` : பதிவு செய்யப்பட்ட சேஷன் எண்.
- `path_cnt()` : மல்டிப்ளக்ஸரை மூலம் பதிவு செய்யப்பட்ட நிகழ்நேர பாதை எண்.
- மீதியான ஸ்ட்ரீம், டேட்டகிராம், handshaking மற்றும் புள்ளிவிவர முறைகள் `Deref` மூலம் `MpSessionHandle`-ஐ மீண்டும் பயன்படுத்துகின்றன.

`mux_driver_cfg`, `mux_runtime_builder` மற்றும் `tcp_rx_cap` சர்வருக்கு பரிந்துரைக்கப்பட்ட அமைப்புகளை வழங்குகின்றன.

### பஞ்சிங் ஹோஸ்ட்

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)-இன் `PunchHost`-ஐ அமல்படுத்தி, UDP பைண்ட், போர்டு குளம், TCP ஒரே நேர திறப்பு, உறையும் நேரம் ஆகியவற்றை வழங்குகிறது, பஞ்சிங் வித்தியாசங்களை உண்மையான சாகெட்களில் நேரடியாக இயக்க இயலும்.

`ObfsPunchHost::new(key, dir_client)` அதன் மீது [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)-ஐ ஒரு அடுக்கு மேலும் சேர்க்கிறது, அனைத்து பஞ்சிங் வித்தியாசங்களும் குழப்பமான லிங்குகளில் வெளிப்படையாக இயங்க உதவுகிறது; `new_aead256` திசை-அடிப்படையான AES-256-GCM விசையைப் பயன்படுத்துகிறது.

### தொடர்புடைய crate-கள்

- [hio](https://atomgit.com/net3/hio) : அடிப்படை முடிவு-அடிப்படையான asynchronous இயக்க நேரமும் சாகெட்களும்.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) : பலபாதை நோக்கல் நிலை இயந்திரம்.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) : லிங்கு அபஸ்ராக்ஷன் மற்றும் buffer trait-கள்.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) : குழப்பமும் AEAD மூடிமூடலும்.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) : பஞ்சிங் வித்தியாசங்களும் ஒருங்கிணைப்பும்.

## செயல்திறன் மதிப்பீட்டு விவரங்கள்

${ ./bench/detail.md }
