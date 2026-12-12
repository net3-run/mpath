# Futásidő-független NAT-lyukasztási koordináció

`mpath-punch` feladata, hogy a NAT mögött összekapcsolja a két útvonalat: kicseréli a két fél NAT-típusát és jelölt címeit, kiválasztja a közvetlen, kúpszerű, szimmetrikus vagy relés stratégiát, az észlelés sikere után pedig átadja a munkamenetnek közvetlenül használható kapcsolatot; ha az UDP nem érhető el, TCP egyszerre megnyitására is válthat.

A crate maga nem érint socketeket és órákat; minden I/O-t a `PunchHost`, minden jelzést a `PunchSignal` biztosít. Így ugyanaz a stratégia futtatható a valódi `hio` futtatókörnyezetű [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)-n, valamint a determinisztikus szimulátoros [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) rendszerben is.

## Használat és interfészek

```rust
//! Bemutatja, hogyan választja a NAT-áttörés-stratégiát a két fél NAT-típusa alapján, és hogyan ellenőrzi az áttörési észlelési csomagokat.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // A kúpszerű NAT előre jelezhető szimmetrikus NAT esetén a szimmetrikus oldal portját használja előrejelzésre
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Az észlelési csomag rögzített, 32 bájt, magic-értékkel és CRC32-ellenőrzéssel
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // A másik fél a saját nonce-jával válaszol Pong-üzenettel
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

A teljes kód az [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) fájlban található.

### Stratégia-választás

A `select_punch_method(local, remote)` a két fél `NatType` értékét `UdpNatClass`-szá (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) alakítja, majd a döntéstábla alapján `PunchMethod`-t határoz meg:

- `Direct`: mindkét fél nyilvános hálózaton van, közvetlen csatlakozás.
- `Cone`: az egyik fél nyitott NAT-tal rendelkezik, vagy mindkettő kúpszerű.
- `SymToCone`: kúpszerű és szimmetrikus NAT kombinációja.
- `BothEasySym`: mindkét fél előre jelezhető lépésközzel rendelkező szimmetrikus NAT-tal.
- `TcpSimOpen`: ha az UDP-útvonal nem érhető el, a hívó fél külön `TcpPuncher`-t választ; a döntéstábla ezt nem adja vissza.
- `RelayOnly`: ha az egyik fél ismeretlen vagy nehéz szimmetrikus, csak relén keresztül történhet.

### `PunchProfile` és jelölt címek

A `PunchProfile` tartalmazza a `nat`-t, az előrejelzési lépéskövet (`stride`), a ütközés-eldöntéshez használt `nonce`-ot, valamint legfeljebb `MAX_CANDIDATE_CNT` darab `Candidate`-t. A `Candidate` egy `LinkAddr`, prioritás és egy jelzés (reflektált cím vagy sem) alkotta. Megvalósítja az `Encode` / `Decode` műveleteket, így közvetlenül beilleszthető a vezérlőüzenet terhelésébe.

### `PunchPacket`

A rögzített, 32 bájtos észlelési csomag a magic és a verzió után sorban a `kind` (`Ping` / `Pong`), a `flag`, a `session_token`, a `sender_nonce` és a `seq` értékeket tartalmazza; a végén 4 bájt CRC32-ellenőrzés következik.

- A `ping(session_token, sender_nonce, seq)` észlelési üzenetet generál.
- A `pong(local_nonce)` válaszüzenetet generál.
- Az `encode_to(buf)` beírja a bufferbe, és visszaadja a hosszúságot.
- A `decode_verify(pkt)` ellenőrzi a hosszúságot, a magic-értéket, a verziót és a CRC32-ellenőrzést.

### `PunchCoordinator`

Egy NAT-áttörés összehangolásának teljes folyamata:

- A `negotiate(signal, local, req_id)` kicseréli a `PunchProfile` elemeket, a `nonce` értéke alapján meghatározza a `GlareRole`-t, majd visszaadja a távoli profilt, a kiválasztott módszert és a szerepet.
- A `run_strategy(peer_key, role, ctx, strategy)` a visszakozás, a tiltólista és a szimmetrikus áttörés kölcsönös kizáró zárlatai védelme alatt hajtja végre a stratégiát, és `Vec<PunchedPath>`-t ad vissza.

A `resolve_glare` determinisztikus egyszerre indítási eldöntés. A `PunchBackoff` a sikertelenségek számának megfelelően exponenciálisan növeli a visszakozási időt, a `PunchBlacklist` a folyamatos sikertelenségek után ideiglenesen letiltja a másik felet, a `SymPunchLock` pedig biztosítja, hogy egy időben csak egyetlen nehéz szimmetrikus áttörés fusson.

### Beépített stratégiák

- `ConePuncher`: a jelölt címek kicserélése után mindkét irányban küld észleléseket; kúpszerű NAT esetén alkalmas.
- `SymPuncher`: a `sym_to_cone()` kúpszerű és szimmetrikus NAT közötti kapcsolathoz, a `both_easy_sym()` pedig két előre jelezhető szimmetrikus NAT esetén; belülről a `PortSpray` segítségével szór portokat az előre jelzett portok közelében.
- `TcpPuncher`: ugyanazt a helyi portot használja újra TCP egyszerre megnyitáshoz, és ellenőrzi a kapcsolatot.

Mindegyik megvalósítja a `PunchStrategy`-t, és biztosítja a `method`, `signal_range`, `initiate` és `respond` műveleteket, amelyeket a `PunchCoordinator` hív meg.

### `PunchHost` és `PunchSignal`

A `PunchHost` az I/O-t és az órát teszi elvonatkoztatottá: puffereket rendel és szabadít fel, UDP-t és portkertet köt, TCP egyszerre megnyitást végez, alvást indít, lekérdezi az aktuális időt, valamint kezeli a reflektált címeket és a TTL-beállításokat. A valódi megvalósítások: a `mpath-hio` `HioPunchHost` és `ObfsPunchHost`; a szimulációs megvalósítás: a `SimPunchHost`.

A `PunchSignal` csak `ControlMsg` üzenetek küldését és fogadását követeli meg. A `CtlPunchSignal` bármely `mpath_ctl::ControlChannel` példányt jelzési csatornává alakíthat.

### Kapcsolódó crate-ok

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-típusok és lépésközzök.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): vezérlőüzenetek és jelzési csatornák.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): kapcsolati és cím-elvonatkoztatások.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Valódi socket gazdagép.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Determinisztikus gazdagép és NAT-szimuláció.
