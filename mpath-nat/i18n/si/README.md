# NAT හැසිරීම් වර්ගීකරණය සහ STUN කේතනය/විකේතනය

`mpath-nat` යනු I/O රහිත NAT නිර්ණය ලයිබ්‍රේරියකි: STUN පරීක්ෂණවලින් ලබාගත් මැප් කළ ලිපින 9 වර්ගයේ NAT හැසිරීම් ලෙස සකස් කර, පෝට් ඕෆ්සෙට් අනුව සමමිතික NAT පුරෝකථනය කළ හැකිද සහ සෘජුවම විදීම කළ හැකිද යන්න තීරණය කරයි.

එම crate මගින් RFC 5389 STUN බන්ධන පණිවිඩ කේතනය/විකේතනය, NAT-PMP සහ PCP පෝට් මැපින් පණිවිඩ විශ්ලේෂණය, මෙන්ම සමගාමී පරීක්ෂණ සඳහා නැවත භාවිත කළ හැකි EWMA සහ හෙජ් ප්‍රමාද ගණනය කිරීම් ද සපයයි.

## භාවිතය සහ අතුරුමුහුණත්

```rust
//! STUN බන්ධන පණිවිඩවල කේතනය/විකේතනය සහ NAT හැසිරීම් වර්ගීකරණය නිරූපණය කරයි.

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

  // ඉල්ලීම කේතනය කර නැවත කියවා, FINGERPRINT සහ ක්ෂේත්‍ර ගැළපෙන බව තහවුරු කරන්න
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // මැප් කළ ලිපිනයක් අඩංගු ප්‍රතිචාරයක් ගොඩනඟා විකේතනය කරන්න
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

  // නිරීක්ෂණ ප්‍රතිඵල භාවිතයෙන් NAT හැසිරීම තීරණය කරන්න: මැපින් වෙනස් නොවන අතර IP/පෝට් මාරු කිරීමේ ප්‍රතිචාරයක් ලැබී නැත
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

සම්පූර්ණ කේතය [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) හි ඇත.

### `NatType`

RFC 5780 සහ පුරෝකථනය කළ හැකි පියවරක් සහිත සමමිතික NAT සමඟ ගැළපෙන අගයන් 9ක් සහිත එනම්රේෂන් (enum) එකක්:

- `OpenInternet`: පොදු අන්තර්ජාල ලිපිනය සහ මැප් කළ ලිපිනය එකම වේ.
- `NoPat`: පොදු IP එකක්, නමුත් පෝට් එක 1:1 ලෙස නැවත ලියා ඇත.
- `FullCone`, `Restricted`, `PortRestricted`: අන්තය නිරපේක්ෂ මැපින් සහිත කෝන් NAT, වෙනස පවතින්නේ ඇතුළු වන පෙරහන් කොන්දේසිවලය.
- `Symmetric`: මැප් කළ පෝට් එක ගමනාන්ත ලිපිනය අනුව වෙනස් වේ, ඕෆ්සෙට් එක පුරෝකථනය කළ නොහැක.
- `SymUdpFirewall`: පිටතට යැවීමේ වාර්තාවක් දැනටමත් ඇති ගමනාන්ත පමණක් ඉඩ දෙයි, මැපින්ම ගමනාන්තය අනුව වෙනස් නොවේ.
- `SymmetricEasyInc`, `SymmetricEasyDec`: පෝට් එක ස්ථිර ධන/ඍණ පියවරකින් වැඩි වේ, පුරෝකථනය කළ හැකි අතර පෝට් විසුරුවා හැරීම සඳහා භාවිත කෙරේ.

නිර්ණය සඳහා සහායක: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. අනුක්‍රමණය සඳහා `as_u8` / `from_u8` භාවිත වන අතර `Encode` / `Decode` ක්‍රියාත්මක කරයි.

### `NatClassifier`

`NatProbeInput` එක් පරීක්ෂණයක සියලුම මූලික නිරීක්ෂණ ලබා ගනී:

- `local_addr`: දේශීය බන්ධන ලිපිනය.
- `mapped_primary`: ප්‍රධාන STUN අන්තය විසින් වාර්තා කරන බාහිර ලිපිනය.
- `mapped_other`: එම දේශීය socket මගින් දෙවන STUN අන්තයට ඉල්ලීම කිරීමෙන් ලැබෙන මැපින්.
- `mapped_stun_li`: විමසුම් අනුපිළිවෙලට සටහන් කරන ලද ස්වාධීන STUN මැපින් කිහිපයක්.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 අනුව IP/පෝට් මාරු කිරීමේ ප්‍රතිචාර පැකට් ලැබුණේද යන්න.
- `port_sample_li`: අනුපිළිවෙලින් සිදු කළ බන්ධන කිහිපයකින් ලැබෙන මැප් කළ පෝට්, පියවර අනුමාන කිරීමට භාවිත කෙරේ.

`NatClassifier::classify(&input)` මගින් `NatReport { nat, mapped, stride }` ලබා දෙයි. `stride` යනු අනුමාන කළ පෝට් පියවරයි, අනුමාන කළ නොහැකි නම් එය 0 වේ.

### STUN පණිවිඩ

`StunReq` මගින් Binding Request නියෝජනය කරන අතර, ක්ෂේත්‍ර වන්නේ බයිට් 12ක `tx_id`, `change_ip`, `change_port` සහ `add_fingerprint` ය. `encode_to(&mut buf)` පණිවිඩයට ලියා දිග ලබා දෙයි, `decode_from(pkt)` magic cookie සහ FINGERPRINT තහවුරු කරයි. `StunResp` මගින් `mapped` සහ `other` යන තේරීම් අන්ත දෙකක් රැගෙන යන අතර කේතන/විකේතන අතුරුමුහුණත් සමානය.

### පෝට් මැපින්

- `MapRequest` + `MapProtocol`: `encode_natpmp` මගින් NAT-PMP ඉල්ලීමක් සහ `encode_pcp` මගින් PCP ඉල්ලීමක් ජනනය කරයි.
- `decode_natpmp_map` / `decode_pcp_map`: ප්‍රතිචාර විශ්ලේෂණය කර `MapLease` හෝ `PcpMapResponse` ලබා ගනී.
- `renew_after_sec`: බදු කාලය අනුව අලුත් කිරීමේ වේලාව ලබා දෙයි.

### ප්‍රමාද ඇස්තමේන්තු කිරීම

`EwmaRtt` මගින් `record_ok(rtt_us)` භාවිතයෙන් සාර්ථක නියැදි එකට එකතු කරයි (alpha 1/4 වේ), `record_fail(now_ns)` මගින් ඝාතීය පසුබැසීමකින් සිසිල් වීමට ඇතුළු වේ, `in_cooldown` මගින් තවමත් සිසිල් වීමේ තත්වයේද යන්න විමසයි.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` මගින් RTT හි p75 අගය 1.5කින් ගුණ කර ලබා දී ඇති පරාසය තුළ සීමා කරයි, එය සමගාමී ඉල්ලීම් සඳහා හෙජ් ප්‍රමාදයක් ලෙස භාවිත කෙරේ; නියැදි නොමැති විට `fallback` ලබා දෙයි.

### අදාළ crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): ද්විමය කියවීම/ලිවීම සහ `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): වර්ගීකරණ ප්‍රතිඵල භාවිතයෙන් විදීමේ උපායමාර්ග තෝරා ගැනීම.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): තත්ව 9ක් සහිත NAT ගේට්වේ එකක් අනුකරණය කිරීම.
