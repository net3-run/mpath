# NAT நடத்தை வகைப்பாடு மற்றும் STUN குறியாக்க/விலக்கல்

`mpath-nat` என்பது I/O இல்லாத NAT தீர்மான நூலகம்: STUN ஆய்விலிருந்து பெறப்பட்ட மேப்பிங் முகவரிகளை 9 வகை NAT நடத்தைகளாக ஒழுங்கமைத்து, போர்ட் இடையூறின் அடிப்படையில் சமச்சீர் NAT கணிப்பதற்குச் சாத்தியமா, நேரடியாக ஹோல்-பஞ்சிங் செய்ய முடியுமா என்பதைத் தீர்மானிக்கிறது.

இதே crate, RFC 5389 STUN பைண்டிங் செய்திகளின் குறியாக்க/விலக்கல், NAT-PMP மற்றும் PCP போர்ட் மேப்பிங் செய்திகளின் பகுப்பாய்வு, மேலும் ஒரே நேர ஆய்வுகளில் மறுபயன்பாடு செய்யக்கூடிய EWMA மற்றும் ஹெட்ஜிங் தாமதக் கணக்கீடுகளையும் வழங்குகிறது.

## பயன்பாடு மற்றும் இடைமுகம்

```rust
//! STUN பைண்டிங் செய்திகளின் குறியாக்க/விலக்கல் மற்றும் NAT நடத்தை வகைப்பாட்டை விளக்குகிறது.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // கோரிக்கையைக் குறியாக்கி மீண்டும் வாசித்து, FINGERPRINT மற்றும் புலங்கள் ஒத்திருக்கின்றனவா என்பதைச் சரிபார்க்கவும்
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // மேப்பிங் முகவரியைக் கொண்ட பதிலை உருவாக்கி விலக்கவும்
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // கவனிப்புகளின் அடிப்படையில் NAT நடத்தையைத் தீர்மானிக்கவும்: மேப்பிங் மாறாமல், IP/போர்ட் மாற்றம் தொடர்பான பதிலும் வரவில்லை
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

முழு குறியீட்டை [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) இல் காணலாம்.

### `NatType`

RFC 5780 மற்றும் கணிப்பிடத்தக்க படியளவுள்ள சமச்சீர் NAT-க்கு இணங்கிய 9 மதிப்புகளைக் கொண்ட எண்ணுரை:

- `OpenInternet`: உள்ளூர் பொது முகவரியும் மேப்பிங் முகவரியும் ஒன்றாகும்.
- `NoPat`: பொது IP உள்ளது, ஆனால் போர்ட் 1:1 விகிதத்தில் மாற்றப்பட்டுள்ளது.
- `FullCone`, `Restricted`, `PortRestricted`: முனையைச் சாராத மேப்பிங் கொண்ட கோன் NAT-கள்; இவற்றுக்கு இடையிலான வேறுபாடு உள்வரும் தரவு வடிகட்டல் நிபந்தனைகளில் உள்ளது.
- `Symmetric`: மேப்பிங் போர்ட் இலக்கு முகவரியைப் பொறுத்து மாறுகிறது; இடையூறைக் கணிப்பது சாத்தியமில்லை.
- `SymUdpFirewall`: ஏற்கெனவே வெளியேறிய பதிவுள்ள இலக்குகளுக்கு மட்டுமே அனுமதிக்கிறது; மேப்பிங் தனியே இலக்கைப் பொறுத்து மாறாது.
- `SymmetricEasyInc`, `SymmetricEasyDec`: போர்ட் நிலையான நேர்/எதிர் படியளவில் அதிகரிக்கிறது; கணிப்பிடத்தக்கது என்பதால் போர்ட் ஸ்ப்ரேயிங்கிற்குப் பயன்படுத்தலாம்.

தீர்மான உதவிகள்: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. தொடராக்கத்திற்கு `as_u8` / `from_u8` பயன்படுத்தப்படுகிறது; `Encode` / `Decode` அமல்படுத்தப்பட்டுள்ளன.

### `NatClassifier`

`NatProbeInput` ஒரு ஆய்வின் அனைத்து மூலக் கவனிப்புகளையும் பெறுகிறது:

- `local_addr`: உள்ளூர் பைண்டிங் முகவரி.
- `mapped_primary`: முதன்மை STUN முனையம் அறிவித்த வெளிப்புற முகவரி.
- `mapped_other`: அதே உள்ளூர் socket-லிருந்து இரண்டாவது STUN முனையத்திடம் கோரியபோது பெறப்பட்ட மேப்பிங்.
- `mapped_stun_li`: விசாரணை வரிசையில் பதிவு செய்யப்பட்ட பல தனித்தனி STUN மேப்பிங்குகள்.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780-இன் IP மாற்றம்/போர்ட் மாற்றம் கொண்ட பதில் செய்திகள் வந்தடைந்தனவா என்பது.
- `port_sample_li`: பல முறை வரிசையாக பைண்ட் செய்தபோது பெறப்பட்ட மேப்பிங் போர்ட்கள்; படியளவைக் கணிப்பதற்குப் பயன்படுத்தப்படுகின்றன.

`NatClassifier::classify(&input)` என்பது `NatReport { nat, mapped, stride }`-ஐத் திருப்பி வழங்குகிறது. `stride` என்பது கணிக்கப்பட்ட போர்ட் படியளவு; கணிப்பது சாத்தியமில்லையெனில் 0 ஆக இருக்கும்.

### STUN செய்திகள்

`StunReq` என்பது Binding Request-ஐக் குறிக்கிறது; அதன் புலங்கள் 12-பைட் `tx_id`, `change_ip`, `change_port` மற்றும் `add_fingerprint` ஆகியவை. `encode_to(&mut buf)` செய்தியை எழுதி அதன் நீளத்தைத் திருப்பி வழங்குகிறது; `decode_from(pkt)` magic cookie மற்றும் FINGERPRINT ஆகியவற்றைச் சரிபார்க்கிறது. `StunResp` என்பது `mapped` மற்றும் `other` என்ற இரண்டு தேர்வு முனையங்களைக் கொண்டுள்ளது; அதன் குறியாக்க/விலக்கல் இடைமுகமும் இதேபோல் உள்ளது.

### போர்ட் மேப்பிங்

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP கோரிக்கையை உருவாக்குகிறது; `encode_pcp` PCP கோரிக்கையை உருவாக்குகிறது.
- `decode_natpmp_map` / `decode_pcp_map`: பதில்களைப் பகுப்பாய்வு செய்து `MapLease` அல்லது `PcpMapResponse`-ஐப் பெறுகின்றன.
- `renew_after_sec`: குழாய் காலாவதியின் அடிப்படையில் மீண்டும் புதுப்பிக்க வேண்டிய நேரத்தை வழங்குகிறது.

### தாமத மதிப்பீடு

`EwmaRtt` வெற்றிபெற்ற மாதிரிகளை `record_ok(rtt_us)` மூலம் ஒருங்கிணைக்கிறது (alpha மதிப்பு 1/4); `record_fail(now_ns)` அடுக்குக்குறி விலகலுடன் குளிரூட்டல் நிலைக்கு நுழைகிறது; `in_cooldown` இன்னும் குளிரூட்டல் நிலையில் உள்ளதா என்பதைக் கேட்கிறது.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTT-யின் p75 மதிப்பை 1.5-ஆல் பெருக்கி, கொடுக்கப்பட்ட வரம்புக்குள் கட்டுப்படுத்தி, ஒரே நேர கோரிக்கைகளுக்கான ஹெட்ஜிங் தாமதமாகப் பயன்படுத்துகிறது. மாதிரிகள் இல்லையெனில் `fallback` மதிப்பைத் திருப்பி வழங்குகிறது.

### தொடர்புடைய crate-கள்

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): பைனரி வாசிப்பு/எழுத்து மற்றும் `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): வகைப்பாட்டு முடிவுகளைப் பயன்படுத்தி ஹோல்-பஞ்சிங் உத்திகளைத் தேர்ந்தெடுக்கிறது.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9 நிலை NAT கேட்வேக்களை உருவகப்படுத்துகிறது.
