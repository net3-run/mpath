# Klassifisering av NAT-atferd og STUN-koding/avkoding

`mpath-nat` er eit I/O-fritt NAT-avklaringsbibliotek: Det organiserer kartlagde adresser frå STUN-sondingar i ni typar NAT-atferd og avgjer ut frå portforskyving om symmetrisk NAT er føreseieleg og om det er mogleg å opprette ei direkte tunnel.

Same crate tilbyr òg koding og avkoding av STUN-bindingar i RFC 5389, parsing av NAT-PMP- og PCP-portkartleggingsmeldingar, samt EWMA og berekning av hekkforsinking for gjenbruk ved samtidige sondingar.

## Bruk og grensesnitt

```rust
//! Demonstrerer koding og avkoding av STUN-bindingar og klassifisering av NAT-atferd.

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

  // Kod ein førespurnad og les han tilbake for å verifisere at FINGERPRINT og felta stemmer
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Lag ein respons med kartlagt adresse og avkod han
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

  // Avgjer NAT-atferda ut frå observasjonane: Den kartlagde adressa er uendra, og det har ikkje kome noka respons med endra IP/port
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

Den fullstendige koden finst i [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Eit enum med ni verdiar, i samsvar med RFC 5780 og symmetrisk NAT med føreseieleg steglengd:

- `OpenInternet`: Den lokale offentlege adressa er den same som den kartlagde adressa.
- `NoPat`: Offentleg IP-adresse, men porta er omsett 1:1.
- `FullCone`, `Restricted` og `PortRestricted`: Kjegleforma NAT utan binding til endepunkt, med skilnader i kriteriane for innkomande filtrering.
- `Symmetric`: Den kartlagde porta endrar seg med destinasjonsadressa, og forskyvinga er ikkje føreseieleg.
- `SymUdpFirewall`: Berre slepper gjennom trafikk til destinasjonar som alt har utgåande aktivitet; den kartlagde adressa endrar seg ikkje med destinasjonen.
- `SymmetricEasyInc` og `SymmetricEasyDec`: Porta aukar med ein fast positiv eller negativ steglengd, og er difor føreseieleg og kan nyttast til portspreiing.

Hjelpemiddel for klassifisering: `is_open`, `is_cone`, `is_easy_sym` og `is_symmetric`. For serialisering nyttast `as_u8` / `from_u8`, og typen implementerer `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` tek imot alle råobservasjonar frå éi sonding:

- `local_addr`: Den lokale bindeadressa.
- `mapped_primary`: Den eksterne adressa som hovud-STUN-endepunktet rapporterer.
- `mapped_other`: Den kartlagde adressa som blir henta ved å be om eit anna STUN-endepunkt frå same lokale socket.
- `mapped_stun_li`: Fleire uavhengige STUN-kartleggingar registrerte i spørringsrekkjefølgje.
- `recv_change_ip_port` og `recv_change_port`: Om RFC 5780-responsane med endra IP eller port har kome fram.
- `port_sample_li`: Dei kartlagde portane frå fleire bindeforsøk i rekkjefølgje, nytta til å utleie steglengda.

`NatClassifier::classify(&input)` returnerer `NatReport { nat, mapped, stride }`. `stride` er den utleidde portsteglengda, og er 0 dersom ho ikkje kan utleiast.

### STUN-meldingar

`StunReq` representerer ein Binding Request og har dei 12 bytea `tx_id`, `change_ip`, `change_port` og `add_fingerprint`. `encode_to(&mut buf)` skriv meldinga og returnerer lengda, medan `decode_from(pkt)` verifiserer magic cookie og FINGERPRINT. `StunResp` inneheld dei to valfrie endepunkta `mapped` og `other`, og har dei same koding- og avkodingsgrensesnittet.

### Portkartlegging

- `MapRequest` + `MapProtocol`: `encode_natpmp` genererer ein NAT-PMP-førespurnad, medan `encode_pcp` genererer ein PCP-førespurnad.
- `decode_natpmp_map` / `decode_pcp_map`: Parsar responsen og hentar ut `MapLease` eller `PcpMapResponse`.
- `renew_after_sec`: Reknar ut tidspunktet for fornying ut frå leigetida.

### Forsinkingsestimering

`EwmaRtt` nyttar `record_ok(rtt_us)` til å slå saman vellukka målingar (med alpha 1/4), `record_fail(now_ns)` til å redusere eksponentielt og gå inn i ei nedkjølingsperiode, og `in_cooldown` til å undersøkje om ein framleis er i nedkjølingsperioden.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` tek p75-verdien av RTT, gonger han med 1,5 og avgrensar resultatet innanfor det oppgitte intervallet. Dette blir brukt som hekkforsinking for samtidige førespurnader; dersom det ikkje finst nokon målingar, returnerer han `fallback`.

### Relaterte crates

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): Binær lesing og skriving samt `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Vel ein tunnelstrategi basert på klassifiseringsresultata.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Simulerer ein NAT-gateway med ni tilstandar.
