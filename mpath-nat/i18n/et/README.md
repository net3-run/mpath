# NAT-i käitumise klassifitseerimine ja STUN-i kodeerimine/dekodeerimine

`mpath-nat` on I/O-ta NAT-i määramise teek: koondab STUN-i sondimisel saadud kaardistatud aadressid 9 NAT-i käitumistüübiks ning otsustab pordiniihke põhjal, kas sümmeetriline NAT on prognoositav ja kas otseühenduse loomine on võimalik.

Sama crate pakub ka RFC 5389 STUN-i sidumissõnumite kodeerimist/dekodeerimist, NAT-PMP ja PCP pordikaardistamise sõnumite parsijat ning paralleelsete sondide jaoks korduvkasutatavat EWMA-d ja hedge-viivituse arvutust.

## Kasutamine ja liidesed

```rust
//! Demonstreerib STUN-i sidumissõnumite kodeerimist/dekodeerimist ja NAT-i käitumise klassifitseerimist.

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

  // Kodeerib päringu ja loeb selle tagasi, kontrollides FINGERPRINT-i ja väljade vastavust
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Koostab kaardistatud aadressiga vastuse ja dekodeerib selle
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

  // Määrab vaatluste põhjal NAT-i käitumise: kaardistus ei muutu ja IP/pordi muutmisega vastust ei saadud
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

Täielik kood: [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

9 väärtusega loend, mis on kooskõlas RFC 5780-ga ja prognoositava sammuga sümmeetrilise NAT-iga:

- `OpenInternet`: kohalik avalik aadress ja kaardistatud aadress on samad.
- `NoPat`: avalik IP, kuid port on 1:1 ümber kirjutatud.
- `FullCone`, `Restricted`, `PortRestricted`: otspunktist sõltumatu kaardistusega koonus-NAT-id, erinevus on sissetuleva liikluse filtreerimistingimustes.
- `Symmetric`: kaardistatud port muutub sihtaadressi järgi, nihe ei ole prognoositav.
- `SymUdpFirewall`: lubab ainult sihtkohti, millele on juba väljuv kirje; kaardistus ise sihtkoha järgi ei muutu.
- `SymmetricEasyInc`, `SymmetricEasyDec`: port suureneb/väheneb fikseeritud positiivse/negatiivse sammuga, on prognoositav ja sobib pordi pihustamiseks.

Määramise abifunktsioonid: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serialiseerimiseks kasutatakse `as_u8` / `from_u8`, on rakendatud `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` võtab vastu ühe sondi kõik algvaatlused:

- `local_addr`: kohalik sidumisaadress.
- `mapped_primary`: peamise STUN-i otspunkti teatatud väline aadress.
- `mapped_other`: sama kohaliku socketi teise STUN-i otspunkti päringul saadud kaardistus.
- `mapped_stun_li`: päringute järjekorras salvestatud mitu sõltumatut STUN-i kaardistust.
- `recv_change_ip_port`, `recv_change_port`: kas RFC 5780 IP/pordi vahetamise vastus saabus.
- `port_sample_li`: järjestikuste sidumiste tulemusel saadud kaardistatud pordid, mida kasutatakse sammu tuletamiseks.

`NatClassifier::classify(&input)` tagastab `NatReport { nat, mapped, stride }`. `stride` on tuletatud pordi samm, tuletamise ebaõnnestumisel 0.

### STUN-i sõnumid

`StunReq` tähistab Binding Request'i, väljad on 12-baidine `tx_id`, `change_ip`, `change_port` ja `add_fingerprint`. `encode_to(&mut buf)` kirjutab sõnumi ja tagastab pikkuse, `decode_from(pkt)` kontrollib magic cookie't ja FINGERPRINT-i. `StunResp` sisaldab kahte valikulist otspunkti `mapped` ja `other`, kodeerimis/dekodeerimisliidesed on samad.

### Pordikaardistamine

- `MapRequest` + `MapProtocol`: `encode_natpmp` loob NAT-PMP päringu, `encode_pcp` loob PCP päringu.
- `decode_natpmp_map` / `decode_pcp_map`: parsib vastuse ja annab `MapLease` või `PcpMapResponse`.
- `renew_after_sec`: annab rendiaja põhjal uuendamise aja.

### Viivituse hindamine

`EwmaRtt` koondab õnnestunud valimid `record_ok(rtt_us)` abil (alpha on 1/4), `record_fail(now_ns)` läheb eksponentsiaalse tagasitõmbumisega jahutusse, `in_cooldown` pärib, kas ollakse veel jahutusperioodis.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` võtab RTT p75 ja korrutab 1,5-ga, piirab etteantud vahemikku ning kasutab paralleelpäringute hedge-viivitusena; valimite puudumisel tagastab `fallback`.

### Seotud crate'id

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): binaarne lugemine/kirjutamine ja `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): kasutab klassifitseerimise tulemust NAT-i aukude läbistamise strateegia valimiseks.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simuleerib 9 olekuga NAT-i väravat.
