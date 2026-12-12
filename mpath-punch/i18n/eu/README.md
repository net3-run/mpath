# Exekuzio-denborarekin lotu gabeko NAT traversalko koordinazioa

`mpath-punch` modulua NATren atzean bi bideak konektatzeko arduratzen da: bi aldeek beren NAT motak eta helbide hautagaiak trukatzen dituzte, zuzeneko, maila-kono, simetriko edo erle estrategia aukeratzen dute, eta detekzioa arrakastatsua izan ondoren saioak zuzenean erabil ditzakeen lotura entregatzen dute; UDP erabilgarri ez denean, TCP bidezko ireketa paraleloa ere erabil daiteke.

`crate`ak ez du sokettekin edo erlojuarekin zuzenean jarduten: I/O guztia `PunchHost` bidez egiten da, eta seinaleztapen guztia `PunchSignal` bidez injektatzen da. Horregatik, estrategia bera exekuta daiteke benetako `hio` exekuzio-ingurunean dagoen [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) sisteman, baita [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) simulagailu deterministan ere.

## Erabilera eta interfazeak

```rust
//! Bi aldeetako NAT moten arabera traversalko estrategia aukeratzen duen eta detekzio-paketeak egiaztatzen dituen adibidea.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Maila-kono motako NATek NAT simetriko aurreikusgarrien aurka simetria-aldeko portuaren aurreikuspena erabiltzen dute.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Detekzio-paketeak 32 byteko luzera finkoa du, magic zenbakia eta CRC32 egiaztapena barne.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Urrutiko aldeak bere noncearekin Pong erantzuna bidaltzen du.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Kode osoa [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) fitxategian dago.

### Estrategia-aukeraketa

`select_punch_method(local, remote)` funtzioak bi aldeetako `NatType` motak `UdpNatClass` motara mapatzen ditu (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), eta, ondoren, erabaki-taula kontsultatuz `PunchMethod` bat lortzen du:

- `Direct`: bi aldeak Internet publikoan daude; zuzenean konektatzen dira.
- `Cone`: aldeetako bat irekia denean, edo biak maila-kono motakoak direnean.
- `SymToCone`: maila-kono motako NAT baten eta NAT simetriko baten konbinazioa.
- `BothEasySym`: bi aldeek urrats aurreikusgarriko NAT simetrikoak dituzte.
- `TcpSimOpen`: deitzaileak `TcpPuncher` bat aukeratu behar du UDP bidea erabilgarri ez denean; erabaki-taulak ez du estrategia hau itzultzen.
- `RelayOnly`: aldeetako bat ezezaguna edo NAT simetriko gogorra denean, erlearen bidez baino ezin da jardun.

### `PunchProfile` eta helbide hautagaiak

`PunchProfile` motak `nat` informazioa, aurreikuspen-urratsa den `stride`, gatazkak ebazteko erabiltzen den `nonce` eta gehienez `MAX_CANDIDATE_CNT` `Candidate` elementu daramatzat. `Candidate` bakoitza `LinkAddr` batez, lehentasun batez eta helbidea islapen-helbidea den ala ez adierazten duen balio batez osatuta dago. `Encode` eta `Decode` inplementatzen ditu, eta zuzenean sar daiteke kontrol-mezuaren gorputzean.

### `PunchPacket`

32 byteko luzera finkoa duen detekzio-paketeak honako hauek ditu, magic eta bertsioaren ondoren: `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` eta `seq`; azken 4 byteak CRC32 bat dira.

- `ping(session_token, sender_nonce, seq)` funtzioak detekzio-pakete bat sortzen du.
- `pong(local_nonce)` funtzioak erantzun-pakete bat sortzen du.
- `encode_to(buf)` funtzioak datuak buferrira idazten ditu eta idatzitako luzera itzultzen du.
- `decode_verify(pkt)` funtzioak luzera, magic zenbakia, bertsioa eta CRC32 egiaztatzen ditu.

### `PunchCoordinator`

Traversal bat koordinatzeko prozesu osoa:

- `negotiate(signal, local, req_id)` funtzioak `PunchProfile` elementuak trukatzen ditu, `nonce`en balioen arabera `GlareRole` zehazten du, eta urrutiko profilea, aukeratutako estrategia eta rola itzultzen ditu.
- `run_strategy(peer_key, role, ctx, strategy)` funtzioak estrategia exekutatzen du atzerapen-mekanismoaren, beltz-listaren eta traversalko simetrikoen elkarrekiko baztertze-lokearen babespean, eta `Vec<PunchedPath>` bat itzultzen du.

`resolve_glare` funtzioak determinista den gatazka-ebazpena aldi berean abiarazten du. `PunchBackoff` mekanismoak atzerapen esponentziala egiten du huts egiten den bakoitzean; `PunchBlacklist` mekanismoak urrutiko aldea aldi baterako blokeatzen du huts egite jarraituen ondoren; eta `SymPunchLock` mekanismoak bermatzen du une jakin batean traversalko simetriko astun bakarra exekutatzen dela.

### Barneko estrategiak

- `ConePuncher`: helbide hautagaiak trukatutakoan, bi noranzkoetan bidaltzen ditu detekzio-paketeak; NAT maila-konoetarako egokia da.
- `SymPuncher`: `sym_to_cone()` funtzioa maila-kono motako NAT batetik NAT simetriko batera konektatzeko erabiltzen da, eta `both_easy_sym()` funtzioa bi aldeek urrats aurreikusgarriko NAT simetrikoak dituztenean; barrutik `PortSpray` erabiltzen du aurreikusitako portuen inguruan portuak probatzeko.
- `TcpPuncher`: bertako portu bera berrerabiltzen du TCP bidezko ireketa paraleloa egiteko eta konexioa egiaztatzeko.

Guztiek `PunchStrategy` inplementatzen dute, eta `method`, `signal_range`, `initiate` eta `respond` eskaintzen dituzte; `PunchCoordinator`-k deitzen ditu.

### `PunchHost` eta `PunchSignal`

`PunchHost` abstrakzioak I/Oa eta erlojua biltzen ditu: buferak esleitu eta askatzen ditu, UDP lotzen du, portu-pool bat lotzen du, TCP bidezko ireketa paraleloa egiten du, lo egiten du, uneko ordua ematen du, islapen-helbideak eta TTL balioak konfiguratzeko aukera ematen du. Benetako inplementazioak `mpath-hio`ko `HioPunchHost` eta `ObfsPunchHost` dira; simulazio-inplementazioa, berriz, `SimPunchHost` da.

`PunchSignal` abstrakzioak `ControlMsg` mezuak bidaltzeko eta jasotzeko gaitasuna baino ez du eskatzen. `CtlPunchSignal`-ek edozein `mpath_ctl::ControlChannel` adaptatu dezake seinaleztapen-kanal gisa.

### Lotutako crate-ak

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT motak eta urrats-balioak.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): kontrol-mezuak eta seinaleztapen-kanalak.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): loturen eta helbideen abstrakzioak.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：socket benetako ostalaria.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：ostalari determinista eta NAT simulazioa.
