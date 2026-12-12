# Таснифи рафтори NAT ва кодкунобӣ/кодкушоии STUN

`mpath-nat` китобхонаи муайянкунии NAT бе I/O аст: суроғаҳои мапшудаи аз санҷиши STUN ба дастомадаро ба 9 навъи рафтори NAT тасниф мекунад ва тибқи офсети порт муайян мекунад, ки NAT-и симметрӣ пешгӯинашаванда аст ё не ва оё мустақиман «сурроҳӣ» ташкил кардан мумкин аст.

Ҳамин crate инчунин кодкунобӣ/кодкушоии паёмҳои пайвасткунии STUN тибқи RFC 5389, таҳлили паёмҳои мапшудани портҳои NAT-PMP ва PCP, инчунин EWMA ва ҳисобкунии таъхири ҳифзӣ барои истифодаи такрории санҷишҳои ҳамзамонро пешниҳод мекунад.

## Истифода ва интерфейс

```rust
//! Намунаи кодкунобӣ/кодкушоии паёмҳои пайвасткунии STUN ва таснифи рафтори NAT.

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

  // Дархостро код карда, аз нав мехонем ва мувофиқати FINGERPRINT ва майдонҳоро санҷем
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Ҷавоберо сохта, ки суроғаи мапшударо дар бар мегирад, ва онро декод мекунем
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

  // Тибқи натиҷаҳои мушоҳида рафтори NAT-ро муайян мекунем: мапшуд тағйир наёфтааст ва ҷавоби тағйирёбии IP/порт қабул нашудааст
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

Коди пурра дар [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) ҷойгир аст.

### `NatType`

Энумератсия бо 9 қимат, ки ба RFC 5780 ва NAT-и симметрии дорои қадами пешгӯинашаванда мувофиқат мекунад:

- `OpenInternet`: суроғаи шабакавии ҷамъиятии маҳаллӣ бо суроғаи мапшуда якхела аст.
- `NoPat`: IP-и ҷамъиятӣ, аммо порт ба таври 1:1 тағйир дода шудааст.
- `FullCone`, `Restricted`, `PortRestricted`: NAT-ҳои конусии дорои мапшудани аз нуқтаи ниҳоӣ мустақил, ки фарқияти онҳо дар шартҳои филтрироии паёмҳои воридӣ аст.
- `Symmetric`: порти мапшуда вобаста ба суроғаи ҳадаф тағйир меёбад ва офсет пешгӯинашаванда аст.
- `SymUdpFirewall`: танҳо паёмҳои ҳадафҳое, ки қаблан сабти баромад доранд, роҳ медиҳад; худи мапшуд вобаста ба ҳадаф тағйир намеёбад.
- `SymmetricEasyInc`, `SymmetricEasyDec`: порт бо қадами собити мусбат/манфӣ афзоиш меёбад; ин пешгӯинашаванда буда, барои «поракунии порт» истифода мешавад.

Функсияҳои ёрирасони муайянкунӣ: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Барои сериализатсия аз `as_u8` / `from_u8` ва татбиқи `Encode` / `Decode` истифода мешавад.

### `NatClassifier`

`NatProbeInput` тамоми мушоҳидаҳои аслии як санҷишро қабул мекунад:

- `local_addr`: суроғаи пайвастшавии маҳаллӣ.
- `mapped_primary`: суроғаи берунии аз нуқтаи асосии STUN гузоришшуда.
- `mapped_other`: мапшуде, ки аз ҳамин сокетҳои маҳаллӣ бо дархост ба нуқтаи дуюми STUN ба даст омадааст.
- `mapped_stun_li`: чанд мапшуди мустақими STUN, ки тибқи тартиби дархост сабт шудаанд.
- `recv_change_ip_port`, `recv_change_port`: оё паёмҳои ҷавобии RFC 5780 барои тағйирёбии IP/порт расидаанд.
- `port_sample_li`: портҳои мапшудаи аз пайвастшавиҳои пайдарпаи сершумор ба дастомада, ки барои муайян кардани қадам истифода мешаванд.

`NatClassifier::classify(&input)` қимати `NatReport { nat, mapped, stride }`-ро бармегардонад. `stride` қадами пешгӯинашудаи порт аст; агар пешгӯӣ имконнопазир бошад, қимати он 0 аст.

### Паёмҳои STUN

`StunReq` паёми Binding Request-ро ифода мекунад; майдонҳои он 12 байти `tx_id`, `change_ip`, `change_port` ва `add_fingerprint` мебошанд. `encode_to(&mut buf)` паёмро ба буфер менависад ва дарозии онро бармегардонад; `decode_from(pkt)` magic cookie ва FINGERPRINT-ро санҷида мебарорад. `StunResp` ду нуқтаи ихтиёрии `mapped` ва `other`-ро дар бар мегирад ва интерфейсҳои кодкунобӣ/кодкушоии он ҳамонанд.

### Мапшудани порт

- `MapRequest` + `MapProtocol`: `encode_natpmp` дархости NAT-PMP ва `encode_pcp` дархости PCP-ро тавлид мекунад.
- `decode_natpmp_map` / `decode_pcp_map`: ҷавобро таҳлил карда, `MapLease` ё `PcpMapResponse`-ро ба даст меоранд.
- `renew_after_sec`: мувофиқи муҳлати иҷора вақти такроран навсозиро муайян мекунад.

### Баҳогузории таъхир

`EwmaRtt` бо `record_ok(rtt_us)` намунаҳои муваффақро муттаҳид мекунад (alpha баробари 1/4), бо `record_fail(now_ns)` ба таври экспоненсиалӣ ба давраи хунукшавӣ мегузарад ва `in_cooldown` ҳолати давраи хунукшавиро санҷида мебарорад.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` қимати p75-и RTT-ро гирифта, онро ба 1.5 зарб мекунад ва дар доираи муайяншуда нигоҳ медорад; ин қимат ҳамчун таъхири ҳифзӣ барои дархостҳои ҳамзамон истифода мешавад. Агар намунае набошад, `fallback`-ро бармегардонад.

### Crate-ҳои марбут

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): хондану навиштани додаҳои байнатӣ ва `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): интихоб стратегии «сурроҳӣ» тибқи натиҷаҳои тасниф.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): моделсозии шлюзи NAT бо 9 ҳолат.
