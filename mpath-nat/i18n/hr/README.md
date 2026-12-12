# Klasifikacija NAT ponašanja i enkodiranje/dekodiranje STUN-a

`mpath-nat` je biblioteka za određivanje NAT-a bez ulazno-izlaznih operacija: obrađuje adrese preslikavanja dobivene STUN ispitivanjima i svrstava ih u 9 vrsta NAT ponašanja te na temelju pomaka portova određuje je li simetrični NAT predvidljiv i može li se izravno otvoriti rupa kroz NAT.

Isti crate također pruža enkodiranje i dekodiranje STUN poruka za veze iz RFC 5389, analizu poruka za preslikavanje portova NAT-PMP i PCP te EWMA i izračun kompenzacijskog kašnjenja za ponovnu uporabu pri istodobnim ispitivanjima.

## Upotreba i sučelja

```rust
//! Demonstrira enkodiranje i dekodiranje STUN poruka za veze te klasifikaciju NAT ponašanja.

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

  // Kodiraj zahtjev i pročitaj odgovor kako bi se provjerila usklađenost FINGERPRINT-a i polja
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Konstruiraj odgovor koji sadržava adresu preslikavanja i dekodiraj ga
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

  // Na temelju opažanja odredi NAT ponašanje: preslikavanje se nije promijenilo i nije primljen odgovor s promijenjenom IP adresom ili portom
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

Cjelokupan kod nalazi se u [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumeracija s 9 vrijednosti, usklađena s RFC 5780 i simetričnim NAT-om s predvidljivim korakom:

- `OpenInternet`: lokalna javna adresa podudara se s adresom preslikavanja.
- `NoPat`: javna IP adresa, ali port je izravno preslikan.
- `FullCone`, `Restricted` i `PortRestricted`: konusni NAT s preslikavanjem neovisnim o odredištu, a razlikuju se po uvjetima filtriranja dolaznih paketa.
- `Symmetric`: port preslikavanja mijenja se ovisno o odredišnoj adresi, a pomak nije predvidljiv.
- `SymUdpFirewall`: dopušta samo odredišta koja već imaju zapis o odlaznom paketu; samo preslikavanje ne mijenja se ovisno o odredištu.
- `SymmetricEasyInc` i `SymmetricEasyDec`: port se povećava ili smanjuje fiksnim korakom, pa je predvidljiv i može se upotrijebiti za raspršivanje portova.

Pomoćne funkcije za određivanje: `is_open`, `is_cone`, `is_easy_sym` i `is_symmetric`. Za serializaciju služe `as_u8` i `from_u8`, a implementirani su `Encode` i `Decode`.

### `NatClassifier`

`NatProbeInput` prima sva izvorna opažanja iz jednog ispitivanja:

- `local_addr`: lokalna vezana adresa.
- `mapped_primary`: vanjska adresa koju izvještava glavni STUN krajnji čvor.
- `mapped_other`: preslikavanje dobiveno zahtjevom upućenim drugom STUN krajnjem čvoru s istog lokalnog soketa.
- `mapped_stun_li`: više neovisnih preslikavanja STUN-a zabilježenih redoslijedom upita.
- `recv_change_ip_port` i `recv_change_port`: jesu li stigli odgovori RFC 5780 s promijenjenom IP adresom odnosno promijenjenim portom.
- `port_sample_li`: preslikani portovi dobiveni uzastopnim vezanjima, koji se koriste za zaključivanje o koraku.

`NatClassifier::classify(&input)` vraća `NatReport { nat, mapped, stride }`. `stride` predstavlja zaključeni korak portova, a ako ga nije moguće zaključiti, iznosi 0.

### STUN poruke

`StunReq` predstavlja Binding Request, a njegova polja jesu 12-bajtni `tx_id`, `change_ip`, `change_port` i `add_fingerprint`. `encode_to(&mut buf)` zapisuje poruku i vraća njezinu duljinu, dok `decode_from(pkt)` provjerava magic cookie i FINGERPRINT. `StunResp` sadržava dva opcionalna krajnja čvora, `mapped` i `other`, te ima jednaka sučelja za enkodiranje i dekodiranje.

### Preslikavanje portova

- `MapRequest` + `MapProtocol`: `encode_natpmp` generira NAT-PMP zahtjev, a `encode_pcp` generira PCP zahtjev.
- `decode_natpmp_map` / `decode_pcp_map`: analiziraju odgovor i vraćaju `MapLease` ili `PcpMapResponse`.
- `renew_after_sec`: izračunava vrijeme za obnovu na temelju trajanja najma.

### Procjena kašnjenja

`EwmaRtt` funkcijom `record_ok(rtt_us)` objedinjuje uspješne uzorke (alpha je 1/4), funkcijom `record_fail(now_ns)` primjenjuje eksponencijalno odgađanje i ulazi u razdoblje hlađenja, a funkcijom `in_cooldown` provjerava je li razdoblje hlađenja još uvijek aktivno.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` uzima p75 vrijednost RTT-a, množi ga s 1,5 i ograničava unutar zadanog raspona kako bi se upotrijebilo kao kompenzacijsko kašnjenje za istodobne zahtjeve; ako nema uzoraka, vraća `fallback`.

### Povezani crate-ovi

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): binarno čitanje i pisanje te `Encode` i `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): odabir strategije probijanja NAT-a na temelju rezultata klasifikacije.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simulacija NAT prolaza s 9 stanja.
