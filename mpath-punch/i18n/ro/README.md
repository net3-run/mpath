# Coordonarea NAT traversal-ului independentă de timpul de rulare

`mpath-punch` este responsabil pentru deschiderea celor două căi după NAT: schimbă tipurile de NAT și adresele candidate ale ambelor părți, alege o strategie de conexiune directă, conică, simetrică sau de relay și, după ce detecția reușește, returnează o legătură care poate fi predată direct sesiunii; când UDP nu este disponibil, poate comuta la TCP pentru deschidere simultană.

Crate-ul în sine nu interacționează cu socket-uri sau ceasuri; tot I/O-ul se face prin `PunchHost`, iar toate semnalele sunt injectate prin `PunchSignal`. Astfel, aceeași strategie poate rula atât pe [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) din timpul de rulare `hio` real, cât și în simulatorul determinist [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Utilizare și interfețe

```rust
//! Demonstrație de selecție a strategiei de NAT traversal în funcție de tipurile de NAT ale ambelor părți și de verificare a pachetelor de detecție.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NAT-ul conic folosește predicția portului de pe partea simetrică pentru un NAT simetric predictibil.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Pachetul de detecție are o dimensiune fixă de 32 de octeți, incluzând magic și o verificare CRC32.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Partea opusă răspunde cu Pong, folosind propriul nonce.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Codul complet se găsește în [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Selecția strategiei

`select_punch_method(local, remote)` transformă `NatType`-urile ambelor părți în `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), apoi caută în tabelul de decizii pentru a obține `PunchMethod`:

- `Direct`: ambele părți sunt pe rețeaua publică, se conectează direct.
- `Cone`: oricare dintre părți este deschisă sau ambele sunt conice.
- `SymToCone`: combinație între conic și simetric.
- `BothEasySym`: ambele părți au NAT-uri simetrice cu pași predictibili.
- `TcpSimOpen`: apelantul selectează separat un `TcpPuncher` atunci când calea UDP nu este disponibilă; tabelul de decizii nu îl returnează.
- `RelayOnly`: oricare dintre părți este necunoscută sau hard-simetrică, se poate folosi doar relay.

### `PunchProfile` și adresele candidate

`PunchProfile` conține `nat`, pasul de predicție `stride`, `nonce`-ul folosit pentru rezolvarea conflictelor și cel mult `MAX_CANDIDATE_CNT` de `Candidate`. `Candidate` este compus din `LinkAddr`, prioritate și un indicator dacă este o adresă reflectată. Implementează `Encode` / `Decode` și poate fi inclus direct în încărcătura utilă a mesajelor de control.

### `PunchPacket`

Pachetul de detecție are o dimensiune fixă de 32 de octeți; după magic și versiune urmează succesiv `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, iar ultimii 4 octeți sunt CRC32.

- `ping(session_token, sender_nonce, seq)` generează o detecție.
- `pong(local_nonce)` generează un răspuns.
- `encode_to(buf)` scrie în buffer și returnează lungimea.
- `decode_verify(pkt)` verifică lungimea, magic, versiunea și CRC32.

### `PunchCoordinator`

Fluxul complet pentru coordonarea unei sesiuni de NAT traversal:

- `negotiate(signal, local, req_id)` schimbă `PunchProfile`-urile, determină `GlareRole` pe baza valorii `nonce`-ului și returnează profile-ul de la distanță, metoda selectată și rolul.
- `run_strategy(peer_key, role, ctx, strategy)` execută strategia sub protecția mecanismelor de backoff, blacklist și blocare reciprocă pentru NAT traversal simetric, returnând `Vec<PunchedPath>`.

`resolve_glare` inițiază determinist o decizie simultană. `PunchBackoff` aplică un backoff exponențial în funcție de numărul de eșecuri, `PunchBlacklist` blochează temporar partea opusă după eșecuri consecutive, iar `SymPunchLock` asigură că un singur NAT traversal simetric intensiv rulează la un moment dat.

### Strategii integrate

- `ConePuncher`: după schimbarea adreselor candidate, trimite detecții în ambele direcții; potrivit pentru NAT-uri conice.
- `SymPuncher`: `sym_to_cone()` este folosit pentru conic vs. simetric, iar `both_easy_sym()` pentru ambele părți cu NAT-uri simetrice predictibile; intern folosește `PortSpray` pentru a „spraya" porturi în apropierea celor prezise.
- `TcpPuncher`: reutilizează același port local pentru deschidere simultană TCP și verifică conexiunea.

Toate implementează `PunchStrategy` și oferă `method`, `signal_range`, `initiate` și `respond`, fiind apelate de `PunchCoordinator`.

### `PunchHost` și `PunchSignal`

`PunchHost` abstrage I/O-ul și ceasul: alocă/eliberează buffer-e, leagă UDP, leagă un pool de porturi, realizează deschidere simultană TCP, gestionează sleep-ul, timpul curent, adresele reflectate și setarea TTL-ului. Implementările reale se găsesc în `HioPunchHost` și `ObfsPunchHost` din `mpath-hio`, iar implementarea de simulare este `SimPunchHost`.

`PunchSignal` necesită doar trimiterea și primirea de `ControlMsg`. `CtlPunchSignal` poate adapta orice `mpath_ctl::ControlChannel` într-un canal de semnalizare.

### Crate-uri conexe

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): tipuri de NAT și pași de predicție.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): mesaje de control și canale de semnalizare.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstracții pentru legături și adrese.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Gazdă reală pentru socket-uri。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Gazdă deterministă și simulare NAT。
