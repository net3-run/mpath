# Klassifisering av NAT-adferd og STUN-koding/avkoding

`mpath-nat` er et NAT-bestemmelsesbibliotek uten I/O: den organiserer kartlagte adresser fra STUN-utforskning til 9 NAT-adferder, og vurderer basert på portforskyvning om symmetrisk NAT er forutsigbar og om direkte portpunching er mulig.

Samme crate leverer også koding/avkoding av RFC 5389 STUN-bindingmeldinger, tolking av NAT-PMP- og PCP-portkartleggingsmeldinger, samt EWMA- og hedgeforsinkelsesberegning for gjenbruk ved parallell utforskning.

## Bruk og grensesnitt

```rust
//! Demonstrerer koding/avkoding av STUN-bindingmeldinger og klassifisering av NAT-adferd.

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

  // Kod forespørsel og les tilbake, bekreft at FINGERPRINT og felter stemmer
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Byg en respons med kartlagt adresse og avkoden den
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

  // Bestem NAT-adferd basert på observasjoner: kartlegging uforandret og ingen respons med endret IP/port mottatt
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

Fullstendig kode i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumerert type med 9 verdier, i tråd med RFC 5780 og symmetrisk NAT med forutsigbar stegbredde:

- `OpenInternet`: Lokal offentlig adresse samsvarer med kartlagt adresse.
- `NoPat`: Offentlig IP, men porten endres 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: Kjegle-NAT med endepunkt-uavhengig kartlegging, forskjellen ligger i inngående filtreringsbetingelser.
- `Symmetric`: Kartlagt port endres med mottakeradresse, forskyvning er ikke forutsigbar.
- `SymUdpFirewall`: Slaper bare gjennom mottakere med eksisterende utgående registrering, kartleggingen selv endres ikke med mottaker.
- `SymmetricEasyInc`, `SymmetricEasyDec`: Port øker med fast positiv/negativ stegbredde, forutsigbar og brukt for portspredning.

Bestemmelseshjelpere: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serialisering med `as_u8` / `from_u8`, implementerer `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` mottar alle rå observasjoner fra én utforskning:

- `local_addr`: Lokal bindingsadresse.
- `mapped_primary`: Ekstern adresse rapportert av primær STUN-endepunkt.
- `mapped_other`: Kartlegging mottatt fra andre STUN-endepunkt via samme lokale socket.
- `mapped_stun_li`: Flere uavhengige STUN-kartlegginger registrert i forespørselsrekkefølge.
- `recv_change_ip_port`, `recv_change_port`: Om respons med endret IP/endret port fra RFC 5780 er mottatt.
- `port_sample_li`: Kartlagte porter fra flere sekvensielle bindinger, brukt til å estimere stegbredde.

`NatClassifier::classify(&input)` returnerer `NatReport { nat, mapped, stride }`. `stride` er estimert portstegbredde, null hvis den ikke kan estimeres.

### STUN-meldinger

`StunReq` representerer Binding Request, med felter 12 bytes `tx_id`, `change_ip`, `change_port` og `add_fingerprint`. `encode_to(&mut buf)` skriver meldingen og returnerer lengden, `decode_from(pkt)` validerer magic cookie og FINGERPRINT. `StunResp` bærer to valgfrie endepunkter `mapped` og `other`, med samme koding/avkodingsgrensesnitt.

### Portkartlegging

- `MapRequest` + `MapProtocol`: `encode_natpmp` genererer NAT-PMP-forespørsel, `encode_pcp` genererer PCP-forespørsel.
- `decode_natpmp_map` / `decode_pcp_map`: Tolk respons, mottar `MapLease` eller `PcpMapResponse`.
- `renew_after_sec`: Gir fornyingstid basert på levetid.

### Forsinkelsesestimering

`EwmaRtt` folder vellykkede prøver med `record_ok(rtt_us)` (alpha = 1/4), `record_fail(now_ns)` eksponentiell backoff inn i kjøleperiode, `in_cooldown` sjekker om fortsatt i kjøleperiode.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` tar p75 av RTT ganget med 1,5, begrenset til gitt intervall, brukt som hedgeforsinkelse for parallelle forespørsler; returnerer `fallback` uten prøver.

### Relaterte crates

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): Binær les/skriv og `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Bruker klassifiseringsresultat til å velge portpunching-strategi.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Simulerer NAT-gate med 9 tilstander.
