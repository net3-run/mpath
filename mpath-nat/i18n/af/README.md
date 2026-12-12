# NAT-gedragklassifikasie en STUN-kodering en -dekodering

`mpath-nat` is 'n I/O-vrye NAT-bepalingsbiblioteek: dit rangskik die mappingsadresse wat deur STUN-probes verkry is in 9 soorte NAT-gedrag, en bepaal op grond van die poortverskuiwing of simmetriese NAT voorspelbaar is en of direkte gatboring moontlik is.

Dieselfde crate bied ook die kodering en dekodering van RFC 5389 STUN-bindingsboodskappe, die ontleding van NAT-PMP- en PCP-poortmappingsboodskappe, asook EWMA- en verskansingvertragingberekeninge wat deur gelyktydige probes hergebruik kan word.

## Gebruik en koppelvlak

```rust
//! Demonstreer die kodering en dekodering van STUN-bindingsboodskappe en die klassifikasie van NAT-gedrag.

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

  // Kodeer die versoek en lees dit terug om te verifieer dat FINGERPRINT en die velde ooreenstem
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Konstrueer 'n antwoord met 'n mappingsadres en dekodeer dit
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

  // Bepaal die NAT-gedrag aan die hand van die waarnemings: die mapping bly onveranderd en geen antwoord met 'n veranderde IP/poort is ontvang nie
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

Die volledige kode is te sien in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

'n Enumerasie met 9 waardes, in ooreenstemming met RFC 5780 en simmetriese NAT met voorspelbare stapgrootte:

- `OpenInternet`: die plaaslike openbare adres stem ooreen met die mappingsadres.
- `NoPat`: 'n openbare IP, maar die poort word 1:1 herskryf.
- `FullCone`, `Restricted`, `PortRestricted`: keëlvormige NAT met eindpunt-onafhanklike mappings; die verskil lê in die inkomende filtertoestande.
- `Symmetric`: die mappingspoort verander met die bestemmingsadres, en die verskuiwing is onvoorspelbaar.
- `SymUdpFirewall`: laat slegs bestemmings met 'n bestaande uitgaande rekord deur; die mapping self verander nie met die bestemming nie.
- `SymmetricEasyInc`, `SymmetricEasyDec`: die poort verhoog met 'n vaste positiewe/negatiewe stapgrootte, is voorspelbaar en word vir poortbespuiting gebruik.

Bepalingshulpmiddels: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Gebruik `as_u8` / `from_u8` vir serialisering, en implementeer `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` ontvang al die rou waarnemings van een probe:

- `local_addr`: die plaaslike gebinde adres.
- `mapped_primary`: die eksterne adres wat deur die primêre STUN-eindpunt gerapporteer word.
- `mapped_other`: die mapping wat verkry word wanneer dieselfde plaaslike socket 'n tweede STUN-eindpunt versoek.
- `mapped_stun_li`: verskeie onafhanklike STUN-mappings wat in die navraagvolgorde aangeteken is.
- `recv_change_ip_port`, `recv_change_port`: of die RFC 5780-antwoorde met veranderde IP/veranderde poort aangekom het.
- `port_sample_li`: die mappingspoorte wat deur verskeie opeenvolgende bindings verkry is, gebruik om die stapgrootte af te lei.

`NatClassifier::classify(&input)` gee `NatReport { nat, mapped, stride }` terug. `stride` is die afgeleide poortstapgrootte; as dit nie afgelei kan word nie, is dit 0.

### STUN-boodskappe

`StunReq` verteenwoordig 'n Binding Request, met die velde 12-byte `tx_id`, `change_ip`, `change_port` en `add_fingerprint`. `encode_to(&mut buf)` skryf die boodskap en gee die lengte terug; `decode_from(pkt)` verifieer die magic cookie en FINGERPRINT. `StunResp` bevat twee opsionele eindpunte, `mapped` en `other`, met dieselfde koderings- en dekoderingskoppelvlakke.

### Poortmapping

- `MapRequest` + `MapProtocol`: `encode_natpmp` genereer 'n NAT-PMP-versoek, en `encode_pcp` genereer 'n PCP-versoek.
- `decode_natpmp_map` / `decode_pcp_map`: ontleed die antwoord en verkry `MapLease` of `PcpMapResponse`.
- `renew_after_sec`: gee die hernuwingstyd op grond van die huurtydperk.

### Vertragingberaming

`EwmaRtt` gebruik `record_ok(rtt_us)` om suksesvolle monsters saam te vou (alpha is 1/4), `record_fail(now_ns)` om eksponensieel terug te val en in 'n afkoeltydperk te gaan, en `in_cooldown` om te vra of dit steeds in die afkoeltydperk is.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` neem die p75 van die RTT, vermenigvuldig dit met 1.5 en knyp dit binne die gegewe interval; dit word as verskansingvertraging vir gelyktydige versoeke gebruik; sonder monsters gee dit `fallback` terug.

### Verwante crates

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): binêre lees en skryf en `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): gebruik die klassifikasieresultate om 'n gatboringstrategie te kies.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simuleer 'n NAT-poort met 9 toestande.
