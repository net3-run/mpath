# NAT-trawling-koördinering wat nie van die uitvoeringstyd afhanklik is nie

`mpath-punch` is verantwoordelik om twee paaie ná NAT oop te trek: dit ruil albei partye se NAT-tipes en kandidaatadresse uit, kies ’n regstreekse, kegelformige, simmetriese of relaisskema, en lewer ná suksesvolle opsporing die skakel wat direk aan die sessie oorgedra kan word; wanneer UDP nie beskikbaar is nie, kan TCP ook gebruik word vir gelyktydige oopmaak.

Die crate self raak nie sokkels of die klok aan nie; alle I/O loop deur `PunchHost` en alle seinvoering word deur `PunchSignal` ingevoer. Daarom kan dieselfde skema sowel in die werklike `hio`-uitvoeringstyd [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) as in die deterministiese simulator [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) uitgevoer word.

## Gebruik en koppelvlakke

```rust
//! Toon hoe om ’n trawlskema volgens albei partye se NAT-tipes te kies en trawlopsporingspakkette te verifieer.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Kegelformige NAT gebruik voorspelling van die simmetriese kant se poort wanneer dit teen voorspelbare simmetriese NAT werk.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Opsporingspakkette is vaste 32 grepe en bevat ’n magic-waarde en CRC32-verifikasie.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Die teenoorgestelde kant antwoord met sy eie nonce in ’n Pong.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Die volledige kode is beskikbaar by [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Skemakeuse

`select_punch_method(local, remote)` vertaal albei partye se `NatType` na `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) en raadpleeg dan die besluitnemings tabel om `PunchMethod` te bepaal:

- `Direct`: Albei partye is op die openbare netwerk; verbind regstreeks.
- `Cone`: Een kant is oop of albei kante is kegelformig.
- `SymToCone`: ’n Kombinasie van kegelformig en simmetries.
- `BothEasySym`: Albei partye het simmetriese NAT met voorspelbare stapgroottes.
- `TcpSimOpen`: Die aanroeper kies afsonderlik `TcpPuncher` wanneer die UDP-pad nie beskikbaar is nie; die besluitnemings tabel gee dit nie terug nie.
- `RelayOnly`: Een kant is onbekend of hard simmetries; slegs relais is moontlik.

### `PunchProfile` en kandidaatadresse

`PunchProfile` dra `nat`, die voorspelde stapgrootte `stride`, die `nonce` wat vir konflikbeslegting gebruik word, en hoogstens `MAX_CANDIDATE_CNT` `Candidate`-inskrywings. `Candidate` bestaan uit `LinkAddr`, prioriteit en ’n aanduiding of dit ’n gereflekteerde adres is. Dit implementeer `Encode` / `Decode` en kan direk in die lading van beheerboodskappe geplaas word.

### `PunchPacket`

Die vaste 32-greep-opsporingspakket bevat ná die magic-waarde en weergawe, in volgorde, `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` en `seq`; die laaste 4 grepe is CRC32.

- `ping(session_token, sender_nonce, seq)` genereer ’n opsporing.
- `pong(local_nonce)` genereer ’n antwoord.
- `encode_to(buf)` skryf die data en gee die lengte terug.
- `decode_verify(pkt)` verifieer die lengte, magic-waarde, weergawe en CRC32.

### `PunchCoordinator`

Die volledige proses om een trawling te koördineer:

- `negotiate(signal, local, req_id)` ruil `PunchProfile`-inligting uit, bepaal `GlareRole` volgens die grootte van die `nonce` en gee die eksterne profiel, die gekose skema en die rol terug.
- `run_strategy(peer_key, role, ctx, strategy)` voer die skema uit onder die beskerming van terugtrektyd, swartlyste en die wedersydse uitsluitingsvergrendeling vir simmetriese trawling, en gee `Vec<PunchedPath>` terug.

`resolve_glare` voer deterministies en gelyktydig die beslegting uit. `PunchBackoff` gebruik eksponensiële terugtrekking volgens die aantal mislukkinge, `PunchBlacklist` blokkeer die teenoorgestelde kant tydelik ná opeenvolgende mislukkinge, en `SymPunchLock` verseker dat slegs een swaar simmetriese trawling op enige gegewe tyd uitgevoer word.

### Ingeboude skemas

- `ConePuncher`: Ruil kandidaatadresse uit en stuur opsporings in albei rigtings; geskik vir kegelformige NAT.
- `SymPuncher`: `sym_to_cone()` word gebruik wanneer kegelformig teen simmetries werk, en `both_easy_sym()` wanneer albei kante voorspelbaar simmetries is; binne-in gebruik dit `PortSpray` om naby die voorspelde poorte te spuit.
- `TcpPuncher`: Hergebruik dieselfde plaaslike poort vir TCP-gelyktydige oopmaak en verifieer die verbinding.

Hulle almal implementeer `PunchStrategy` en verskaf `method`, `signal_range`, `initiate` en `respond`, wat deur `PunchCoordinator` aangeroep word.

### `PunchHost` en `PunchSignal`

`PunchHost` abstraheer I/O en die klok: dit ken buffers toe en haal hulle terug, bind UDP, bind ’n poortpoel, voer TCP-gelyktydige oopmaak uit, laat die uitvoering slaap, verkry die huidige tyd, hanteer gereflekteerde adresse en stel TTL’s in. Werklike implementerings is `HioPunchHost` en `ObfsPunchHost` in `mpath-hio`; die simulasiimplementering is `SimPunchHost`.

`PunchSignal` vereis slegs dat `ControlMsg`-boodskappe gestuur en ontvang word. `CtlPunchSignal` kan enige `mpath_ctl::ControlChannel` as ’n seinkanaal aanpas.

### Verwante crates

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-tipes en stapgroottes.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Beheerboodskappe en seinkanale.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Skakel- en adresabstraksies.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Werklike sokkelgasheer.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Deterministiese gasheer en NAT-simulasie.
