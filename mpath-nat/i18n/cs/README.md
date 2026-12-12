# Klasifikace chování NAT a kódování/dekódování STUN

`mpath-nat` je knihovna pro určení typu NAT bez I/O: mapovací adresy získané sondami STUN třídí do 9 typů chování NAT a podle posunu portu určuje, zda je symetrický NAT předvídatelný a zda lze provést přímé probouření.

Tenž crate rovněž nabízí kódování a dekódování vazebních zpráv STUN podle RFC 5389, analýzu zpráv pro mapování portů NAT-PMP a PCP i výpočet EWMA a vyrovnávací prodlevy pro sdílení mezi souběžnými sondami.

## Použití a rozhraní

```rust
//! Ukázka kódování a dekódování vazebních zpráv STUN a klasifikace chování NAT.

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

  // Zakóduje požadavek a přečte odpověď, ověří shodu FINGERPRINTu a polí
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Vytvoří odpověď s mapovací adresou a dekoduje ji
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

  // Na základě pozorovaných výsledků určí chování NAT: mapování se nezměnilo a nebyla obdržena odpověď se změnou IP/portu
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

Úplný kód najdete v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

Enum se 9 hodnotami v souladu s RFC 5780 a symetrickým NAT s předvídatelným krokem:

- `OpenInternet`: místní veřejná adresa se shoduje s mapovací adresou.
- `NoPat`: veřejná IP, ale port je upraven v poměru 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: kuželové NAT s nezávislým mapováním koncových bodů; liší se podmínkami filtrování příchozího provozu.
- `Symmetric`: mapovací port se mění podle cílové adresy, posun nelze předvídat.
- `SymUdpFirewall`: propouští pouze cíle s již existujícím záznamem o odchozím spojení; samotné mapování se podle cíle nemění.
- `SymmetricEasyInc`, `SymmetricEasyDec`: port se mění o pevný kladný/záporný krok, je předvídatelný a použitelný pro rozprašování portů.

Pomocné metody pro určení: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. Serializace pomocí `as_u8` / `from_u8`, implementace `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` přijímá všechna surová pozorování z jednoho průzkumu:

- `local_addr`: místní vázaná adresa.
- `mapped_primary`: externí adresa nahlášená hlavním koncovým bodem STUN.
- `mapped_other`: mapování získané požadavkem na druhý koncový bod STUN ze stejného místního socketu.
- `mapped_stun_li`: více nezávislých mapování STUN zaznamenaných v pořadí dotazů.
- `recv_change_ip_port`, `recv_change_port`: zda dorazily odpovědi RFC 5780 se změnou IP/portu.
- `port_sample_li`: mapovací porty získané opakovaným postupným vázáním, sloužící k odvození kroku.

`NatClassifier::classify(&input)` vrací `NatReport { nat, mapped, stride }`. `stride` je odvozený krok portu; nelze-li jej odvodit, má hodnotu 0.

### Zprávy STUN

`StunReq` představuje Binding Request; jeho poli jsou 12byteový `tx_id`, `change_ip`, `change_port` a `add_fingerprint`. `encode_to(&mut buf)` zapíše zprávu a vrátí její délku, `decode_from(pkt)` ověří magic cookie a FINGERPRINT. `StunResp` nese dva volitelné koncové body `mapped` a `other`; rozhraní pro kódování a dekódování je stejné.

### Mapování portů

- `MapRequest` + `MapProtocol`: `encode_natpmp` vytváří požadavek NAT-PMP, `encode_pcp` vytváří požadavek PCP.
- `decode_natpmp_map` / `decode_pcp_map`: analyzují odpověď a vracejí `MapLease` nebo `PcpMapResponse`.
- `renew_after_sec`: vypočítá čas obnovení podle doby pronájmu.

### Odhad prodlevy

`EwmaRtt` pomocí `record_ok(rtt_us)` sbírá úspěšné vzorky (alpha = 1/4), `record_fail(now_ns)` spouští exponenciální backoff a přechod do klidu, `in_cooldown` zjišťuje, zda je systém stále v klidu.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` bere 75. percentil RTT, vynásobí jej 1,5 a výsledek omezí na zadaný interval; slouží jako vyrovnávací prodleva pro souběžné požadavky. Bez vzorků vrátí `fallback`.

### Související crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): binární čtení a zápis, `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): na základě výsledků klasifikace vybírá strategii probouření.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): simuluje NAT bránu s 9 stavy.
