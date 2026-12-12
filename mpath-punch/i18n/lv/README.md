# Ar izpildlaiku nesaistīta NAT caururbšanas koordinācija

`mpath-punch` atbildīgs par divu ceļu izveidi pēc NAT: apmainās ar abu pušu NAT veidiem un kandidātadresēm, izvēlas tiešās saites, konusa, simetriskās vai relēšanas stratēģiju un pēc sekmīgas pārbaudes nodod sesijai tieši izmantojamu saiti; ja UDP nav pieejams, var izmantot TCP vienlaicīgu atvēršanu.

Pats crate nesadarbojas ar socketiem un pulksteni; viss I/O notiek caur `PunchHost`, visi signāli tiek ievadīti caur `PunchSignal`, tāpēc viena un tā pati stratēģija var darboties gan reālajā `hio` izpildvidē [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), gan deterministiskajā simulatorā [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Izmantošana un saskarne

```rust
//! Demonstrē caururbšanas stratēģijas izvēli atbilstoši abu pušu NAT veidiem un pārbauda caururbšanas pārbaudes pakotnes.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Konusa NAT pret paredzamo simetrisko NAT izmanto simetriskās puses portu prognozi
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Pārbaudes pakotne ir fiksēti 32 baiti, ar magic un CRC32 kontroli
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Pretējā puse atbild ar Pong, izmantojot savu nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Pilnu kodu skatiet [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Stratēģijas izvēle

`select_punch_method(local, remote)` pārvērš abu pušu `NatType` par `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), pēc tam, izmantojot lēmuma tabulu, nosaka `PunchMethod`:

- `Direct`: abas puses atrodas publiskajā tīklā, izveido tiešu savienojumu.
- `Cone`: viena puse ir atvērta vai abas puses ir konusa tipa.
- `SymToCone`: konusa un simetriskā tipa kombinācija.
- `BothEasySym`: abas puses ir simetriskie NAT ar paredzamo soli.
- `TcpSimOpen`: izsaucejs, ja UDP ceļš nav pieejams, atsevišķi izvēlas `TcpPuncher`; lēmumu tabula šo vērtību neatgriež.
- `RelayOnly`: viena puse ir nezināma vai ar stingru simetriju, iespējama tikai relēšana.

### `PunchProfile` un kandidātadremes

`PunchProfile` satur `nat`, prognozes soli `stride`, konfliktu izšķiršanai izmantojamo `nonce` un līdz `MAX_CANDIDATE_CNT` `Candidate` elementiem. `Candidate` sastāv no `LinkAddr`, prioritātes un norādes, vai tā ir atstarotā adrese. Tiek īstenoti `Encode` / `Decode`, tāpēc to var tieši ievietot vadības ziņas lietderīgajā daļā.

### `PunchPacket`

Fiksētā 32 baitu pārbaudes pakotnē pēc magic un versijas secīgi seko `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` un `seq`; pēdējos 4 baitus aizpilda CRC32.

- `ping(session_token, sender_nonce, seq)` ģenerē pārbaudes ziņojumu.
- `pong(local_nonce)` ģenerē atbildi.
- `encode_to(buf)` ieraksta datus buferī un atgriež garumu.
- `decode_verify(pkt)` pārbauda garumu, magic, versiju un CRC32.

### `PunchCoordinator`

Pilnīgs vienas caururbšanas koordinācijas process:

- `negotiate(signal, local, req_id)` apmainās ar `PunchProfile`, pēc `nonce` lieluma nosaka `GlareRole` un atgriež attālās puses profilu, izvēlēto metodi un lomu.
- `run_strategy(peer_key, role, ctx, strategy)` izpilda stratēģiju, aizsargājot to ar atkāpšanās, melnā saraksta un simetriskās caururbšanas savstarpējās bloķēšanas mehānismiem, un atgriež `Vec<PunchedPath>`.

`resolve_glare` deterministiski izšķir vienlaicīgas sākuma konflikta. `PunchBackoff` eksponenciāli palielina atkāpšanās laiku atkarībā no neveiksmju skaita, `PunchBlacklist` pēc secīgām neveiksmei uz laiku bloķē pretējo pusi, bet `SymPunchLock` nodrošina, ka vienlaikus tiek izpildīta tikai viena smaga simetriskās caururbšanas operācija.

### Iebūvētās stratēģijas

- `ConePuncher`: pēc kandidātadremu apmaiņas abos virzienos nosūta pārbaudes ziņojumus; piemērots konusa NAT.
- `SymPuncher`: `sym_to_cone()` tiek izmantota konusa pret simetrisko pusi, bet `both_easy_sym()` — kad abas puses ir simetriskie NAT ar paredzamo soli; iekšēji izmanto `PortSpray`, lai nosūtītu pakotnes ap prognozētajiem portiem.
- `TcpPuncher`: izmanto vienu un to pašu vietējo portu TCP vienlaicīgai atvēršanai un pārbauda savienojumu.

Tās visas īsteno `PunchStrategy` un nodrošina `method`, `signal_range`, `initiate` un `respond`, ko izsauc `PunchCoordinator`.

### `PunchHost` un `PunchSignal`

`PunchHost` abstrahē I/O un pulksteni: bufere piešķiršana/atbrīvošana, UDP piesaiste, portu kopas piesaiste, TCP vienlaicīga atvēršana, miegs, pašreizējais laiks, atstarotās adreses un TTL iestatīšana. Reālās implementācijas ir `HioPunchHost` un `ObfsPunchHost` moduļā `mpath-hio`, bet simulācijas implementācija ir `SimPunchHost`.

`PunchSignal` prasa tikai `ControlMsg` sūtīšanu un saņemšanu. `CtlPunchSignal` var pielāgot jebkuru `mpath_ctl::ControlChannel` signāla kanālam.

### Saistītie crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT veidi un soļi.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): vadības ziņas un signāla kanāli.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): saites un adresu abstrakcijas.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Reāls socket hosta.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Deterministisks hosta un NAT simulācija.
