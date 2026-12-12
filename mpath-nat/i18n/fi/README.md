# NAT-käyttäytymisen luokittelu ja STUN-koodaus/-koodinpurku

`mpath-nat` on I/O-riippumaton NAT-tunnistuskirjasto: se jäsentää STUN-tunnistuksessa saadut osoitekuvaukset yhdeksäksi NAT-käyttäytymismalliksi ja arvioi porttisiirtymän perusteella, onko symmetrinen NAT ennustettava ja voidaanko siihen tehdä suora läpäisy.

Sama crate tarjoaa myös RFC 5389 -standardin STUN-binding-viestien koodauksen ja koodinpurun, NAT-PMP- ja PCP-porttihakemaviestien jäsentelyn sekä samanaikaisten tunnistusten käyttämän EWMA-laskennan ja jarrutusviiveen laskennan.

## Käyttö ja rajapinnat

```rust
//! Esitellään STUN-binding-viestien koodaus, koodinpurku ja NAT-käyttäytymisen luokittelu.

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

  // Koodataan pyyntö ja luetaan vastaus takaisin sekä tarkistetaan FINGERPRINTin ja kenttien yhteensopivuus
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Rakennetaan osoitekuvauksen sisältävä vastaus ja puretaan se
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

  // Päätellään NAT-käyttäytyminen havaintojen perusteella: kuvaus pysyy ennallaan eikä IP-osoitteen tai portin muutoksesta ole vastaanotettu vastausta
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

Koko koodi löytyy osoitteesta [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Yhdeksän arvoa sisältävä enum, joka vastaa RFC 5780 -standardia ja symmetristä NAT:aa, jonka porttiasiaksel on ennustettava:

- `OpenInternet`: paikallinen julkinen osoite on sama kuin osoitekuvaus.
- `NoPat`: julkinen IP-osoite, mutta portti on muunnettu suhteessa 1:1.
- `FullCone`, `Restricted` ja `PortRestricted`: päätepisteestä riippumattomia konisia NAT:ita, joiden erot perustuvat sisään tulevan liikenteen suodatuskriteereihin.
- `Symmetric`: kuvausportti muuttuu kohdeosoitteen mukaan, eikä siirtymä ole ennustettava.
- `SymUdpFirewall`: sallii vain kohdeosoitteet, joille on jo tehty lähtevä yhteys; itse kuvaus ei muutu kohdeosoitteen mukaan.
- `SymmetricEasyInc` ja `SymmetricEasyDec`: portti kasvaa kiinteällä positiivisella tai negatiivisella askeleella, joten se on ennustettava ja soveltuu porttisirottimeen.

Päätelmien apuvälineet: `is_open`, `is_cone`, `is_easy_sym` ja `is_symmetric`. Sarjakuvaus käyttää `as_u8`- ja `from_u8`-funktioita, ja luokka toteuttaa `Encode`- ja `Decode`-rajapinnat.

### `NatClassifier`

`NatProbeInput` vastaanottaa yhden tunnistuskerran kaikki alkuperäiset havainnot:

- `local_addr`: paikallinen sidontaosoite.
- `mapped_primary`: pää-STUN-päätepisteen ilmoittama ulkoinen osoite.
- `mapped_other`: samaan paikalliseen sokettiin tehdyn toisen STUN-päätepisteen pyynnön palauttama osoitekuvaus.
- `mapped_stun_li`: useasta STUN-kuvauksesta koostuva luettelo, joka on tallennettu kyselyjärjestyksessä.
- `recv_change_ip_port` ja `recv_change_port`: ilmoittavat, saapuivatko RFC 5780 -standardin mukaiset IP-osoitteen tai portin muutokseen liittyvät vastaukset.
- `port_sample_li`: useista peräkkäisistä sidonnista saadut osoiteportit, joita käytetään porttiaskeleen päätelmiseen.

`NatClassifier::classify(&input)` palauttaa arvon `NatReport { nat, mapped, stride }`. `stride` on päätelty porttiaskel, ja jos sitä ei voida päätellä, sen arvo on 0.

### STUN-viestit

`StunReq` edustaa Binding Request -viestiä, jonka kentät ovat 12-tavuinen `tx_id`, `change_ip`, `change_port` ja `add_fingerprint`. `encode_to(&mut buf)` kirjoittaa viestin buferiin ja palauttaa sen pituuden, kun taas `decode_from(pkt)` tarkistaa magic cookie -arvon ja FINGERPRINTin. `StunResp` sisältää kaksi valinnaista päätepistettä, `mapped` ja `other`, ja sen koodaus- ja koodinpurkualtistimet ovat samat.

### Porttihakemus

- `MapRequest` + `MapProtocol`: `encode_natpmp` tuottaa NAT-PMP-pyyntöjä ja `encode_pcp` PCP-pyyntöjä.
- `decode_natpmp_map` / `decode_pcp_map`: purkavat vastaukset ja palauttavat joko `MapLease`- tai `PcpMapResponse`-arvon.
- `renew_after_sec`: laskee uusimisajan vuokra-ajan perusteella.

### Viiveen estimointi

`EwmaRtt` yhdistää onnistuneet näytteet funktion `record_ok(rtt_us)` avulla (alfa on 1/4), siirtyy funktion `record_fail(now_ns)` avulla eksponentiaaliseen jarrutukseen ja funktio `in_cooldown` kertoo, onko jarrutus edelleen päällä.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` ottaa RTT:n p75-arvon, kertoo sen 1,5:llä ja rajoittaa tuloksen annettuun väliin. Arvoa käytetään samanaikaisten pyyntöjen jarrutusviiveenä; jos näytteitä ei ole, palautetaan `fallback`-arvo.

### Liittyvät crate:t

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): binääritietojen lukeminen ja kirjoittaminen sekä `Encode`- ja `Decode`-rajapinnat.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): käyttää luokittelutuloksia läpäisystrategian valintaan.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simuloi yhdeksän tilan NAT-reitittimen.
