# Runtime'ist sõltumatu NAT-i läbimurde koordineerimine

`mpath-punch` vastutab NAT-i järgse kahe tee avamise eest: vahetab osapoolte NAT-i tüüpe ja kandidaat-aadresse, valib otseühenduse, koonuse-, sümmeetrilise või reléstrateegia ning edastab edukat avastamist järgnevale seansile otse kasutatava lingi; kui UDP ei ole saadaval, võib kasutada TCP samaaegset avamist.

Kraat ise ei puuduta sokette ega kella; kogu sisend-väljund toimub läbi `PunchHost` ja kogu signaalimine süstitakse läbi `PunchSignal`. Seetõttu saab sama strateegiat käitada nii tegelikus `hio`-käitumiskaasas asuvas [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) kui ka deterministlikus simulaatoris [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Kasutamine ja liidesed

```rust
//! Näitab, kuidas valida läbimurdestrateegia osapoolte NAT-i tüüpide põhjal ja kontrollida läbimurde avastussõnumeid.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Koonus-NAT-i puhul kasutatakse prognoositava sümmeetrilise NAT-i puhul sümmeetrilise poole porta ennustamist
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Avastuspakett on fikseeritud 32 baiti suurusega ning sisaldab magic-koodi ja CRC32-kontrollsummat
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Vastaspool vastab oma nonce'iga Pong-sõnumiga
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Täielik kood on saadaval aadressilt [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Strateegia valik

`select_punch_method(local, remote)` teisendab osapoolte `NatType` väärtused `UdpNatClass`-iks (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) ja otsib seejärel otsustabelist vastava `PunchMethod`:

- `Direct`: mõlemad osapooled asuvad avalikus võrgus, luuakse otseühendus.
- `Cone`: üks pool on avatud või mõlemad on koonus-NAT-id.
- `SymToCone`: koonus- ja sümmeetrilise NAT-i kombinatsioon.
- `BothEasySym`: mõlemad osapooled on prognoositava sammuga sümmeetrilised NAT-id.
- `TcpSimOpen`: kutsuja valib UDP-tee mittesaadavuse korral eraldi `TcpPuncher`-i; otsustabel seda väärtust ei tagasta.
- `RelayOnly`: üks pool on tundmatu või tegemist on raske sümmeetrilise NAT-iga, ainult relé.

### `PunchProfile` ja kandidaat-aadressid

`PunchProfile` kannab endas `nat`-i, prognoositud sammu `stride`, konfliktide lahendamiseks kasutatavat `nonce`-i ning kuni `MAX_CANDIDATE_CNT` `Candidate`-it. `Candidate` koosneb `LinkAddr`-ist, prioriteedist ja märgist, kas tegemist on peegeldus-aadressiga. Rakendab `Encode` / `Decode`, mistõttu saab selle otse kontrollsõnumi kasuliku koormana kasutada.

### `PunchPacket`

Fikseeritud 32-baidine avastuspakett sisaldab pärast magic-koodi ja versiooni järjestikku `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`; lõpus on 4 baiti CRC32-kontrollsummat.

- `ping(session_token, sender_nonce, seq)` genereerib avastussõnumi.
- `pong(local_nonce)` genereerib vastuse.
- `encode_to(buf)` kirjutab andmed puhvrisse ja tagastab pikkuse.
- `decode_verify(pkt)` kontrollib pikkust, magic-koodi, versiooni ja CRC32-kontrollsummat.

### `PunchCoordinator`

Läbimurde koordineerimise täielik protsess:

- `negotiate(signal, local, req_id)` vahetab `PunchProfile`-id, määrab `nonce`-i suuruse põhjal `GlareRole` ning tagastab kaugema poole profiili, valitud meetodi ja rolli.
- `run_strategy(peer_key, role, ctx, strategy)` täidab strateegia taganemise, musta nimekirja ja sümmeetrilise läbimurde vastastikuse lukustuse kaitse all ning tagastab `Vec<PunchedPath>`.

`resolve_glare` algatab deterministlikult mõlema poole samalaadse algatuse lahendamise. `PunchBackoff` suurendab taganemisaega eksponentsiaalselt ebaõnnestumiste arvu kasvades, `PunchBlacklist` blokeerib järjestikuste ebaõnnestumiste korral vastaspoole ajutiselt ning `SymPunchLock` tagab, et samal ajal käivitatakse ainult üks raske sümmeetriline läbimurre.

### Sisemised strateegiad

- `ConePuncher`: vahetab kandidaat-aadresse ja saadab mõlemas suunas avastussõnumeid; sobib koonus-NAT-idele.
- `SymPuncher`: `sym_to_cone()` kasutatakse koonus-NAT-i ja sümmeetrilise NAT-i kombinatsiooni puhul ning `both_easy_sym()` mõlema poole prognooitava sümmeetrilise NAT-i puhul; sisemiselt kasutab `PortSpray`-i prognoositud porta ümbruses pakettide saatmiseks.
- `TcpPuncher`: kasutab sama kohalikku porti TCP samaaegseks avamiseks ja ühenduse kontrollimiseks.

Kõik need rakendavad `PunchStrategy` ning pakuvad `method`, `signal_range`, `initiate` ja `respond`, mida `PunchCoordinator` kutsub.

### `PunchHost` ja `PunchSignal`

`PunchHost` abstrakteerib sisend-väljundi ja kella: eraldab/vabastab puhvrid, sidub UDP, sidub portide basseinid, teostab TCP samaaegset avamist, magab, hankib praeguse aja, peegeldus-aadressi ja seadistab TTL-i. Tegelased rakendused on `mpath-hio` moodulis asuvad `HioPunchHost` ja `ObfsPunchHost`, simuleeritud rakendus on `SimPunchHost`.

`PunchSignal` nõuab ainult `ControlMsg`-ide saatmist ja vastuvõtmist. `CtlPunchSignal` suudab mis tahes `mpath_ctl::ControlChannel`-i kohandada signaalikanaliks.

### Seotud kraadid

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT-i tüübid ja sammud.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): kontrollsõnumid ja signaalikanalid.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): lingi- ja aadressiabstraktsioonid.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Reaalse soketi host.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Deterministlik host ja NAT-i simulatsioon.
