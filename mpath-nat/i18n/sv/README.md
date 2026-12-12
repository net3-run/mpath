# Klassificering av NAT-beteenden och kodning/avkodning av STUN

`mpath-nat` är ett I/O-fritt bibliotek för NAT-identifiering: det sammanställer mappade adresser från STUN-sonderingar till nio NAT-beteenden och bedömer utifrån portförskjutning om symmetrisk NAT är förutsägbar och om direkt hole punching är möjlig.

Samma crate erbjuder även kodning/avkodning av STUN-bindningsmeddelanden enligt RFC 5389, analys av NAT-PMP- och PCP-portmappningsmeddelanden samt EWMA- och hedge-fördröjningsberäkningar för återanvändning vid samtidiga sonderingar.

## Användning och gränssnitt

```rust
//! Demonstrerar kodning/avkodning av STUN-bindningsmeddelanden samt klassificering av NAT-beteenden.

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

  // Kodar en förfrågan och läser tillbaka den för att verifiera att FINGERPRINT och fält stämmer överens
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Skapar ett svar som innehåller den mappade adressen och avkodar det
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

  // Bestämmer NAT-beteendet utifrån observationerna: mappningen är oförändrad och inget svar med byte av IP/port har mottagits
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

Se [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) för fullständig kod.

### `NatType`

En enum med nio värden, anpassad till RFC 5780 och symmetrisk NAT med förutsägbar steglängd:

- `OpenInternet`: den lokala publika adressen är identisk med den mappade adressen.
- `NoPat`: publik IP, men porten skrivs om i en 1:1-mappning.
- `FullCone`, `Restricted` och `PortRestricted`: koniska NAT:er med endpoint-independent mappning, med skillnader i villkoren för inkommande filtrering.
- `Symmetric`: mappningsporten ändras med destinationsadressen och förskjutningen är oförutsägbar.
- `SymUdpFirewall`: tillåter endast destinationsadresser som redan har utgående poster; själva mappningen ändras inte med destinationen.
- `SymmetricEasyInc` och `SymmetricEasyDec`: porten ökar med en fast positiv respektive negativ steglängd, vilket gör den förutsägbar och lämplig för portspridning.

Hjälpfunktioner för bedömning: `is_open`, `is_cone`, `is_easy_sym` och `is_symmetric`. Serialisering sker med `as_u8` / `from_u8`, och `Encode` / `Decode` implementeras.

### `NatClassifier`

`NatProbeInput` tar emot alla rådata från en enda mätning:

- `local_addr`: lokal bindningsadress.
- `mapped_primary`: den externa adress som den primära STUN-endpunkten rapporterar.
- `mapped_other`: mappning erhållen när samma lokala socket begär en andra STUN-endpunkt.
- `mapped_stun_li`: flera oberoende STUN-mappningar registrerade i frågoföljd.
- `recv_change_ip_port`, `recv_change_port`: anger om svarsmeddelanden för IP-/portbyte enligt RFC 5780 har anlänt.
- `port_sample_li`: mappade portar erhållna genom flera sekventiella bindningar, används för att härleda steglängden.

`NatClassifier::classify(&input)` returnerar `NatReport { nat, mapped, stride }`. `stride` är den härledda portsteglängden och är 0 om den inte kan härledas.

### STUN-meddelanden

`StunReq` representerar en Binding Request. Fälten är 12 bytes `tx_id`, `change_ip`, `change_port` och `add_fingerprint`. `encode_to(&mut buf)` skriver meddelandet och returnerar längden, medan `decode_from(pkt)` validerar magic cookie och FINGERPRINT. `StunResp` bär de två valfria endpunkterna `mapped` och `other` och använder samma kodnings- och avkodningsgränssnitt.

### Portmappning

- `MapRequest` + `MapProtocol`: `encode_natpmp` genererar en NAT-PMP-begäran, `encode_pcp` genererar en PCP-begäran.
- `decode_natpmp_map` / `decode_pcp_map`: analyserar svaret och returnerar `MapLease` eller `PcpMapResponse`.
- `renew_after_sec`: anger förnyelsestidpunkt baserad på hyrestiden.

### Fördröjningsuppskattning

`EwmaRtt` sammanfogar lyckade mätvärden med `record_ok(rtt_us)` (alpha är 1/4), `record_fail(now_ns)` initierar exponentiell backoff och avkylning, och `in_cooldown` kontrollerar om avkylningen fortfarande pågår.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` tar RTT:s p75 multiplicerad med 1,5, begränsad till det angivna intervallet, och används som skyddsfördröjning för samtidiga anrop. Returnerar `fallback` om inga mätvärden finns.

### Relaterade crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): binär läsning/skrivning samt `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): använder klassificeringsresultatet för att välja NAT-trängningsstrategi.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simulerar en NAT-router med 9 tillstånd.
