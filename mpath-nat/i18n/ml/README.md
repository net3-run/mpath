# NAT പെരുമാറ്റ വർഗീകരണവും STUN എൻകോഡിംഗ്/ഡീകോഡിംഗും

`mpath-nat` എന്നത് I/O-കളുടെ ആവശ്യമില്ലാത്ത ഒരു NAT നിർണയ ലൈബ്രറിയാണ്: STUN പരിശോധനയിൽ നിന്ന് ലഭിക്കുന്ന മാപ്പ് വിലാസങ്ങളെ 9 NAT പെരുമാറ്റങ്ങളായി ക്രമീകരിക്കുകയും, പോർട്ട് ഓഫ്‌സെറ്റ് അനുസരിച്ച് സിമ്മെട്രിക് NAT പ്രവചനയോഗ്യമാണോ, നേരിട്ട് പോർട്ട് പഞ്ചിംഗ് ചെയ്യാനാകുമോ എന്നും നിർണയിക്കുകയും ചെയ്യുന്നു.

അതേ crate-ൽ RFC 5389 STUN ബൈൻഡിംഗ് പേയ്‌മെന്റുകളുടെ എൻകോഡിംഗ്/ഡീകോഡിംഗ്, NAT-PMP, PCP പോർട്ട് മാപ്പിംഗ് പേയ്‌മെന്റുകളുടെ വിശകലനം, കൂടാതെ ഒരേസമയം പരിശോധനകൾക്ക് പങ്കിടാവുന്ന EWMA-യും ഹെഡ്ജിംഗ് ഡിലേ കണക്കുകൂട്ടലും ലഭ്യമാണ്.

## ഉപയോഗവും ഇന്റർഫേസും

```rust
//! STUN ബൈൻഡിംഗ് പേയ്‌മെന്റുകളുടെ എൻകോഡിംഗ്/ഡീകോഡിംഗും NAT പെരുമാറ്റ വർഗീകരണവും പ്രദർശിപ്പിക്കുന്നു.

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

  // അഭ്യർഥന എൻകോഡ് ചെയ്ത് തിരികെ വായിച്ച്, FINGERPRINT-ഉം ഫീൽഡുകളും പൊരുത്തപ്പെടുന്നുണ്ടെന്ന് സ്ഥിരീകരിക്കുക
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // മാപ്പ് വിലാസം ഉൾപ്പെടുന്ന പ്രതികരണം നിർമിച്ച് ഡീകോഡ് ചെയ്യുക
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

  // നിരീക്ഷണഫലങ്ങൾ ഉപയോഗിച്ച് NAT പെരുമാറ്റം നിർണയിക്കുക: മാപ്പ് മാറ്റമില്ല, IP/പോർട്ട് മാറ്റം സൂചിപ്പിക്കുന്ന പ്രതികരണവും ലഭിച്ചിട്ടില്ല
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

മുഴുവൻ കോഡും [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)-ൽ കാണാം.

### `NatType`

RFC 5780-ഉം പ്രവചനയോഗ്യമായ പടിയുള്ള സിമ്മെട്രിക് NAT-ഉം പ്രതിഫലിപ്പിക്കുന്ന 9 മൂല്യങ്ങളുള്ള എൻയൂമറേഷൻ:

- `OpenInternet`: സ്വന്തം പബ്ലിക് വിലാസവും മാപ്പ് വിലാസവും ഒരേപോലെ.
- `NoPat`: പബ്ലിക് IP ഉണ്ടെങ്കിലും പോർട്ട് 1:1 അനുപാതത്തിൽ പുനർലേഖനം ചെയ്യപ്പെടുന്നു.
- `FullCone`, `Restricted`, `PortRestricted`: എൻഡ്‌പോയിന്റ്-നിർഭരമാന മാപ്പുള്ള കോൺ NAT-കൾ; അവയുടെ വ്യത്യാസം ഇൻകമിംഗ് ഫിൽട്ടറിംഗ് നിബന്ധനകളിലാണ്.
- `Symmetric`: മാപ്പ് പോർട്ട് ലക്ഷ്യ വിലാസത്തിനനുസരിച്ച് മാറുന്നു; ഓഫ്‌സെറ്റ് പ്രവചനയോഗ്യമല്ല.
- `SymUdpFirewall`: നേരത്തെയുള്ള ഔട്ട്‌ഗോയിംഗ് റെക്കോർഡുള്ള ലക്ഷ്യങ്ങളെ മാത്രം അനുവദിക്കുന്നു; മാപ്പ് തന്നെ ലക്ഷ്യത്തിനനുസരിച്ച് മാറുന്നില്ല.
- `SymmetricEasyInc`, `SymmetricEasyDec`: പോർട്ട് ഒരു സ്ഥിരമായ ധനാത്മക/ഋണാത്മക പടിയിൽ വർധിക്കുന്നു; പ്രവചനയോഗ്യമായതിനാൽ പോർട്ട് സ്പ്രേയിംഗിന് ഉപയോഗിക്കാം.

നിർണയ സഹായകങ്ങൾ: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. സീരിയലൈസേഷന് `as_u8` / `from_u8` ഉപയോഗിക്കുന്നു; `Encode` / `Decode` നടപ്പിലാക്കുന്നു.

### `NatClassifier`

`NatProbeInput` ഒരു പരിശോധനയിൽ നിന്ന് ലഭിക്കുന്ന എല്ലാ പ്രാഥമിക നിരീക്ഷണങ്ങളും സ്വീകരിക്കുന്നു:

- `local_addr`: സ്വന്തം ബൈൻഡിംഗ് വിലാസം.
- `mapped_primary`: പ്രധാന STUN എൻഡ്‌പോയിന്റ് റിപ്പോർട്ട് ചെയ്യുന്ന ബാഹ്യ വിലാസം.
- `mapped_other`: അതേ സ്വന്തം socket-ൽ നിന്ന് രണ്ടാമത്തെ STUN എൻഡ്‌പോയിന്റ് അഭ്യർത്ഥിച്ച് ലഭിക്കുന്ന മാപ്പ്.
- `mapped_stun_li`: ചോദനാ ക്രമത്തിൽ രേഖപ്പെടുത്തിയ പല സ്വതന്ത്ര STUN മാപ്പുകളും.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780-ലെ IP മാറ്റം/പോർട്ട് മാറ്റം പ്രതികരണ പാക്കറ്റുകൾ എത്തിയോ എന്നത്.
- `port_sample_li`: ക്രമമായി നടത്തിയ പല ബൈൻഡിംഗുകളിൽ നിന്ന് ലഭിക്കുന്ന മാപ്പ് പോർട്ടുകൾ; പടി നിർണയിക്കാൻ ഉപയോഗിക്കുന്നു.

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }` തിരികെ നൽകുന്നു. `stride` നിർണയിച്ച പോർട്ട് പടിയാണ്; നിർണയിക്കാനാകാത്തപ്പോൾ 0 ആയിരിക്കും.

