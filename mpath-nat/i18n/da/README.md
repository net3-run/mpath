# Klassificering af NAT-adfærd samt STUN-kodning og -afkodning

`mpath-nat` er et I/O-frit bibliotek til bestemmelse af NAT: Det organiserer de kortlagte adresser, der er fundet ved STUN-sondering, i 9 typer NAT-adfærd og afgør ud fra portforskydningen, om symmetrisk NAT er forudsigeligt, og om der kan åbnes en direkte tunnel.

Samme crate tilbyder desuden kodning og afkodning af STUN-bindingmeddelelser ifølge RFC 5389, fortolkning af portkortlægningsmeddelelser fra NAT-PMP og PCP samt EWMA og beregning af afledningsforsinkelse til genbrug ved samtidig sondering.

## Brug og grænseflader

```rust
//! Eksempel på kodning og afkodning af STUN-bindingmeddelelser samt klassificering af NAT-adfærd.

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

  // Kod en anmodning, læs den tilbage, og verificér, at FINGERPRINT og felter stemmer overens
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Opret en respons med en kortlagt adresse, og afkod den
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

  // Bestem NAT-adfærden ud fra observationerne: Den kortlagte adresse er uændret, og der er ikke modtaget en respons med ændret IP/port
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

Den fuldstændige kode findes i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

En enum med 9 værdier, der stemmer overens med RFC 5780 og symmetrisk NAT med forudsigelige trin:

- `OpenInternet`: Den lokale offentlige adresse er identisk med den kortlagte adresse.
- `NoPat`: Offentlig IP-adresse, men porten er blevet omskrevet 1:1.
- `FullCone`, `Restricted` og `PortRestricted`: Kegleformede NAT'er med endepunkt-uafhængig kortlægning, hvor forskellen ligger i betingelserne for indgående filtrering.
- `Symmetric`: Den kortlagte port ændres med destinationsadressen, og forskydningen er ikke forudsigelig.
- `SymUdpFirewall`: Tillader kun destinationsadresser, der allerede har en udgående post; selve den kortlagte adresse ændres ikke med destinationen.
- `SymmetricEasyInc` og `SymmetricEasyDec`: Porten øges eller reduceres med et fast positivt/negativt trin, hvilket gør den forudsigelig og egnet til portsprøjtning.

Hjælp til afgørelse: `is_open`, `is_cone`, `is_easy_sym` og `is_symmetric`. Serialisering foretages med `as_u8` / `from_u8`, og `Encode` / `Decode` implementeres.

### `NatClassifier`

`NatProbeInput` modtager alle rå observationer fra én sondering:

- `local_addr`: Den lokale bindingsadresse.
- `mapped_primary`: Den eksterne adresse, som rapporteres af den primære STUN-endepunkt.
- `mapped_other`: Den kortlagte adresse, der opnås, når den samme lokale socket anmoder om et andet STUN-endepunkt.
- `mapped_stun_li`: Flere uafhængige STUN-kortlægninger registreret i den rækkefølge, de blev forespurgt.
- `recv_change_ip_port` og `recv_change_port`: Angiver, om RFC 5780-responsmeddelelser med henholdsvis ændret IP/port er modtaget.
- `port_sample_li`: De kortlagte porte fra flere bindingsforsøg i rækkefølge, som bruges til at udlede porttrinnet.

`NatClassifier::classify(&input)` returnerer `NatReport { nat, mapped, stride }`. `stride` er det udledte porttrin; hvis det ikke kan udledes, er værdien 0.

### STUN-meddelelser

`StunReq` repræsenterer en Binding Request og indeholder de 12 bytes `tx_id`, `change_ip`, `change_port` og `add_fingerprint`. `encode_to(&mut buf)` skriver meddelelsen til en buffer og returnerer dens længde, mens `decode_from(pkt)` validerer magic cookie og FINGERPRINT. `StunResp` indeholder de to valgfrie endepunkter `mapped` og `other` og har de samme kodnings- og afkodningsgrænseflader.

### Portkortlægning

- `MapRequest` + `MapProtocol`: `encode_natpmp` genererer en NAT-PMP-anmodning, og `encode_pcp` genererer en PCP-anmodning.
- `decode_natpmp_map` / `decode_pcp_map`: Fortolker responsen og returnerer enten `MapLease` eller `PcpMapResponse`.
- `renew_after_sec`: Beregner tidspunktet for fornyelse ud fra lejeperioden.

### Forsinkelsesefterskønnelse

`EwmaRtt` sammenfatter succesfulde målinger med `record_ok(rtt_us)` (alpha = 1/4), indleder eksponentiel tilbageholdelse med `record_fail(now_ns)` og angiver med `in_cooldown`, om køleperioden stadig varer.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` tager p75-værdien af RTT, multiplicerer den med 1,5 og begrænser resultatet inden for det angivne interval. Det bruges som afledningsforsinkelse ved samtidige anmodninger; hvis der ikke findes nogen målinger, returneres `fallback`.

### Relaterede crates

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): Binær læsning og skrivning samt `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Vælger en tunnelåbningsstrategi ud fra klassificeringsresultaterne.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Simulerer en NAT-router med 9 tilstande.
