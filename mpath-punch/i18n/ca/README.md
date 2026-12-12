# Coordinació de NAT punching independent del temps d'execució

`mpath-punch` s'encarrega d'establir les dues rutes després del NAT: intercanvia els tipus de NAT i les adreces candidates de totes dues parts, selecciona una política de connexió directa, cònica, simètrica o de relé i, un cop la detecció té èxit, lliura l'enllaç que es pot entregar directament a la sessió; quan UDP no està disponible, també pot utilitzar TCP simultaniament.

El mateix crate no interactua amb sòcols ni amb el rellotge: tota la I/O passa per `PunchHost` i tota la senyalització s'injecta mitjançant `PunchSignal`, de manera que la mateixa política pot executar-se tant en el temps d'execució real d'`hio` de [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) com en l'emulador determinista [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Ús i interfície

```rust
//! Demostra com seleccionar una política de punching segons els tipus de NAT de totes dues parts i com comprovar els paquets de detecció de punching.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Un NAT cònic contra un NAT simètric previsible utilitza la predicció del port del costat simètric.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Els paquets de detecció tenen una mida fixa de 32 bytes i inclouen un màgic i una comprovació CRC32.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // La contrapart respon amb un Pong que conté el seu propi nonce.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

El codi complet es troba a [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Selecció de política

`select_punch_method(local, remote)` converteix els `NatType` de totes dues parts en `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) i, a continuació, consulta la taula de decisions per obtenir un `PunchMethod`:

- `Direct`: totes dues parts són accessibles des de la xarxa pública i es connecten directament.
- `Cone`: almenys una de les parts és oberta o totes dues són còniques.
- `SymToCone`: combinació d'un NAT cònic i un de simètric.
- `BothEasySym`: totes dues parts tenen un NAT simètric amb pas previsible.
- `TcpSimOpen`: el cridaner selecciona per separat un `TcpPuncher` quan la ruta UDP no està disponible; la taula de decisions no el retorna.
- `RelayOnly`: almenys una de les parts és desconeguda o té un NAT simètric estricte, de manera que només es pot utilitzar un relé.

### `PunchProfile` i adreces candidates

`PunchProfile` conté el `nat`, el pas de predicció `stride`, un `nonce` per resoldre conflictes i fins a `MAX_CANDIDATE_CNT` `Candidate`. Cada `Candidate` està format per un `LinkAddr`, una prioritat i un indicador que assenyala si es tracta d'una adreça reflexada. Implementa `Encode` / `Decode` i es pot incloure directament a la càrrega útil dels missatges de control.

### `PunchPacket`

Els paquets de detecció tenen una mida fixa de 32 bytes. Després del màgic i la versió, hi ha successivament `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` i `seq`; els darrers 4 bytes contenen la CRC32.

- `ping(session_token, sender_nonce, seq)` genera un paquet de detecció.
- `pong(local_nonce)` genera una resposta.
- `encode_to(buf)` escriu les dades i retorna la longitud.
- `decode_verify(pkt)` comprova la longitud, el màgic, la versió i la CRC32.

### `PunchCoordinator`

Flux complet per coordinar una operació de punching:

- `negotiate(signal, local, req_id)` intercanvia `PunchProfile`, determina el `GlareRole` segons el valor del `nonce` i retorna el perfil remot, el mètode seleccionat i el paper assignat.
- `run_strategy(peer_key, role, ctx, strategy)` executa la política sota la protecció del retrocés, la llista negra i el bloqueig mutu del punching simètric, i retorna un `Vec<PunchedPath>`.

`resolve_glare` és una resolució determinista de l'inici simultani. `PunchBackoff` aplica un retrocés exponencial segons el nombre de fracassos, `PunchBlacklist` bloqueja temporalment la contrapart després de fracassos consecutius i `SymPunchLock` garanteix que només s'executi una operació pesada de punching simètric alhora.

### Polítiques integrades

- `ConePuncher`: després d'intercanviar les adreces candidates, envia paquets de detecció en ambdues direccions; és adequat per a NAT cònics.
- `SymPuncher`: `sym_to_cone()` s'utilitza per a un NAT cònic contra un de simètric, i `both_easy_sym()` per a dos NAT simètrics previsibles; internament utilitza `PortSpray` per enviar paquets als ports propers als previstos.
- `TcpPuncher`: reutilitza el mateix port local per fer una obertura simultània TCP i verificar la connexió.

Totes implementen `PunchStrategy` i proporcionen `method`, `signal_range`, `initiate` i `respond`, que són invocades per `PunchCoordinator`.

### `PunchHost` i `PunchSignal`

`PunchHost` abstrau la I/O i el rellotge: assigna i allibera búfers, vincula UDP, vincula un conjunt de ports, fa obertures simultànies TCP, gestiona els temps d'espera, obté l'hora actual, maneja les adreces reflexades i configura el TTL. Les implementacions reals són `HioPunchHost` i `ObfsPunchHost` de `mpath-hio`, mentre que la implementació simulada és `SimPunchHost`.

`PunchSignal` només requereix enviar i rebre `ControlMsg`. `CtlPunchSignal` pot adaptar qualsevol `mpath_ctl::ControlChannel` perquè funcioni com a canal de senyalització.

### Crates relacionats

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): tipus de NAT i passos de predicció.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): missatges de control i canals de senyalització.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraccions d'enllaç i d'adreça.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Host de sockets reals.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Host determinista i simulació de NAT.
