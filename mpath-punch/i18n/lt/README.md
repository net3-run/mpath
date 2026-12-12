# Nuo vykdytuvės nepriklausus NAT grąžių kimo koordinavimas

`mpath-punch` atsakingas už dviejų maršrutų atidarymą po NAT: apsikeičia abiejų šalių NAT tipais ir kandidatiniais adresais, pasirenka tiesioginio, kūginio, simetrinio arba relininkų strategiją, o sėkmingai atlikus žondavimą perduoda sesijai tiesiogiai naudojamą kanalą; kai UDP nepasiekiamas, galima persijungti į TCP vienu metu atidaromą jungimą.

`crate` pats nesąveikauja su soketais ir laikrodžiu: visas I/O vykdomas per `PunchHost`, o visa signalizacija įterpiama per `PunchSignal`, todėl tą pačią strategiją galima naudoti tiek realioje `hio` vykdytuvėje – [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), tiek deterministiniame simuliatoriuje – [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Naudojimas ir sąsajos

```rust
//! Pavyzdys, kuriame pagal abiejų šalių NAT tipus pasirenkama grąžių kimo strategija ir patikrinami žondavimo pranešimai.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Kūginiam NAT prieš nuspėjamą simetrinį NAT taikomas simetrinės pusės lankų prognozavimas
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Žondavimo paketas standartinio 32 baitų dydžio, su magic ir CRC32 patikra
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Kita šalis atsako Pong, nurodydama savo nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Visą kodą žr. [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Strategijos pasirinkimas

`select_punch_method(local, remote)` abiejų šalių `NatType` sujungia į `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), o tada pagal sprendimų lentelę gaunamas `PunchMethod`:

- `Direct`: abi šalys viešajame internete – jungiamos tiesiogiai.
- `Cone`: bent viena šalis atvira arba abi kūginės.
- `SymToCone`: kūginio ir simetrinio NAT derinys.
- `BothEasySym`: abi šalys turi simetrinį NAT su nuspėjamu žingsniu.
- `TcpSimOpen`: kviečiantysis pats pasirenka `TcpPuncher`, kai UDP kelias nepasiekiamas; sprendimų lentelė jo negrąžina.
- `RelayOnly`: bent viena šalis nežinoma arba turi sunkiai nuspėjamą simetrinį NAT – tinka tik relininkavimas.

### `PunchProfile` ir kandidatiniai adresai

`PunchProfile` neša `nat`, prognozuojamą žingsnį `stride`, konfliktams spręsti naudojamą `nonce` ir ne daugiau kaip `MAX_CANDIDATE_CNT` `Candidate`. Kiekvienas `Candidate` sudarytas iš `LinkAddr`, prioriteto ir žymos, ar tai atspindėtas adresas. Implementuoja `Encode` / `Decode`, todėl jį galima tiesiogiai įterpti į valdymo pranešimo naudingąją apkrovą.

### `PunchPacket`

Standartinis 32 baitų žondavimo paketas: po magic ir versijos laukų iš eilės eina `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`; paskutiniai 4 baitai – CRC32.

- `ping(session_token, sender_nonce, seq)` sugeneruoja žondavimo pranešimą.
- `pong(local_nonce)` sugeneruoja atsaką.
- `encode_to(buf)` įrašo duomenis ir grąžina įrašytų baitų skaičių.
- `decode_verify(pkt)` patikrina ilgį, magic, versiją ir CRC32.

### `PunchCoordinator`

Pilnas vieno grąžių kimo koordinavimo procesas:

- `negotiate(signal, local, req_id)` apsikeičia `PunchProfile`, pagal `nonce` dydį nustato `GlareRole` ir grąžina nuotolinį profilį, pasirinktą metodą ir vaidmenį.
- `run_strategy(peer_key, role, ctx, strategy)` vykdo strategiją apsaugos nuošalinimo, juodojo sąrašo ir simetrinio grąžių kimo tarpusavio blokavimo mechanizmais, grąžina `Vec<PunchedPath>`.

`resolve_glare` – deterministinis vienu metu inicijuojamo konflikto sprendimas. `PunchBackoff` eksponentiškai didina pauzę pagal nesėkmių skaičių, `PunchBlacklist` po kelių iš eilės pasiekta nesėkmių laikinai užblokuoja kitą šalį, o `SymPunchLock` užtikrina, kad vienu metu vykdoma tik viena intensyvi simetrinio grąžių kimo operacija.

### Įdiegtos strategijos

- `ConePuncher`: apsikeitus kandidatiniais adresais abiem kryptimis siunčia žondavimo pranešimus; tinka kūginiams NAT.
- `SymPuncher`: `sym_to_cone()` – kūginiam NAT prieš simetrinį, `both_easy_sym()` – kai abi šalys turi simetrinį NAT su nuspėjamu žingsniu; viduje naudojamas `PortSpray`, siuntantis bandymus aplink prognozuojamą lanką.
- `TcpPuncher`: naudojant tą patį vietinį lanką atlieka TCP vienu metu atidaromą jungimą ir patikrina ryšį.

Visos jos implementuoja `PunchStrategy` ir pateikia `method`, `signal_range`, `initiate` bei `respond`; jas kviečia `PunchCoordinator`.

### `PunchHost` ir `PunchSignal`

`PunchHost` abstrahuoja I/O ir laikrodį: skiria ir atleidžia buferius, susieja UDP, susieja lankų baseiną, atlieka TCP vienu metu atidaromą jungimą, vykdo miego režimą, gauna dabartinį laiką, nustato atspindėtus adresus ir TTL. Realios implementacijos – `mpath-hio` modulyje: `HioPunchHost` ir `ObfsPunchHost`; simuliatoriaus implementacija – `SimPunchHost`.

`PunchSignal` tik reikalauja siųsti ir priimti `ControlMsg`. `CtlPunchSignal` gali bet kurį `mpath_ctl::ControlChannel` pritaikyti kaip signalizacijos kanalą.

### Susiję crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT tipai ir žingsniai.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): valdymo pranešimai ir signalizacijos kanalai.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ryšių ir adresų abstrakcijos.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): tikrasis socketo prieglobstis.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): deterministinis prieglobstis ir NAT modeliavimas.