### STUN പേയ്‌മെന്റുകൾ

`StunReq` Binding Request-നെ സൂചിപ്പിക്കുന്നു; ഫീൽഡുകളാണ് 12 ബൈറ്റ് `tx_id`, `change_ip`, `change_port`, `add_fingerprint`. `encode_to(&mut buf)` പേയ്‌മെന്റ് എഴുതി നീളം തിരികെ നൽകുന്നു; `decode_from(pkt)` magic cookie-യും FINGERPRINT-യും പരിശോധിക്കുന്നു. `StunResp`-ൽ `mapped`, `other` എന്നീ രണ്ട് ഐച്ഛിക എൻഡ്‌പോയിന്റുകൾ ഉൾപ്പെടുന്നു; എൻകോഡിംഗ്/ഡീകോഡിംഗ് ഇന്റർഫേസ് സമാനമാണ്.

### പോർട്ട് മാപ്പിംഗ്

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP അഭ്യർഥന സൃഷ്ടിക്കുന്നു; `encode_pcp` PCP അഭ്യർഥന സൃഷ്ടിക്കുന്നു.
- `decode_natpmp_map` / `decode_pcp_map`: പ്രതികരണം വിശകലനം ചെയ്ത് `MapLease` അല്ലെങ്കിൽ `PcpMapResponse` ലഭിക്കുന്നു.
- `renew_after_sec`: ലീസ് കാലാവധിയനുസരിച്ച് പുനർനവീകരണം സമയം നൽകുന്നു.

### ഡിലേ അനുമാനം

`EwmaRtt` `record_ok(rtt_us)` ഉപയോഗിച്ച് വിജയിച്ച സാമ്പിളുകൾ സംയോജിപ്പിക്കുന്നു (alpha 1/4); `record_fail(now_ns)` എക്സ്പോണൻഷ്യൽ ബാക്കോഫിലൂടെ കൂളിംഗ് ഘട്ടത്തിലേക്ക് പ്രവേശിക്കുന്നു; `in_cooldown` ഇപ്പോഴും കൂളിംഗ് ഘട്ടത്തിലാണോ എന്ന് പരിശോധിക്കുന്നു.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTT-യുടെ p75-നെ 1.5-നാൽ ഗുണിച്ച് നിർദിഷ്ട പരിധിക്കുള്ളിൽ നിർത്തി, ഒരേസമയം അഭ്യർഥനകൾക്കുള്ള ഹെഡ്ജിംഗ് ഡിലേയായി ഉപയോഗിക്കുന്നു; സാമ്പിളുകളില്ലെങ്കിൽ `fallback` തിരികെ നൽകുന്നു.

### ബന്ധപ്പെട്ട crate-കൾ

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): ബൈനറി വായന/എഴുത്തും `Encode` / `Decode`-ഉം.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): വർഗീകരണഫലങ്ങൾ ഉപയോഗിച്ച് പോർട്ട് പഞ്ചിംഗ് തന്ത്രം തിരഞ്ഞെടുക്കുന്നു.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9-സ്റ്റേറ്റ് NAT ഗേറ്റ്‌വേ സിമുലേറ്റ് ചെയ്യുന്നു.
