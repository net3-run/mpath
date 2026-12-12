# NAT porta-erekaren sailkapena eta STUNen kodetze-deskodetzea

`mpath-nat` I/O-rik gabeko NAT detekzio-liburutegia da: STUN probek lortutako mapatze-helbideak 9 NAT porta-erekatan antolatzen ditu, eta atalasearen desplazamendua aztertuaz, NAT simetrikoa aurreikusgarria den ala ez eta zuzenean zulo egin daitekeen ala ez zehazten ditu.

Crate berak RFC 5389 STUN binding-paketeen kodetze-deskodetzea, NAT-PMP eta PCP porta-mapatze-paketeen analisia, baita proba konkurrenteak elkarrekin erabiltzeko EWMA eta atzerapen kontrako kalkuluetan ere eskaintzen ditu.

## Erabilera eta interfazea

```rust
//! STUN binding-paketeen kodetze-deskodetzea eta NAT porta-erekaren sailkapena erakusten ditu.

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

  // Eskaera kodetu eta berrirakurri, FINGERPRINT eta atalak bat datozela egiaztatzeko
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Mapatze-helbidea daraman erantzuna eraiki eta deskodetu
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

  // Behaketen emaitzen arabera NAT porta-erekaren sailkapena egin: mapatzea aldatu gabe dago eta ez da IP/atalasea aldatzeko erantzunik jaso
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

Kode osoa [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) fitxategian ikus daiteke.

### `NatType`

9 balio dituen enumerazioa, RFC 5780rekin eta urrats aurreikusgarriko NAT simetrikoarekin batera:

- `OpenInternet`: tokiko IP publikoa eta mapatutako helbidea berdinak dira.
- `NoPat`: IP publikoa da, baina atalasea 1:1 ereduarekin berridatzita dago.
- `FullCone`, `Restricted` eta `PortRestricted`: muturreko helbidearekiko independenteak diren koniko NATak; desberdintasuna sarrera-iragazkiaren baldintzetan datza.
- `Symmetric`: mapatutako atalasea helburuaren helbidearen arabera aldatzen da, eta desplazamendua ezin da aurreikus.
- `SymUdpFirewall`: kanporako erregistroa dagoen helburuetara bakarrik baimentzen du; mapatzeak ez du helburuaren arabera aldatzen.
- `SymmetricEasyInc` eta `SymmetricEasyDec`: atalasea urrats finko positibo edo negatiboan handitzen edo txikitzen da; aurreikusgarria da eta atalase-izpiralerako erabil daiteke.

Sailkapen-laguntzak: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serializaziorako `as_u8` / `from_u8` erabiltzen dira, eta `Encode` / `Decode` inplementatzen dituzte.

### `NatClassifier`

`NatProbeInput`-ek proba bakar bateko behaketa-brutal guztiak jasotzen ditu:

- `local_addr`: tokiko lotutako helbidea.
- `mapped_primary`: STUN muturreko nagusiak jakinarazitako kanpoko helbidea.
- `mapped_other`: tokiko socket beretik bigarren STUN muturrera eskaera eginda lortutako mapatzea.
- `mapped_stun_li`: bilaketa-ordenan erregistratutako STUN mapatze independente anitz.
- `recv_change_ip_port` eta `recv_change_port`: RFC 5780ren IP edo atalasea aldatzeko erantzun-paketeak iritsi diren ala ez.
- `port_sample_li`: hurrenez hurren egindako hainbat loturatik lortutako mapatutako atalaseak, urratsa ondorioztatzeko.

`NatClassifier::classify(&input)`-ek `NatReport { nat, mapped, stride }` itzultzen du. `stride` atalasearen urratsa da, ondorioztatutakoa; ezin bada ondorioztatu, 0 da.

### STUN paketeak

`StunReq`-ek Binding Request adierazten du; 12 byteko `tx_id`, `change_ip`, `change_port` eta `add_fingerprint` atalak ditu. `encode_to(&mut buf)`-ek paketea buferrera idazten du eta haren luzera itzultzen du; `decode_from(pkt)`-ek magic cookie eta FINGERPRINT egiaztatzen ditu. `StunResp`-ek `mapped` eta `other` bi mutur aukerarrak daramatzat; kodetze-deskodetze-interfazea bera da.

### Porta-mapatzea

- `MapRequest` + `MapProtocol`: `encode_natpmp`-ek NAT-PMP eskaera sortzen du, eta `encode_pcp`-ek PCP eskaera.
- `decode_natpmp_map` / `decode_pcp_map`: erantzunak analizatzen dituzte, eta `MapLease` edo `PcpMapResponse` lortzen dute.
- `renew_after_sec`: berritze-denbora kalkulatzen du arrentaren iraupenaren arabera.

### Atzerapenaren estimazioa

`EwmaRtt`-ek `record_ok(rtt_us)` bidez arrakastatsuak diren laginak murrizten ditu (alpha 1/4 da), `record_fail(now_ns)` bidez atzera-begirada esponentzialarekin hozte-aldian sartzen da, eta `in_cooldown` bidez egiaztatzen da oraindik hozte-aldian dagoen ala ez.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` funtzioak RTTaren p75a 1,5z biderkatzen du, emandako tartean murrizten du, eta eskaera paraleloetarako hedatze-atzerapen gisa erabiltzen du; laginik ez dagoenean, `fallback` itzultzen du.

### Lotutako crate-ak

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): irakurketa-idazketa binarioa eta `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): sailkapen-emaitzen bidez zulaketa-estrategia hautatzen du.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): 9 egoerako NAT atebidea simulatzen du.
