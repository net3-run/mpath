# NAT-ի վարքագծի դասակարգում և STUN-ի կոդավորում/վերծանում

`mpath-nat`-ը առանց I/O-ի NAT-ի տեսակ որոշող գրադարան է․ այն STUN-ի հայտնաբերումից ստացված արտապատկերման հասցեները դասակարգում է NAT-ի 9 վարքագծերի և պորտի շեղման հիման վրա որոշում՝ համաչափ NAT-ի պորտը կանխատեսելի է, և կարելի՞ է անմիջապես անցք բացել։

Նույն crate-ը նաև ապահովում է RFC 5389 STUN-ի կապի հաղորդագրությունների կոդավորում/վերծանում, NAT-PMP և PCP պորտի արտապատկերման հաղորդագրությունների վերլուծություն, ինչպես նաև համատեղ հայտնաբերումների համար կրկնակի օգտագործման EWMA և հապաղման հաշվարկ։

## Օգտագործում և ինտերֆեյսներ

```rust
//! Ցուցադրում է STUN-ի կապի հաղորդագրությունների կոդավորումը/վերծանումը և NAT-ի վարքագծի դասակարգումը։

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

  // Կոդավորում ենք հարցումը և կարդում պատասխանը՝ ստուգելով FINGERPRINT-ի և դաշտերի համապատասխանությունը
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Կառուցում ենք արտապատկերման հասցե պարունակող պատասխան և վերծանում այն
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

  // Դիտարկումների հիման վրա որոշում ենք NAT-ի վարքագիծը․ արտապատկերումը չի փոխվել, և IP/պորտ փոփոխության պատասխան չի ստացվել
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

Ամբողջական կոդը տեղադրված է [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)։

### `NatType`

9 արժեք ունեցող համարակալում՝ համապատասխանեցված RFC 5780-ին և կանխատեսելի քայլով համաչափ NAT-ին․

- `OpenInternet`․ տեղային հանրային հասցեն համընկնում է արտապատկերման հասցեի հետ։
- `NoPat`․ հանրային IP, սակայն պորտը փոխվել է 1:1 համամասնությամբ։
- `FullCone`, `Restricted`, `PortRestricted`․ կետից անկախ արտապատկերման կոնաձև NAT-ներ, որոնք տարբերվում են մուտքային ֆիլտրման պայմաններով։
- `Symmetric`․ արտապատկերման պորտը փոխվում է կախված նպատակային հասցեից, իսկ շեղումը կանխատեսելի չէ։
- `SymUdpFirewall`․ թույլատրում է միայն այն նպատակային հասցեները, որոնց համար արդեն կա դուրսգնող գրառում․ արտապատկերումն ինքնին նպատակից կախված չէ։
- `SymmetricEasyInc`, `SymmetricEasyDec`․ պորտը աճում է հաստատուն դրական/բացասական քայլով, հետևաբար կանխատեսելի է և կարող է օգտագործվել պորտերի սփռման համար։

Որոշման օժանդակ մեթոդներ՝ `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`։ Սերիալացման համար՝ `as_u8` / `from_u8`, ինչպես նաև `Encode` / `Decode` իրացումներ։

### `NatClassifier`

`NatProbeInput`-ն ընդունում է մեկ հայտնաբերման բոլոր սկզբնական դիտարկումները․

- `local_addr`․ տեղային կապի հասցե։
- `mapped_primary`․ հիմնական STUN կետի հաղորդած արտաքին հասցե։
- `mapped_other`․ նույն տեղային socket-ից երկրորդ STUN կետին հարցում կատարելիս ստացված արտապատկերումը։
- `mapped_stun_li`․ հարցումների հերթականությամբ գրանցված բազմաթիվ անկախ STUN արտապատկերումներ։
- `recv_change_ip_port`, `recv_change_port`․ RFC 5780-ի՝ IP կամ պորտ փոփոխությամբ պատասխանները հասել են, թե ոչ։
- `port_sample_li`․ հաջորդական կապերի ընթացքում ստացված արտապատկերման պորտերը՝ քայլը գնահատելու համար։

`NatClassifier::classify(&input)`-ը վերադարձնում է `NatReport { nat, mapped, stride }`։ `stride`-ը գնահատված պորտի քայլն է, իսկ եթե այն հնարավոր չէ գնահատել՝ 0 է։

### STUN հաղորդագրություններ

`StunReq`-ը ներկայացնում է Binding Request-ը․ դաշտերն են 12 բայթանոց `tx_id`, `change_ip`, `change_port` և `add_fingerprint`։ `encode_to(&mut buf)`-ը գրում է հաղորդագրությունը և վերադարձնում դրա երկարությունը, իսկ `decode_from(pkt)`-ը ստուգում է magic cookie-ն ու FINGERPRINT-ը։ `StunResp`-ը պարունակում է երկու պարտադիր չլինող կետ՝ `mapped` և `other`․ կոդավորման/վերծանման ինտերֆեյսը նույնն է։

### Պորտի արտապատկերում

- `MapRequest` + `MapProtocol`․ `encode_natpmp`-ը ստեղծում է NAT-PMP հարցում, իսկ `encode_pcp`-ը՝ PCP հարցում։
- `decode_natpmp_map` / `decode_pcp_map`․ վերլուծում են պատասխանները՝ ստանալով `MapLease` կամ `PcpMapResponse`։
- `renew_after_sec`․ վարձակալության ժամկետի հիման վրա հաշվարկում է թարմացման ժամանակը։

### Հապաղման գնահատում

`EwmaRtt`-ը `record_ok(rtt_us)`-ով միավորում է հաջողակ նմուշները (alpha-ն՝ 1/4), իսկ `record_fail(now_ns)`-ը ցուցչային կերպով մուտք է գործում հովանավորման ռեժիմ․ `in_cooldown`-ը ստուգում է՝ դեռևս հովանավորման ռեժիմում է, թե ոչ։

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)`-ը վերցնում է RTT-ի p75-ը, բազմապատկում 1.5-ով և սահմանափակում տրված միջակայքում՝ որպես համատեղ հարցումների հապաղման պահուստային արժեք․ նմուշների բացակայության դեպքում վերադարձնում է `fallback`։

### Առնչվող crate-ներ

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)․ բինար կարդում/գրում և `Encode` / `Decode`։
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)․ դասակարգման արդյունքների հիման վրա ընտրում է անցք բացելու ռազմավարություն։
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)․ մոդելավորում է 9 վիճակով NAT-ի դարպաս։
