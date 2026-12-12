# Classificatie van NAT-gedrag en STUN-encodering/decodering

`mpath-nat` is een I/O-vrije bibliotheek voor NAT-detectie: het verwerkt de via STUN-sondering verkregen mappingsadressen tot 9 soorten NAT-gedrag en bepaalt op basis van poortverschuiving of een symmetrische NAT voorspelbaar is en of directe hole punching mogelijk is.

Dezelfde crate biedt tevens encodering en decodering van RFC 5389 STUN-bindingberichten, parsing van NAT-PMP- en PCP-poortmappingsberichten, en EWMA- en hedge-vertragingberekeningen die hergebruikt kunnen worden voor gelijktijdige sonderingen.

## Gebruik en interface

```rust
//! Demonstratie van de encodering/decodering van STUN-bindingberichten en de classificatie van NAT-gedrag.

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

  // Encodeer een verzoek en lees het terug om te verifiëren dat FINGERPRINT en velden overeenkomen
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Construeer een respons met een mappingsadres en decodeer deze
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

  // Bepaal het NAT-gedrag aan de hand van de waarnemingen: het mappingsadres blijft onveranderd en er is geen respons ontvangen die een wijziging van IP/poort aangeeft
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

De volledige code staat in [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Een enum met 9 waarden, afgestemd op RFC 5780 en symmetrische NAT met voorspelbare stapgroottes:

- `OpenInternet`: het lokale publieke adres is identiek aan het mappingsadres.
- `NoPat`: een publiek IP-adres, maar de poort wordt 1:1 herschreven.
- `FullCone`, `Restricted` en `PortRestricted`: cone-NAT's met endpoint-onafhankelijke mappings; het verschil zit in de filters voor inkomend verkeer.
- `Symmetric`: de mappingpoort verandert met het doeladres en de verschuiving is onvoorspelbaar.
- `SymUdpFirewall`: laat alleen verkeer naar doeleinden toe waarvoor al een uitgaand record bestaat; de mapping zelf verandert niet met het doeladres.
- `SymmetricEasyInc` en `SymmetricEasyDec`: de poort neemt toe of af met een vaste positieve/negatieve stapgrootte, waardoor deze voorspelbaar is en kan worden gebruikt voor port spraying.

Hulpmiddelen voor de beoordeling: `is_open`, `is_cone`, `is_easy_sym` en `is_symmetric`. Voor serialisatie worden `as_u8` / `from_u8` gebruikt, en de interfaces `Encode` / `Decode` zijn geïmplementeerd.

### `NatClassifier`

`NatProbeInput` ontvangt alle ruwe waarnemingen van één sondering:

- `local_addr`: het lokale gebonden adres.
- `mapped_primary`: het externe adres dat door het primaire STUN-eindpunt wordt gerapporteerd.
- `mapped_other`: de mapping die wordt verkregen wanneer hetzelfde lokale socket een tweede STUN-eindpunt aanroept.
- `mapped_stun_li`: meerdere onafhankelijke STUN-mappings, vastgelegd in de volgorde van de verzoeken.
- `recv_change_ip_port` en `recv_change_port`: geven aan of de RFC 5780-responsberichten voor respectievelijk een IP-wijziging/poortwijziging zijn ontvangen.
- `port_sample_li`: de mappingspoorten die zijn verkregen door meerdere opeenvolgende bindingen, gebruikt om de stapgrootte af te leiden.

`NatClassifier::classify(&input)` geeft een `NatReport { nat, mapped, stride }` terug. `stride` is de afgeleide stapgrootte van de poort; als deze niet kan worden afgeleid, is de waarde 0.

### STUN-berichten

`StunReq` vertegenwoordigt een Binding Request en bevat de 12-byte `tx_id`, `change_ip`, `change_port` en `add_fingerprint`. `encode_to(&mut buf)` schrijft het bericht en geeft de lengte terug; `decode_from(pkt)` valideert de magic cookie en FINGERPRINT. `StunResp` bevat de twee optionele eindpunten `mapped` en `other` en beschikt over dezelfde encoderings- en decoderingsinterfaces.

### Poortmappings

- `MapRequest` + `MapProtocol`: `encode_natpmp` genereert een NAT-PMP-verzoek en `encode_pcp` genereert een PCP-verzoek.
- `decode_natpmp_map` / `decode_pcp_map`: parsen de responsen en leveren `MapLease` of `PcpMapResponse` op.
- `renew_after_sec`: berekent het moment voor verlenging op basis van de lease-duur.

### Vertragingsschatting

`EwmaRtt` gebruikt `record_ok(rtt_us)` om succesvolle monsters te samenvouwen (met alpha 1/4), `record_fail(now_ns)` voert een exponentiële back-off uit en gaat in een afkoelfase, en `in_cooldown` controleert of de afkoelfase nog loopt.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` neemt de p75 van de RTT, vermenigvuldigt deze met 1,5 en begrenst het resultaat binnen het opgegeven interval; dit wordt gebruikt als hedge-vertraging voor gelijktijdige verzoeken. Als er geen monsters beschikbaar zijn, wordt `fallback` geretourneerd.

### Gerelateerde crates

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): binaire lees- en schrijfoperaties en `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): kiest een hole-punchingstrategie op basis van de classificatieresultaten.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simuleert een NAT-gateway met 9 toestanden.
