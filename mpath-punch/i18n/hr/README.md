# Koordinacija NAT punchinga neovisna o vremenu izvršavanja

`mpath-punch` zadužen je za uspostavljanje veze između dviju putanja nakon NAT-a: razmjenjuje NAT tipove i kandidatske adrese obje strane, odabire strategiju izravne veze, konusnog NAT-a, simetričnog NAT-a ili releja te, nakon uspješnog ispitivanja, predaje poveznicu koja se izravno može upotrijebiti u sesiji; kada UDP nije dostupan, može se istodobno pokušati otvoriti i TCP.

Sam crate ne pristupa soketima ni satu; sav I/O odvija se putem `PunchHost`, a sva signalizacija ubrizgava se putem `PunchSignal`. Stoga se isti skup strategija može pokrenuti u stvarnom `hio` okruženju [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), ali i u determinističkom simulatoru [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Upotreba i sučelja

```rust
//! Primjer odabira strategije punchinga na temelju NAT tipova obje strane i provjere poruka za ispitivanje punchinga.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Za predvidljivi simetrični NAT konusni NAT koristi predviđanje portova simetrične strane
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Ispitni paket stalno iznosi 32 bajta i sadržava magic te CRC32 provjeru
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Druga strana odgovara Pongom sa svojim nonceom
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Cijeli kod nalazi se u [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Odabir strategije

`select_punch_method(local, remote)` pretvara `NatType` obje strane u `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), a zatim iz tablice odluka dobiva `PunchMethod`:

- `Direct`: obje su strane na javnoj mreži, pa se povezuju izravno.
- `Cone`: jedna je strana otvorenog tipa ili su obje konusnog tipa.
- `SymToCone`: kombinacija konusnog i simetričnog NAT-a.
- `BothEasySym`: obje strane imaju simetrične NAT-ove s predvidljivim korakom.
- `TcpSimOpen`: pozivatelj zasebno odabire `TcpPuncher` kada UDP putanja nije dostupna; tablica odluka ne vraća ovu vrijednost.
- `RelayOnly`: jedna je strana nepoznatog tipa ili ima teško simetričan NAT, pa se može upotrijebiti samo relej.

### `PunchProfile` i kandidatske adrese

`PunchProfile` sadržava `nat`, korak predviđanja `stride`, `nonce` za rješavanje sukoba te najviše `MAX_CANDIDATE_CNT` elemenata `Candidate`. `Candidate` se sastoji od `LinkAddr`, prioriteta i oznake je li riječ o reflektiranoj adresi. Implementira `Encode` / `Decode`, pa se može izravno umetnuti u korisni dio poruke upravljanja.

### `PunchPacket`

Fiksni ispitni paket iznosi 32 bajta; nakon magica i verzije slijede `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` i `seq`, dok posljednja 4 bajta čine CRC32.

- `ping(session_token, sender_nonce, seq)` generira ispitnu poruku.
- `pong(local_nonce)` generira odgovor.
- `encode_to(buf)` zapisuje podatke u `buf` i vraća duljinu.
- `decode_verify(pkt)` provjerava duljinu, magic, verziju i CRC32.

### `PunchCoordinator`

Cijeli tijek koordinacije jednog punchinga:

- `negotiate(signal, local, req_id)` razmjenjuje `PunchProfile`, na temelju vrijednosti `noncea` određuje `GlareRole` te vraća profil udaljene strane, odabranu metodu i ulogu.
- `run_strategy(peer_key, role, ctx, strategy)` izvršava strategiju pod zaštitom mehanizama za odgodu, crnu listu i međusobno isključivanje simetričnog punchinga te vraća `Vec<PunchedPath>`.

`resolve_glare` deterministički pokreće rješavanje sukoba. `PunchBackoff` eksponencijalno odgađa pokušaje prema broju neuspjeha, `PunchBlacklist` privremeno blokira drugu stranu nakon uzastopnih neuspjeha, a `SymPunchLock` jamči da se u istom trenutku izvršava samo jedan zahtjevni simetrični punching.

### Ugrađene strategije

- `ConePuncher`: nakon razmjene kandidatskih adresa šalje ispitne poruke u oba smjera; prikladan je za konusne NAT-ove.
- `SymPuncher`: `sym_to_cone()` primjenjuje se kada konusni NAT komunicira sa simetričnim NAT-om, a `both_easy_sym()` kada obje strane imaju simetrične NAT-ove s predvidljivim korakom; internim putem koristi `PortSpray` za slanje paketa u blizini predviđenih portova.
- `TcpPuncher`: ponovno upotrebljava isti lokalni port za istodobno otvaranje TCP veza i provjeru veze.

Svi oni implementiraju `PunchStrategy` te pružaju `method`, `signal_range`, `initiate` i `respond`, koje poziva `PunchCoordinator`.

### `PunchHost` i `PunchSignal`

`PunchHost` apstrahira I/O i sat: dodjeljuje i oslobađa međuspremnike, veže UDP, veže skupinu portova, provodi istodobno otvaranje TCP veza, uspavljuje program, vraća trenutačno vrijeme, reflektirane adrese i postavlja TTL. Stvarne implementacije nalaze se u `HioPunchHost` i `ObfsPunchHost` u `mpath-hio`, a simulacijska implementacija u `SimPunchHost`.

`PunchSignal` zahtijeva samo slanje i primanje `ControlMsg`. `CtlPunchSignal` može prilagoditi bilo koji `mpath_ctl::ControlChannel` kao signalni kanal.

### Povezani crateovi

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): tipovi NAT-a i koraci predviđanja.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): poruke upravljanja i signalni kanali.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): apstrakcije veza i adresa.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Stvarni domaćin za sokete.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): Deterministički domaćin i simulacija NAT-a.
