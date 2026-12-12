# Razvrščanje NAT-ov in kodiranje/dekodiranje STUN-a

`mpath-nat` je knjižnica za določanje NAT-a brez vhodno-izhodnih operacij: naslove preslikav, ugotovljene z zaznavanjem STUN, razvršča v 9 vrst NAT-ov, glede na odmik vrat pa ugotavlja, ali je simetrični NAT predvidljiv in ali je mogoče neposredno odpreti preboj skozi NAT.

Ista knjižnica ponuja tudi kodiranje in dekodiranje paketov STUN za vezave iz RFC 5389, razčlenjevanje paketov za preslikavo vrat NAT-PMP in PCP ter EWMA in izračun kompenzacijske zakasnitve za ponovno uporabo pri sočasnih zaznavanjih.

## Uporaba in vmesnik

```rust
//! Primer kodiranja in dekodiranja paketov STUN za vezave ter razvrščanja NAT-ov.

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

  // Kodiraj zahtevo in jo preberi nazaj ter preveri, ali se FINGERPRINT in polja ujemata
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Konstruiraj odziv z naslovom preslikave in ga dekodiraj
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

  // Na podlagi opažanj določi NAT: preslikava se ni spremenila in ni bil prejet odziv s spremembo IP-ja oziroma vrat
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

Polna koda je na voljo v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enumeracija z 9 vrednostmi, usklajena z RFC 5780 in simetričnimi NAT-i z predvidljivim korakom:

- `OpenInternet`: lokalni javni naslov se ujema z naslovom preslikave.
- `NoPat`: javni IP, vendar so vrata preslikana 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: stožčasti NAT-i z neodvisno preslikavo končnih točk, razlikujejo se po pogojih filtriranja vhodnih paketov.
- `Symmetric`: vrata preslikave se spreminjajo glede na ciljni naslov, odmik pa ni predvidljiv.
- `SymUdpFirewall`: dovoljuje le cilje, za katere že obstaja izhodni zapis; sama preslikava se glede na cilj ne spreminja.
- `SymmetricEasyInc`, `SymmetricEasyDec`: vrata se povečujejo oziroma zmanjšujejo za fiksen korak, zato so predvidljiva in se lahko uporabljajo za razprševanje vrat.

Pomožne funkcije za določanje: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Za serializacijo se uporabljata `as_u8` in `from_u8`, implementirana pa sta tudi `Encode` in `Decode`.

### `NatClassifier`

`NatProbeInput` sprejme vsa surova opažanja iz enega zaznavanja:

- `local_addr`: lokalni vezani naslov.
- `mapped_primary`: zunanji naslov, ki ga poroča glavna končna točka STUN.
- `mapped_other`: preslikava, pridobljena z zahtevo druge končne točke STUN z istega lokalnega vtiča.
- `mapped_stun_li`：Več neodvisnih STUN-preslikav, zabeleženih v vrstnem redu poizvedb.
- `recv_change_ip_port`、`recv_change_port`：Ali sta bila povratna paketa za spremembo IP oziroma porta po RFC 5780 prejeta.
- `port_sample_li`：Porti preslikav, pridobljeni z več zaporednimi vezanji, za določitev koraka.

`NatClassifier::classify(&input)` vrne `NatReport { nat, mapped, stride }`. `stride` je izpeljani korak porta, če ga ni mogoče izpeljati, je 0.

### STUN-sporočila

`StunReq` predstavlja Binding Request, polja so 12-bajtni `tx_id`, `change_ip`, `change_port` in `add_fingerprint`. `encode_to(&mut buf)` zapiše sporočilo in vrne dolžino, `decode_from(pkt)` preveri magic cookie in FINGERPRINT. `StunResp` vsebuje dve neobvezni končnici, `mapped` in `other`, vmesnika za kodiranje in dekodiranje sta enaka.

### Preslikava portov

- `MapRequest` + `MapProtocol`：`encode_natpmp` ustvari NAT-PMP zahtevo, `encode_pcp` PCP zahtevo.
- `decode_natpmp_map` / `decode_pcp_map`：Razčlenita odziv in vrneta `MapLease` ali `PcpMapResponse`.
- `renew_after_sec`：Določi čas podaljšanja glede na dobo najema.

### Ocena zakasnitve

`EwmaRtt` z `record_ok(rtt_us)` združuje uspešne vzorce (alfa = 1/4), `record_fail(now_ns)` s eksponentnim umikom vstopi v ohlajanje, `in_cooldown` preveri, ali je še vedno v ohlajanju.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` vzame p75 RTT, ga pomnoži s 1,5 in omeji med podanima mejama; služi kot varnostna zakasnitev za sočasne zahteve. Brez vzorcev vrne `fallback`.

### Sorodni crate-i

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)：Binarno branje in pisanje ter `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：Na podlagi rezultatov razvrščanja izbere strategijo prebijanja.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Simulira NAT-oviro z 9 stanji.
