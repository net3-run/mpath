# Flokkun NAT-hegðunar og kóðun/afkóðun STUN

`mpath-nat` er I/O-laus bókasafn til NAT-mats: það flokkar kortlagðu netföngin sem fást með STUN-könnun í 9 tegundir NAT-hegðunar og metur út frá portfjarlægð hvort samhverft NAT sé fyrirsjáanlegt og hvort bein holgærð sé möguleg.

Sama crate býður einnig upp á kóðun og afkóðun STUN-bindingarskilaboða samkvæmt RFC 5389, greiningu á NAT-PMP- og PCP-portkortlagningarskilaboðum, auk EWMA- og seinkunarvarnarreikninga til endurnýtingar við samhliða könnun.

## Notkun og viðmót

```rust
//! Sýnir kóðun/afkóðun STUN-bindingarskilaboða og flokkun NAT-hegðunar.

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

  // Kóðum beiðni og lesum hana aftur til að sannreyna að FINGERPRINT og reitirnir séu í samræmi
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Smíðum svar sem inniheldur kortlögð netfang og afkóðum það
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

  // Ákvörðum NAT-hegðun út frá athugunum: kortlagningin breytist ekki og engin svörun um IP-/portskipting hefur borist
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

Heildarkóðinn er í [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

9 gilda í tælugetu, samsvarar RFC 5780 og samhverfu NAT með fyrirsjáanlegu skrefi:

- `OpenInternet`: staðbundið almennt netfang og kortlagða netfangið eru það sama.
- `NoPat`: almennt IP, en portið hefur verið breytt í 1:1-hlutfalli.
- `FullCone`, `Restricted`, `PortRestricted`: keilulaga NAT án endapunktatengingar, munurinn liggur í innkomusíu.
- `Symmetric`: kortlagða portið breytist eftir marknetfangi, fjarlægðin er ófyrirsjáanleg.
- `SymUdpFirewall`: leyfir aðeins mörk sem þegar hafa útgangsskrá, kortlagningin sjálf breytist ekki eftir markinu.
- `SymmetricEasyInc`, `SymmetricEasyDec`: portið eykst eða minnkar um fast jákvætt/neikvætt skref, fyrirsjáanlegt og hæft fyrir portstráningu.

Matsaðstoð: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Raðtengingar með `as_u8` / `from_u8`, útfærðir `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` tekur við öllum frumathugunum frá einni könnun:

- `local_addr`: staðbundið bindingarnetfang.
- `mapped_primary`: ytra netfangið sem aðal-STUN-endapunkturinn tilkynnir.
- `mapped_other`: kortlagningin sem fæst þegar sama staðbundiða socket-ið sendir beiðni til annars STUN-endapunkts.
- `mapped_stun_li`: fleiri óháðar STUN-kortlagningar skráðar í forspurnarröð.
- `recv_change_ip_port`, `recv_change_port`: hvort RFC 5780-svör um IP-/portskiptingu hafi borist.
- `port_sample_li`: kortlagð port sem fást úr fleiri bindingum í röð, notuð til að álykta skref.

`NatClassifier::classify(&input)` skilar `NatReport { nat, mapped, stride }`. `stride` er ályktað portskref, er 0 ef ekki er hægt að álykta það.

### STUN-skilaboð

`StunReq` táknar Binding Request, reitir eru 12 bæta `tx_id`, `change_ip`, `change_port` og `add_fingerprint`. `encode_to(&mut buf)` skrifar skilaboðin og skilar lengd, `decode_from(pkt)` sannreynir magic cookie og FINGERPRINT. `StunResp` ber tvo valfrjálsa endapunkta, `mapped` og `other`, sömu kóðunar/afkóðunarviðmót.

### Portkortlagning

- `MapRequest` + `MapProtocol`: `encode_natpmp` býr til NAT-PMP-beiðni, `encode_pcp` býr til PCP-beiðni.
- `decode_natpmp_map` / `decode_pcp_map`: greina svörun og fá `MapLease` eða `PcpMapResponse`.
- `renew_after_sec`: skilar endurnýjunartíma út frá leiguþíma.

### Seinkunarágæsla

`EwmaRtt` samþjappar vel heppnuðum sýnum með `record_ok(rtt_us)` (alfa er 1/4), `record_fail(now_ns)` fer í veldisvæna kvíð og kælingu, `in_cooldown` kinnar hvort kæling sé enn í gangi.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` tekur p75 af RTT, margfaldar með 1,5, klæmir í gefið bil, notað sem varnarseinkun fyrir samhliða beiðnir; skilar `fallback` ef engir sýnum eru.

### Tengdar crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): tvíundalestur og -skrif og `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): velur holgærðaraðferð út frá flokkunarniðurstöðum.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): hermir NAT-gátt með 9 ástöðum.
