# NAT жүрүм-туруму классификациясы жана STUN коддоо/чечмелөө

`mpath-nat` — I/Oсуз NAT аныктоо китепканасы: STUN текшерүүсү аркылуу алынган мапталган даректерди 9 түрдүү NAT жүрүм-турумуна иреттеп, порт жылышы боюнча симметриялуу NATтын болжолдоого болобу жана түз туннелдөөгө болобу экенин аныктайт.

Ошол эле crate RFC 5389 STUN байланыш пакеттерин коддоо/чечмелөө, NAT-PMP жана PCP порт маптоо пакеттерин талдоо, ошондой эле бир убактагы текшерүүлөр үчүн кайра колдонулуучу EWMA жана тоскоолдукту компенсациялоочу задержканы да камсыздайт.

## Колдонуу жана интерфейс

```rust
//! STUN байланыш пакеттерин коддоо/чечмелөө жана NAT жүрүм-турумун классификалоо мисалы.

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

  // Сурамды коддоп кайра окуу аркылуу FINGERPRINT менен талаалардын дал келерин текшерүү
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Мапталган дареги бар жоопту түзүп чечмелөө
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

  // Байкоо натыйжалары боюнча NAT жүрүм-турумун аныктоо: мапталган дарек өзгөрбөсө жана IP/портту өзгөртүү жөнүндө жооп албаса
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

Толук код [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) файлында.

### `NatType`

RFC 5780 жана болжолдоого боло турган кадамдуу симметриялуу NATка шайкеш 9 маанилүү enum:

- `OpenInternet`: локалдык коомдук дарек мапталган дарек менен дал келет.
- `NoPat`: коомдук IP бар, бирок порт 1:1 форматында өзгөртүлөт.
- `FullCone`, `Restricted`, `PortRestricted`: конечникке көз каранды эмес конустук NATтар, айырмасы кирүүчү трафикти чектөө шарттарында.
- `Symmetric`: мапталган порт максаттуу дарекке жараша өзгөрөт, ал эми жылышты болжолдоо мүмкүн эмес.
- `SymUdpFirewall`: болгону мурда чыгарылган байланыштардын максаттарына өткөрөт, мапталган дарек өзү максаттуу дарекке жараша өзгөрбөйт.
- `SymmetricEasyInc`, `SymmetricEasyDec`: порт туруктуу оң/терс кадам менен өсөт, болжолдоого боло жана портторду массалык текшерүүдө колдонулат.

Аныктоо жардамы: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Сериялоо үчүн `as_u8` / `from_u8` колдонулат жана `Encode` / `Decode` ишке ашырылат.

### `NatClassifier`

`NatProbeInput` бир текшерүүдөгү бардык түз байкоо маалыматтарын кабыл алат:

- `local_addr`: локалдык байланыш дареги.
- `mapped_primary`: негизги STUN конечниги билдирген тышкы дарек.
- `mapped_other`: ошол эле локалдык socket аркылуу экинчи STUN конечнигине сурам жөнөтүп алынган мапталган дарек.
- `mapped_stun_li`: сурам иретине жараша жазылган бир нече көз карандысыз STUN мапталган дареги.
- `recv_change_ip_port`, `recv_change_port`: RFC 5780 боюнча IP/портту өзгөртүү жөнүндө жооп келдиби же жокпу.
- `port_sample_li`: бир нече удаалаш байланыштан алынган мапталган порттордун тизмеси, кадамды аныктоо үчүн колдонулат.

`NatClassifier::classify(&input)` `NatReport { nat, mapped, stride }` объектисин кайтарат. `stride` — аныкталган порттук кадам, аныктоо мүмкүн болбосо 0 болот.

### STUN пакеттери

`StunReq` Binding Requestти билдирет жана 12 байттык `tx_id`, `change_ip`, `change_port` жана `add_fingerprint` талааларын камтыйт. `encode_to(&mut buf)` пакетти буферге жазып узундугун кайтарат, `decode_from(pkt)` magic cookie менен FINGERPRINTти текшерет. `StunResp` `mapped` жана `other` деген эки ыктыярлуу конечникти камтыйт, коддоо/чечмелөө интерфейси ушундай эле.

### Порт маптоо

- `MapRequest` + `MapProtocol`: `encode_natpmp` NAT-PMP сурамын, ал эми `encode_pcp` PCP сурамын түзөт.
- `decode_natpmp_map` / `decode_pcp_map`: жоопту талдап, `MapLease` же `PcpMapResponse` объектисин алат.
- `renew_after_sec`: ижара мөөнөтүнө жараша кайра жаңыртуу убактысын көрсөтөт.

### Задержканы баалоо

`EwmaRtt` `record_ok(rtt_us)` аркылуу ийгиликтүү үлгүлөрдү бириктирет (alpha — 1/4), `record_fail(now_ns)` экспоненциалдык аралык менен соолуу режимине өтөт, ал эми `in_cooldown` азыр да соолуу режиминде экенин текшерет.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` RTTнин p75 маанисин 1.5ке көбөйтүп, берилген аралыктын ичинде кармайт жана бир убактагы сурамдар үчүн тоскоолдукту компенсациялоочу задержка катары колдонот; үлгү жок болсо `fallback` маанисин кайтарат.

### Байланыштуу crateтар

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): бинардык маалыматтарды окуу/жазуу жана `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): классификациялоо натыйжалары боюнча туннелдөө стратегиясын тандайт.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9 абалдуу NAT шлюзүн симуляциялайт.
