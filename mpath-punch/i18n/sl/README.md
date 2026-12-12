# Usklajevanje prebijanja NAT, neodvisno od okolja

`mpath-punch` odgovarja za prebijanje dveh poti skozi NAT: izmenjavo NAT tipov in kandidatnih naslovov med obema strankama, izbor strategije (neposredna, stožčeva, simetrična ali posredujoča) ter predajo povezave, ki jo seji omogoči neposredno uporabo; ko UDP ni na voljo, se lahko namesto tega uporabi TCP hkratno odpiranje.

Crate sama ne dotika soketov niti ur, ves I/O poteka prek `PunchHost`, ves signalizacijski promet prek `PunchSignal`, zato isti nabor strategij lahko deluje na pravem `hio` okolju [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ter v determinističnem simulatorju [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Uporaba in vmesniki

```rust
//! Demonstracija izbire strategije prebijanja glede na NAT tip obeh strank in preverjanje preizkusnih sporočil za prebijanje.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Stožčev NAT proti napovedljivemu simetričnemu NAT uporablja napoved porte na simetrični strani
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Preizkusni paket je fiksen na 32 bajtov, z magic in CRC32 preverbo
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Nasprotna stran odgovori Pong s svojim nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Celoten kod glejte v [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Izbor strategije

`select_punch_method(local, remote)` zloži NAT tipa obeh strank (`NatType`) v `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), nato z odločitveno tabelo dobi `PunchMethod`:

- `Direct`: Obe stranki sta na javnem omrežju, neposredna povezava.
- `Cone`: Ena stran je odprta ali pa sta obe stožčevi.
- `SymToCone`: Kombinacija stožčevega in simetričnega.
- `BothEasySym`: Obe stranki sta simetrična NAT z napovedljivim korakom.
- `TcpSimOpen`: Kličujoča stran ločno izbere `TcpPuncher`, ko UDP pot ni na voljo; odločitvena tabela ga ne vrne.
- `RelayOnly`: Ena stran je neznana ali trdo simetrična, mogoče le posredovanje.

### `PunchProfile` in kandidatni naslovi

`PunchProfile` vsebuje `nat`, napovedni korak `stride`, `nonce` za razreševanje konfliktov ter največ `MAX_CANDIDATE_CNT` kosov `Candidate`. `Candidate` sestavljajo `LinkAddr`, prednost in ali gre za refleksivni naslov. Implementira `Encode` / `Decode`, kar omogoča neposredno vstavitev v obremenilo kontrolnega sporočila.

### `PunchPacket`

Fiksen 32-bajtni preizkusni paket, za magic in različico sledijo `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, zadnjih 4 bajti je CRC32.

- `ping(session_token, sender_nonce, seq)` ustvari preizkus.
- `pong(local_nonce)` ustvari odgovor.
- `encode_to(buf)` zapiše in vrne dolžino.
- `decode_verify(pkt)` preveri dolžino, magic, različico in CRC32.

### `PunchCoordinator`

Celoten tok za usklajevanje enega prebijanja:

- `negotiate(signal, local, req_id)` izmenja `PunchProfile`, po velikosti `nonce` določi `GlareRole` in vrne oddaljeni profil, izbrano strategijo in vlogo.
- `run_strategy(peer_key, role, ctx, strategy)` izvede strategijo pod zaščito odložičenja, črne sezname in medsejnega izključevanja simetričnega prebijanja, vrne `Vec<PunchedPath>`.

`resolve_glare` je deterministično razreševanje sočasne inicializacije. `PunchBackoff` po številu neuspehov eksponentno odlaža, `PunchBlacklist` po zaporednih neuspehih začasno prepove nasprotno stran, `SymPunchLock` zagotovi, da se hkrati izvaja samo eno težko simetrično prebijanje.

### Vgrajene strategije

- `ConePuncher`: Po izmenjavi kandidatnih naslovov pošilja preizkuse v obeh smereh, primeren za stožčev NAT.
- `SymPuncher`: `sym_to_cone()` za stožčev proti simetričnemu, `both_easy_sym()` za obe napovedljivi simetrični; notranje z `PortSpray` razpršuje okoli napovedanih porta.
- `TcpPuncher`: Ponovno uporabi isti lokalni port za TCP hkratno odpiranje in preveri povezavo.

Vse implementirajo `PunchStrategy`, zagotavljajo `method`, `signal_range`, `initiate` in `respond`, pokliče jih `PunchCoordinator`.

### `PunchHost` in `PunchSignal`

`PunchHost` abstrahira I/O in uro: dodelitev in odpuščanje vmesnišč, vezava UDP, vezava portovskega bazena, TCP hkratno odpiranje, spanje, trenutni čas, refleksivni naslovi in nastavitev TTL. Prava implementacija glejte `HioPunchHost` in `ObfsPunchHost` v `mpath-hio`, simulirana implementacija glejte `SimPunchHost`.

`PunchSignal` zahteva le pošiljanje in prejemanje `ControlMsg`. `CtlPunchSignal` lahko prilagodi poljubno `mpath_ctl::ControlChannel` v signalizacijski kanal.

### Povezani crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT tipi in koraki.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): Kontrolna sporočila in signalizacijski kanali.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstrakcije povezave in naslova.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：resnični gost za socket.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：deterministični gost in simulacija NAT-a.
