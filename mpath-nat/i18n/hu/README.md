# NAT-viselkedés-kategorizálás és STUN-kódolás/kódfejtés

Az `mpath-nat` egy I/O nélküli NAT-azonosító könyvtár: a STUN-tesztekkel meghatározott leképezési címeket 9 NAT-viselkedési típusba sorolja, majd a porteltolások alapján eldönti, hogy a szimmetrikus NAT előrejelezhető-e, illetve hogy közvetlenül végrehajtható-e rajta a NAT-átütés.

Ugyanez a crate az RFC 5389 szerinti STUN-bindingcsomagok kódolását és kódfejtését, a NAT-PMP- és PCP-portleképezési csomagok elemzését, valamint az egyidejű tesztek között újrahasznosítható EWMA- és ellensúlyozó késleltetésbecslést is biztosítja.

## Használat és interfészek

```rust
//! Bemutatja a STUN-bindingcsomagok kódolását, kódfejtését és a NAT-viselkedés-kategorizálást.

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

  // Kódoljon egy kérést, majd olvassa vissza, és ellenőrizze, hogy a FINGERPRINT és a mezők megegyeznek-e.
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // Készítsen leképezési címet tartalmazó választ, majd fejtse vissza azt.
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

  // Az észlelt eredmények alapján határozza meg a NAT-viselkedést: a leképezés változatlan, és nem érkezett válasz IP- vagy portváltásról.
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

A teljes kód az [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) fájlban található.

### `NatType`

Egy 9 értéket tartalmazó enum, amely az RFC 5780-nak és az előrejelezhető lépésközzel rendelkező szimmetrikus NAT-nak felel meg:

- `OpenInternet`: a helyi nyilvános cím megegyezik a leképezett címmel.
- `NoPat`: nyilvános IP-cím, de a portot 1:1 arányban átírják.
- `FullCone`, `Restricted`, `PortRestricted`: végponton független leképezésű kúpformájú NAT-ok, amelyek közötti különbség a bejövő forgalom szűrési feltételeiben rejlik.
- `Symmetric`: a leképezett port a célcím változásával módosul, az eltolás pedig előre nem jelezhető.
- `SymUdpFirewall`: csak azokra a célokra enged át forgalmat, amelyekhez már létezik kimenő kapcsolat; maga a leképezés nem változik a célcím szerint.
- `SymmetricEasyInc`, `SymmetricEasyDec`: a port rögzített pozitív vagy negatív lépésközzel változik, így előrejelezhető és portszórásra használható.

Segédfüggvények a meghatározáshoz: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. A sorozatosításhoz az `as_u8` / `from_u8` függvények, valamint az `Encode` / `Decode` trait megvalósításai állnak rendelkezésre.

### `NatClassifier`

A `NatProbeInput` egy tesztről származó összes nyers észlelést tartalmazza:

- `local_addr`: a helyi binding címe.
- `mapped_primary`: a fő STUN-végpont által jelentett külső cím.
- `mapped_other`: ugyanazon a helyi socketen egy második STUN-végponthoz intézett kérésből kapott leképezés.
- `mapped_stun_li`: a lekérdezések sorrendjében rögzített több független STUN-leképezés.
- `recv_change_ip_port`, `recv_change_port`: jelzi, hogy megérkezett-e az RFC 5780 szerinti IP- vagy portváltást tartalmazó válaszcsomag.
- `port_sample_li`: több egymást követő binding során kapott leképezett portok listája, amely a lépésköz meghatározására szolgál.

A `NatClassifier::classify(&input)` egy `NatReport { nat, mapped, stride }` értéket ad vissza. A `stride` a becsült portlépésköz; ha nem határozható meg, értéke 0.

### STUN-csomagok

A `StunReq` egy Binding Requestet képvisel, amelynek mezői a 12 bájtos `tx_id`, a `change_ip`, a `change_port` és az `add_fingerprint`. Az `encode_to(&mut buf)` a csomagot a megadott bufferbe írja, és visszaadja annak hosszát; az `decode_from(pkt)` ellenőrzi a magic cookie-t és a FINGERPRINT-et. A `StunResp` két opcionális végpontot, `mapped`-et és `other`-t tartalmaz, és ugyanazokat a kódolási/kódfejtési interfészeket biztosítja.

### Portleképezés

- `MapRequest` + `MapProtocol`: az `encode_natpmp` NAT-PMP-kérést, míg az `encode_pcp` PCP-kérést generál.
- `decode_natpmp_map` / `decode_pcp_map`: elemzi a válaszokat, és `MapLease` vagy `PcpMapResponse` értéket ad vissza.
- `renew_after_sec`: a lease időtartama alapján kiszámítja a frissítés időpontját.

### Késleltetésbecslés

A `EwmaRtt` az `record_ok(rtt_us)` függvénnyel egyesíti a sikeres mintákat (alpha értéke 1/4), az `record_fail(now_ns)` exponenciális backoff segítségével hűtési állapotba lép, az `in_cooldown` pedig megmutatja, hogy a rendszer továbbra is hűtési állapotban van-e.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)`: az RTT p75-ös percentilisét 1,5-szeresével megszorozza, majd az eredményt az adott intervallumba korlátozza, és ezt használja az egyidejű kérések ellensúlyozó késleltetésének; minta hiányában a `fallback` értéket adja vissza.

### Kapcsolódó crate-ok

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): bináris olvasás/írás, valamint `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): a kategorizálási eredmények alapján választja ki a NAT-átütési stratégiát.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): szimulálja a 9 állapotú NAT-átjárót.
