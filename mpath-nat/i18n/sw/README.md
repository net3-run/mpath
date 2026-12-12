# Uainishaji wa Tabia za NAT na Uhamishaji/Udekodezi wa STUN

`mpath-nat` ni maktaba ya kutambua NAT isiyo na I/O: hupanga anwani za uunganishaji zilizopatikana kupitia uchunguzi wa STUN katika tabia 9 za NAT, na kutumia mkengeuko wa bandari kutambua iwapo NAT simetriki inaweza kutabirika na iwapo uingizaji wa moja kwa moja unawezekana.

Crate hiyo hiyo pia hutoa uhamishaji/udekodezi wa ujumbe wa uunganishaji wa STUN wa RFC 5389, uchanganuzi wa ujumbe wa uunganishaji wa bandari wa NAT-PMP na PCP, pamoja na EWMA na hesabu ya ucheleweshaji wa kuzuia kugongana zinazoweza kushirikiwa na uchunguzi unaofanywa kwa wakati mmoja.

## Matumizi na Kiolesura

```rust
//! Onyesho la uhamishaji/udekodezi wa ujumbe wa uunganishaji wa STUN na uainishaji wa tabia za NAT.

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

  // Tumia ombi lililoandikwa na kulisoma tena ili kuthibitisha kwamba FINGERPRINT na uga zinalingana
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Unda jibu lenye anwani ya uunganishaji na uliudekodishe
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

  // Tumia matokeo ya uchunguzi kutambua tabia ya NAT: uunganishaji haujabadilika na hakuna jibu la kubadilisha IP/bandari lililopokelewa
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

Msimbo kamili unapatikana katika [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Orodha yenye thamani 9, iliyolingana na RFC 5780 na NAT simetriki yenye hatua inayotabirika:

- `OpenInternet`: anwani ya umma ya kifaa inalingana na anwani ya uunganishaji.
- `NoPat`: IP ya umma, lakini bandari imeandikwa upya kwa uwiano wa 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NAT za aina ya koni zenye uunganishaji usiotegemea mwisho; tofauti zake ziko katika masharti ya kuchuja ujumbe unaotua.
- `Symmetric`: bandari ya uunganishaji hubadilika kulingana na anwani ya lengo, na mkengeuko wake haunaweza kutabirika.
- `SymUdpFirewall`: huruhusu tu malengo yaliyokuwa tayari na rekodi ya ujumbe unaotoka; uunganishaji wenyewe hauhubadiliki kulingana na lengo.
- `SymmetricEasyInc`, `SymmetricEasyDec`: bandari huongezeka kwa hatua thabiti chanya au hasi, hivyo inaweza kutabirika na kutumiwa katika kupulizia bandari.

Vifaa vya kusaidia uamuzi: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Kwa uandikishaji tumia `as_u8` / `from_u8`; zote zinatekeleza `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` hupokea uchunguzi wote wa awali kutoka uchunguzi mmoja:

- `local_addr`: anwani ya uunganishaji wa ndani.
- `mapped_primary`: anwani ya nje iliyoripotiwa na mwisho mkuu wa STUN.
- `mapped_other`: uunganishaji uliopatikana kwa kuomba mwisho wa pili wa STUN kutoka socketi hiyo hiyo ya ndani.
- `mapped_stun_li`: orodha ya uunganishaji mbalimbali wa STUN iliyorekodiwa kwa mpangilio wa maombi.
- `recv_change_ip_port`, `recv_change_port`: zinaonyesha iwapo vijitabu vya kujibu vya kubadilisha IP/kubadilisha bandari vya RFC 5780 vilifika.
- `port_sample_li`: orodha ya bandari za uunganishaji zilizopatikana kupitia uunganishaji kadhaa mfululizo, inayotumiwa kukisia hatua.

`NatClassifier::classify(&input)` hurudisha `NatReport { nat, mapped, stride }`. `stride` ni hatua ya bandari iliyokisiwa; iwapo haiwezi kukisiwa, ni 0.

### Ujumbe wa STUN

`StunReq` huwakilisha Binding Request; uga zake ni `tx_id` ya baiti 12, `change_ip`, `change_port` na `add_fingerprint`. `encode_to(&mut buf)` huandika ujumbe kwenye buferi na kurudisha urefu wake, huku `decode_from(pkt)` ikihakikisha magic cookie na FINGERPRINT. `StunResp` huleta viendelezi viwili vya chaguo, `mapped` na `other`; vifaa vyake vya uhamishaji/udekodezi ni vivyo hivyo.

### Uunganishaji wa Bandari

- `MapRequest` + `MapProtocol`: `encode_natpmp` huzalisha ombi la NAT-PMP, huku `encode_pcp` ikizalisha ombi la PCP.
- `decode_natpmp_map` / `decode_pcp_map`: huchanganua majibu na kupata `MapLease` au `PcpMapResponse`.
- `renew_after_sec`: hutoa wakati wa kuendeleza kwa mujibu wa muda wa kukodisha.

### Ukadiriaji wa Ucheleweshaji

`EwmaRtt` hutumia `record_ok(rtt_us)` kuunganisha sampuli zilizofanikiwa (alpha ni 1/4), `record_fail(now_ns)` hupunguza kwa kiwango cha kielelezo na kuingia katika kipindi cha utulivu, na `in_cooldown` hujaribu kujua iwapo bado kipo katika kipindi hicho.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` huchukua p75 ya RTT na kuzidisha kwa 1.5, kisha huiweka ndani ya kikomo kilichotolewa ili itumike kama ucheleweshaji wa kuzuia kugongana kwa maombi yanayofanywa kwa wakati mmoja; iwapo hakuna sampuli, hurudisha `fallback`.

### Crate Zinazohusiana

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): kusoma na kuandika data za binary pamoja na `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): hutumia matokeo ya uainishaji kuchagua mkakati wa uingizaji.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): hufanikisha gatei ya NAT yenye hali 9.
