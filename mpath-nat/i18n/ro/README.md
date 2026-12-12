# Clasificarea comportamentelor NAT și codificarea/decodificarea STUN

`mpath-nat` este o bibliotecă fără I/O pentru determinarea tipului de NAT: organizează adresele de mapare obținute prin testarea STUN în 9 tipuri de comportamente NAT și, pe baza decalajului portului, stabilește dacă un NAT simetric este predictibil și dacă penetrarea directă este posibilă.

Același crate oferă, de asemenea, codificarea/decodificarea mesajelor de legătură STUN conform RFC 5389, analiza mesajelor de mapare a porturilor NAT-PMP și PCP, precum și calculul EWMA și al întârzierii de compensare, reutilizabil pentru testări concurente.

## Utilizare și interfețe

```rust
//! Exemplu de codificare/decodificare a mesajelor de legătură STUN și de clasificare a comportamentelor NAT.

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

  // Se codifică o cerere și se citește înapoi, verificând consistența FINGERPRINT-ului și a câmpurilor
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Se construiește un răspuns care conține adresa de mapare și se decodifică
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

  // Se determină comportamentul NAT pe baza observațiilor: maparea rămâne neschimbată și nu a fost primit niciun răspuns de schimbare a IP/port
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

Codul complet se găsește la [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumerare cu 9 valori, aliniată la RFC 5780 și la NAT-urile simetrice cu pași predictibili:

- `OpenInternet`: adresa publică locală este identică cu adresa de mapare.
- `NoPat`: IP public, dar portul este modificat 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NAT-uri de tip conic cu mapare independentă de endpoint, diferența constând în condițiile de filtrare a traficului de intrare.
- `Symmetric`: portul de mapare variază în funcție de adresa de destinație, iar decalaj
- `SymUdpFirewall`: permite doar traficul către destinații care au deja o înregistrare de ieșire; maparea în sine nu se schimbă în funcție de destinație.
- `SymmetricEasyInc`, `SymmetricEasyDec`: porturile cresc cu un pas fix pozitiv/negativ, fiind predictibile și utilizabile pentru port spraying.

Funcții auxiliare de determinare: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serializarea se face prin `as_u8` / `from_u8`, implementând `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` primește toate observațiile brute dintr-o singură testare:

- `local_addr`: adresa locală de legare.
- `mapped_primary`: adresa externă raportată de endpointul principal STUN.
- `mapped_other`: maparea obținută de același socket local la solicitarea unui al doilea endpoint STUN.
- `mapped_stun_li`: mai multe mapări STUN independente, înregistrate în ordinea interogărilor.
- `recv_change_ip_port`, `recv_change_port`: indică dacă pachetele de răspuns la schimbarea IP-ului/portului conform RFC 5780 au ajuns.
- `port_sample_li`: porturile de mapare obținute din legări succesive, utilizate pentru a deduce pasul.

`NatClassifier::classify(&input)` returnează `NatReport { nat, mapped, stride }`. `stride` este pasul portului dedus; dacă deducerea nu este posibilă, valoarea este 0.

### Pachete STUN

`StunReq` reprezintă un Binding Request, având ca câmpuri `tx_id` de 12 octeți, `change_ip`, `change_port` și `add_fingerprint`. `encode_to(&mut buf)` scrie pachetul și returnează lungimea, iar `decode_from(pkt)` validează magic cookie-ul și FINGERPRINT. `StunResp` transportă două endpoint-uri opționale, `mapped` și `other`, având aceleași interfețe de codificare/decodificare.

### Maparea porturilor

- `MapRequest` + `MapProtocol`: `encode_natpmp` generează o cerere NAT-PMP, iar `encode_pcp` generează o cerere PCP.
- `decode_natpmp_map` / `decode_pcp_map`: analizează răspunsul pentru a obține `MapLease` sau `PcpMapResponse`.
- `renew_after_sec`: calculează momentul reînnoirii pe baza duratei de închiriere.

### Estimarea întârzierii

`EwmaRtt` folosește `record_ok(rtt_us)` pentru a integra eșantioanele reușite (alpha = 1/4), `record_fail(now_ns)` declanșează o perioadă de răcire cu evitare exponențială, iar `in_cooldown` verifică dacă se află încă în perioadă de răcire.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` ia p75 al RTT, îl înmulțește cu 1,5, îl limitează în intervalul dat și îl utilizează ca întârziere de protecție pentru cererile concurente; în absența eșantioanelor, returnează `fallback`.

### Crate-uri conexe

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): citire/scriere binară și `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): selectează strategia de penetrare pe baza rezultatelor clasificării.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simulează un gateway NAT cu 9 stări.
