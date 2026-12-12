# Koordinacija NAT probijanja nezavisna od runtime okruženja

`mpath-punch` zadužena je za uspostavljanje dve putanje iza NAT-a: razmenjuje NAT tipove i kandidate adrese obe strane, bira strategiju direktnog, konusnog, simetričnog ili preusmerenog povezivanja, a nakon uspešne detekcije isporučuje putanje spremne za direktnu dodelu sesiji; kada UDP nije dostupan, može se preći na TCP istovremeno otvaranje.

Krate sam po sebi ne rukuje soketima ni satom, sav I/O se izvodi kroz `PunchHost`, sav signaling se ubrizgava kroz `PunchSignal`, pa isti skup strategija može da radi na stvarnom `hio` runtime okruženju [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ili u determinističkom simulatoru [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Korišćenje i interfejs

```rust
//! Demonstracija izbora strategije probijanja po NAT tipovima obe strane i validacije poruka detekcije.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Konusni NAT prema predvidljivom simetričnom NAT koristi predikciju porta na simetričnoj strani
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Paket za detekciju je fiksno 32 bajta, sa magic i CRC32 validacijom
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Druga strana odgovara Pong sa svojim nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Kompletan kod videti u [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Ibir strategije

`select_punch_method(local, remote)` redukuje `NatType` obe strane u `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), pa kroz tabelu odlučivanja dobija `PunchMethod`:

- `Direct`: obe strane su na javnoj mreži, direktno povezivanje.
- `Cone`: bilo koja strana je otvorena ili su obe konusne.
- `SymToCone`: kombinacija konusa i simetrije.
- `BothEasySym`: obe strane su simetrični NAT sa predvidljivim korakom.
- `TcpSimOpen`: pozivnik samostalno bira `TcpPuncher` kada UDP putanja nije dostupna; tabela odlučivanja ga ne vraća.
- `RelayOnly`: bilo koja strana je nepoznata ili teško simetrična, moguć je samo relej.

### `PunchProfile` i kandidate adrese

`PunchProfile` nosi `nat`, predvidjeni korak `stride`, `nonce` za rešavanje konflikata, i do `MAX_CANDIDATE_CNT` `Candidate` stavki. `Candidate` se sastoji od `LinkAddr`, prioriteta i oznake da li je refleksiona adresa. Implementira `Encode` / `Decode` i može se direktno staviti u opterećenje kontrolne poruke.

### `PunchPacket`

Fiksni paket detekcije od 32 bajta; nakon magic i verzije sledi redom `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`; poslednjih 4 bajta je CRC32.

- `ping(session_token, sender_nonce, seq)` generiše detekciju.
- `pong(local_nonce)` generiše odgovor.
- `encode_to(buf)` upisuje i vraća dužinu.
- `decode_verify(pkt)` validira dužinu, magic, verziju i CRC32.

### `PunchCoordinator`

Kompletan tok koordinacije jednog probijanja:

- `negotiate(signal, local, req_id)` razmenjuje `PunchProfile`, prema veličini `nonce` dobija `GlareRole`, i vraća udaljeni profil, izabranu metodu i ulogu.
- `run_strategy(peer_key, role, ctx, strategy)` izvršava strategiju pod zaštitom backoff mehanizma, crne liste i izmenične blokade za simetrično probijanje, vraća `Vec<PunchedPath>`.

`resolve_glare` je deterministička presuda o istovremenom iniciranju. `PunchBackoff` vrši eksponencijalni backoff prema broju neuspeha, `PunchBlacklist` privremeno blokira drugu stranu nakon serije neuspeha, `SymPunchLock` obezbeđuje da se u istom trenutku izvodi samo jedno teško simetrično probijanje.

### Ugrađene strategije

- `ConePuncher`: nakon razmene kandidate adrese šalje detekcije u oboje smerove, primenljiv na konusni NAT.
- `SymPuncher`: `sym_to_cone()` za konus prema simetričnom, `both_easy_sym()` za obe predvidljive simetrične; unutra koristi `PortSpray` za prskanje u okolini predviđenih portova.
- `TcpPuncher`: ponovo koristi isti lokalni port za TCP istovremeno otvaranje i verifikaciju konekcije.

Sve implementiraju `PunchStrategy`, obezbeđuju `method`, `signal_range`, `initiate` i `respond`, poziva ih `PunchCoordinator`.

### `PunchHost` i `PunchSignal`

`PunchHost` apstrahuje I/O i sat: alokacija/oporavak bafera, vezivanje UDP-a, vezivanje porta iz poola, TCP istovremeno otvaranje, spavanje, trenutno vreme, refleksiona adresa i podešavanje TTL. Stvarne implementacije videti u `HioPunchHost` i `ObfsPunchHost` u `mpath-hio`, simulacionu u `SimPunchHost`.

`PunchSignal` zahteva samo slanje i primanje `ControlMsg`. `CtlPunchSignal` može da adaptira bilo koji `mpath_ctl::ControlChannel` u signaling kanal.

### Povezane crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): NAT tipovi i koraci.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): kontrolne poruke i signaling kanali.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): apstrakcija putanje i adresa.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：прави socket хост.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：детерминистички хост и NAT симулација.
