# Klasifikácia správania NAT a kódovanie/dekódovanie STUN

`mpath-nat` je knižnica na určovanie typu NAT bez vstupu/výstupu: mapuje adresy zistené pri STUN testovaní do 9 typov správania NAT a podľa posunu portu určuje, či je symetrické NAT predvídateľné a či možno priamo vytvoriť prepojenie.

Tá istá knižnica zároveň poskytuje kódovanie/dekódovanie správ STUN Binding podľa RFC 5389, analýzu správ mapovania portov NAT-PMP a PCP a výpočet EWMA a vyrovnávacieho oneskorenia pre opätovné využitie pri súbežnom testovaní.

## Použitie a rozhranie

```rust
//! Ukážka kódovania/dekódovania správ STUN Binding a klasifikácie správania NAT.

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

  // Zakóduje požiadavku a prečíta ju späť, aby overil zhodu FINGERPRINTu a polí
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Vytvorí odpoveď obsahujúcu mapovanú adresu a dekoduje ju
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

  // Na základe pozorovaných výsledkov určí správanie NAT: mapa sa nezmenila a nebola prijatá odpoveď so zmenou IP/portu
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

Úplný kód nájdete v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enum s 9 hodnotami, zodpovedajúci RFC 5780 a symetrickému NAT s predvídateľným krokom:

- `OpenInternet`: miestna verejná adresa sa zhoduje s mapovanou adresou.
- `NoPat`: verejná IP, ale port bol upravený v pomere 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: kužeľové NAT s mapovaním nezávislým od koncového bodu; líšia sa podmienkami filtrovania prichádzajúceho siete.
- `Symmetric`: mapovaný port sa mení podľa cieľovej adresy a posun nemožno predvídať.
- `SymUdpFirewall`: prepúšťa iba ciele, pre ktoré už existuje záznam odchádzajúceho paketu; samotná mapa sa podľa cieľa nemení.
- `SymmetricEasyInc`, `SymmetricEasyDec`: port sa mení o pevný kladný/záporný krok, dajú sa predvídať a použiť na rozstreľovanie portov.

Pomocné funkcie na určenie typu: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Na serializáciu slúžia `as_u8` / `from_u8`, implementácie `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` prijíma všetky surové pozorovania z jedného testu:

- `local_addr`: miestna viazaná adresa.
- `mapped_primary`: externá adresa nahlásená hlavným koncovým bodom STUN.
- `mapped_other`: mapa získaná z požiadavky o druhý koncový bod STUN na tom istom miestnom sockete.
- `mapped_stun_li`: viacero nezávislých máp STUN zaznamenaných v poradí dopytov.
- `recv_change_ip_port`, `recv_change_port`: indikujú, či dorazili spätné pakety RFC 5780 so zmenou IP/portu.
- `port_sample_li`: mapované porty získané z viacerých po sebe nasledujúcich väzieb, ktoré sa používajú na odhad kroku.

`NatClassifier::classify(&input)` vráti `NatReport { nat, mapped, stride }`. `stride` predstavuje odhadnutý krok portu; ak ho nemožno odhadnúť, má hodnotu 0.

### Správy STUN

`StunReq` predstavuje Binding Request a obsahuje 12-bajtový `tx_id`, `change_ip`, `change_port` a `add_fingerprint`. Metóda `encode_to(&mut buf)` zapíše správu do vyrovnávacej pamäte a vráti jej dĺžku; `decode_from(pkt)` overí magic cookie a FINGERPRINT. `StunResp` obsahuje dva voliteľné koncové body `mapped` a `other` a používa rovnaké rozhrania na kódovanie a dekódovanie.

### Mapovanie portov

- `MapRequest` + `MapProtocol`: `encode_natpmp` generuje požiadavku NAT-PMP a `encode_pcp` generuje požiadavku PCP.
- `decode_natpmp_map` / `decode_pcp_map`: analyzujú odpoveď a vrátia `MapLease` alebo `PcpMapResponse`.
- `renew_after_sec`: vypočíta čas na obnovenie podľa doby platnosti prenájmu.

### Odhad oneskorenia

`EwmaRtt` pomocou `record_ok(rtt_us)` agreguje úspešné vzorky (alpha = 1/4), pomocou `record_fail(now_ns)` exponenciálne zvyšuje oneskorenie a prechádza do režimu chladenia; `in_cooldown` overuje, či je režim chladenia stále aktívny.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` vezme 75. percentil RTT, vynásobí ho 1,5 a ohraničí ho zadaným intervalom; používa sa ako vyrovnávacie oneskorenie pri súbežných požiadavkách. Ak nie sú k dispozícii žiadne vzorky, vráti `fallback`.

### Súvisiace knižnice

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): binárne čítanie a zápis a rozhrania `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): využíva výsledky klasifikácie na výber stratégie vytvárania prepojenia.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simuluje bránu NAT s 9 stavmi.
