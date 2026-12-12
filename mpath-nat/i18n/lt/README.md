# NAT elgsenos klasifikavimas ir STUN kodavimas bei dekodavimas

`mpath-nat` – be I/O veikianti NAT nustatymo biblioteka: STUN bandymais gautus atvaizdinto adreso duomenis ji suskirsto į 9 NAT elgsenos tipus, o pagal uosto poslinkį nustato, ar simetrinio NAT atvejis yra nuspėjamas ir ar įmanoma tiesiogiai pramušti skylę.

Ta pati crate taip pat teikia RFC 5389 STUN susiejimo pranešimų kodavimą ir dekodavimą, NAT-PMP bei PCP uosto atvaizdavimo pranešimų analizę, taip pat EWMA ir kompensacinės delsos skaičiavimą, naudojamus kartotiniams bandymams.

## Naudojimas ir sąsaja

```rust
//! Demonstruoja STUN susiejimo pranešimų kodavimą, dekodavimą ir NAT elgsenos klasifikavimą.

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

  // Užkoduojama užklausa ir perskaitoma atgal, patikrinama, ar FINGERPRINT ir laukai sutampa
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Sudaromas atsakymas su atvaizdintu adresu ir dekoduojamas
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

  // Pagal stebėjimus nustatoma NAT elgsena: atvaizdavimas nepakitęs ir negautas atsakymas su kitu IP/uostu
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

Visą kodą rasite [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

9 reikšmių išvardijimas, suderintas su RFC 5780 ir simetriniu NAT su nuspėjamu žingsniu:

- `OpenInternet`: vietinis viešasis adresas sutampa su atvaizdintu adresu.
- `NoPat`: viešasis IP, tačiau uostas perrašytas santykiu 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: kūginiai NAT, kurių atvaizdavimas nepriklauso nuo galinio taško; skiriasi įeinančio srauto filtravimo sąlygos.
- `Symmetric`: atvaizdintas uostas kinta priklausomai nuo tikslo adreso, poslinkis nenuspėjamas.
- `SymUdpFirewall`: praleidžia tik tuos tikslus, kurių išėjimo įrašas jau yra; pats atvaizdavimas nuo tikslo nesikeičia.
- `SymmetricEasyInc`, `SymmetricEasyDec`: uostas didinamas arba mažinamas fiksuotu teigiamu/neigiamu žingsniu, todėl yra nuspėjamas ir tinka uostų išbarstymui.

Nustatymo pagalbinės priemonės: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serializavimui naudojami `as_u8` / `from_u8`, įgyvendinami `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` priima visus vieno bandymo pirminius stebėjimus:

- `local_addr`: vietinis susiejimo adresas.
- `mapped_primary`: išorinis adresas, kurį praneša pagrindinis STUN galinis taškas.
- `mapped_other`: atvaizdavimas, gautas tam pačiam vietiniam socket'ui paprašius antro STUN galinio taško.
- `mapped_stun_li`: keli nepriklausomi STUN atvaizdavimai, užregistruoti užklausų tvarka.
- `recv_change_ip_port`, `recv_change_port`: ar pasiekė RFC 5780 atsakymai su pakeistu IP / pakeistu uostu.
- `port_sample_li`: atvaizdinti uostai, gauti kelis kartus iš eilės susiejant, naudojami žingsniui nustatyti.

`NatClassifier::classify(&input)` grąžina `NatReport { nat, mapped, stride }`. `stride` – nustatytas uosto žingsnis, o kai nustatyti nepavyksta, jis lygus 0.

### STUN pranešimai

`StunReq` žymi Binding Request; jo laukai – 12 baitų `tx_id`, `change_ip`, `change_port` ir `add_fingerprint`. `encode_to(&mut buf)` įrašo pranešimą ir grąžina ilgį, `decode_from(pkt)` tikrina magic cookie ir FINGERPRINT. `StunResp` turi du pasirenkamus galinius taškus `mapped` ir `other`; kodavimo ir dekodavimo sąsaja ta pati.

### Uosto atvaizdavimas

- `MapRequest` + `MapProtocol`: `encode_natpmp` sukuria NAT-PMP užklausą, `encode_pcp` – PCP užklausą.
- `decode_natpmp_map` / `decode_pcp_map`: analizuoja atsakymus ir grąžina `MapLease` arba `PcpMapResponse`.
- `renew_after_sec`: pagal nuomos terminą nurodo atnaujinimo laiką.

### Delsos įvertinimas

`EwmaRtt` naudojant `record_ok(rtt_us)` sulieja sėkmingus pavyzdžius (alpha lygi 1/4), `record_fail(now_ns)` eksponentiškai atsitraukia ir pereina į vėsinimą, o `in_cooldown` patikrina, ar dar vėsinama.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` ima RTT p75, daugina iš 1,5 ir apriboja nurodytu intervalu; rezultatas naudojamas kaip kompensacinė dels kartotinėms užklausoms; kai pavyzdžių nėra, grąžinama `fallback`.

### Susijusios crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): dvejetainis skaitymas ir rašymas bei `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): pagal klasifikavimo rezultatus parenka skylės pramušimo strategiją.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): imituoja 9 būsenų NAT tinklų sietuvą.
