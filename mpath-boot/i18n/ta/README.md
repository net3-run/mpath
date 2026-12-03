# இரட்டை அடுக்கு துளையிடல் மற்றும் பல்பாதை துவக்குதல்

`mpath-boot` பல்பாதை பயன்பாடுகளின் இணைப்பு உருவாக்கும் செயல்முறையைத் தனி துவக்க அடுக்காகப் பிரித்து, STUN பிரதிபலிப்பு, பொது இணையம் மற்றும் மேலடுக்கு/அக வலையமைப்பின் நான்கு சேனல்களில் ஒரே நேரத்தில் துளையிடல், UDP பந்தயம், TCP ஒரே நேரத்தில் திறத்தல் மற்றும் பிணையம் துண்டிக்கப்படும்போது போர்ட்டை மாற்றி ரோமிங் செய்தல் ஆகியவற்றை [msync](https://atomgit.com/net3/mpath/tree/main/msync) மற்றும் [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) பகிர்ந்து பயன்படுத்த வழங்குகிறது.

அடிப்படை அடுக்கில் [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) மற்றும் [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ஆகியவற்றைப் பயன்படுத்துகிறது.

கிளையண்ட் RFC 8305 இன் படி ஒரே நேரத்தில் ஃபால்பேக் செய்கிறது: UDP துளையிடல் தொடங்கிய 200 ms கழித்து அனைத்து TCP வேட்பாளர்களையும் ஒரே நேரத்தில் டயல் செய்கிறது; முதலில் வெற்றிபெறுவது வெல்லும்; UDP தடுக்கப்பட்டால் முழு துளையிடல் சாளரத்தையும் காத்திருக்காது. வேட்பாளர் சுயவிவரம் முதலில் உள்ளூர் இயந்திர இடைமுகங்களை ஸ்கேன் செய்கிறது; பொது IPv6 அல்லது ULA IPv6 இல்லாவிட்டால் v6 STUN ஐத் தவிர்க்கிறது.

## பயன்பாடு மற்றும் இடைமுகம்

```rust
//! பகிரப்பட்ட போர்ட் பார்வை, இரட்டை அடுக்கு வேட்பாளர் சுயவிவரம் மற்றும் வெளிப்படை/மறைக்கப்பட்ட கேரியர் ஆகியவற்றின் கட்டுமானத்தை விளக்குகிறது.

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // பகிரப்பட்ட நான்கு பாதை UDP போர்ட்கள் மற்றும் TCP கேட்கும் போர்ட்களைத் தொகுக்கிறது
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // சக-முனையத்தால் காணக்கூடிய IP-க்கான துளையிடல் வேட்பாளர் சுயவிவரத்தை உருவாக்கி, UDP/TCP முகவரிப் பட்டியலைப் பிரித்தெடுக்கிறது
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // அடுத்தடுத்த இணைப்பு உருவாக்கத்திற்குத் தேர்ந்தெடுக்கப்படும் பூஜ்ய-கட்டமைப்பு வெளிப்படை அல்லது மறைக்கப்பட்ட கேரியர்கள்
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### பரிமாற்ற கேரியர்

- `PlainCarrier`: `HioLink` இன் வெளிப்படை UDP/TCP பரிமாற்றத்தை நேரடியாகப் பயன்படுத்துகிறது.
- `ObfsCarrier`: ஒவ்வொரு UDP/TCP துணைப்பாதைக்கும் `ObfsLink` ஐப் பயன்படுத்தி, பகிரப்பட்ட போர்ட் டீமல்டிபிளக்சிங்கிற்கு ஏற்றதாக்குகிறது.
- `AeadCarrier`: திசைசார் AES-256-GCM கேரியர்; இரண்டு விசை அட்டவணைகள் ஒருமுறை மட்டுமே விரிவாக்கப்பட்டு, `Rc` ஆல் அனைத்து துளையிடல் சாக்கெட்டுகளுக்கும் பகிரப்படுகின்றன.

### போர்ட் குளம் மற்றும் வேட்பாளர் சுயவிவரம்

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: பொது இணையம் மற்றும் மேலடுக்கு இணையத்தின் ஒரே நேரத்தில் இயங்கும் v4/v6 சேனல்களைப் பிணைத்து, STUN பிரதிபலிப்பை நிறைவு செய்கிறது.
- `SharedBootPool`: டீமன் செயல்முறையின் STUN மேப்பிங், உள்ளூர் பிணைய அட்டைப் பார்வை மற்றும் கேட்கும் போர்ட்களைக் கேஷ் செய்கிறது; `fetch_refresh` / `apply_refresh` பூட்டில்லாத பின்னணி அதிகரிப்பு புதுப்பிப்புகளை ஆதரிக்கின்றன.
- கேட்வே போர்ட் மேப்பிங்: தொடங்கியவுடன் இயல்புநிலைக் கேட்வேயைக் கண்டறிந்து, RFC 6886 NAT-PMP / RFC 6887 PCP அடிப்படையில் UDP/TCP குத்தகைகளைக் கோருகிறது; பின்னணியில் குத்தகைக் காலத்தின்படி புதுப்பித்து, அழிக்கும்போது வெளியிடுகிறது. ஒவ்வொரு கோரிக்கையும் குறுகிய நேரமுடக்கத்தைக் கொண்டுள்ளது; கேட்வே இல்லாதபோதோ CI சூழலிலோ துவக்கத்தைத் தடுக்காது.

### இணைப்பு உருவாக்கம், மறுபயன்பாடு மற்றும் ரோமிங்

- `boot_client_p2p` / `boot_server_p2p`: ஒற்றை அமர்வு பியர்-டு-பியர் இரட்டை அடுக்கு இணைப்பு உருவாக்கம் மற்றும் பின்னணி துளையிடல் ஹாட் கன்வர்ஜென்ஸ்.
- `boot_mux_client` / `mux_daemon_spray`: பகிரப்பட்ட டீமன் போர்ட்டில் பல அமர்வு மறைக்கப்பட்ட இணைப்பு உருவாக்கம், சமச்சீர் NAT ஒருங்கிணைந்த ஸ்ப்ரே மற்றும் TCP ஒரே நேரத்தில் திறத்தல் (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: பிணையம் மாறியபிறகு புதிய UDP போர்ட்டைப் பயன்படுத்தி தற்போதுள்ள பல்பாதை அமர்வுகளைக் கண்டறிந்து இடம்பெயர்க்கிறது.
