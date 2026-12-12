# Coordinazione della perforazione NAT indipendente dal runtime

`mpath-punch` è responsabile di stabilire due percorsi attraverso il NAT: scambia i tipi di NAT e gli indirizzi candidati delle due parti, seleziona la strategia di connessione diretta, conica, simmetrica o di relay e, dopo il successo della sonde, consegna un collegamento pronto per la sessione; quando UDP non è disponibile, è possibile ricorrere all'apertura simultanea TCP.

Il crate in sé non interagisce con socket né con l'orologio; tutto l'I/O avviene tramite `PunchHost` e tutta la segnalazione viene iniettata tramite `PunchSignal`. Pertanto lo stesso insieme di strategie può essere eseguito sul runtime `hio` reale di [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) oppure nel simulatore deterministico [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Utilizzo e interfaccia

```rust
//! Esempio: selezione della strategia di perforazione in base ai tipi di NAT delle due parti e verifica dei pacchetti di sonde.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // La NAT conica usa la previsione delle porte lato simmetrico contro la NAT simmetrica prevedibile
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Il pacchetto di sonde ha 32 byte fissi, con magic e verifica CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // La controparte risponde con Pong usando il proprio nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Per il codice completo, vedere [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Selezione della strategia

`select_punch_method(local, remote)` riduce i `NatType` delle due parti in `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), quindi consulta la tabella decisionale per ottenere il `PunchMethod`:

- `Direct`: entrambe le parti sono in pubblico, collegamento diretto.
- `Cone`: una parte è aperta o entrambe sono coniche.
- `SymToCone`: combinazione conica e simmetrica.
- `BothEasySym`: entrambe le parti hanno NAT simmetriche a passo prevedibile.
- `TcpSimOpen`: il chiamante lo seleziona separatamente tramite `TcpPuncher` quando il percorso UDP non è disponibile; la tabella decisionale non lo restituisce.
- `RelayOnly`: una parte è sconosciuta o simmetrica rigida, si può usare solo il relay.

### `PunchProfile` e indirizzi candidati

`PunchProfile` contiene `nat`, il passo di previsione `stride`, il `nonce` per l'arbitrato dei conflitti e al massimo `MAX_CANDIDATE_CNT` `Candidate`. `Candidate` è composto da `LinkAddr`, priorità e indicazione se è un indirizzo riflesso. Implementa `Encode` / `Decode` e può essere inserito direttamente nel payload dei messaggi di controllo.

### `PunchPacket`

Pacchetto di sonde da 32 byte fissi: dopo magic e versione seguono in ordine `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`; gli ultimi 4 byte sono il CRC32.

- `ping(session_token, sender_nonce, seq)` genera la sonde.
- `pong(local_nonce)` genera la risposta.
- `encode_to(buf)` scrive e restituisce la lunghezza.
- `decode_verify(pkt)` verifica lunghezza, magic, versione e CRC32.

### `PunchCoordinator`

Flusso completo di una perforazione:

- `negotiate(signal, local, req_id)` scambia i `PunchProfile`, determina il `GlareRole` in base al valore del `nonce` e restituisce il profilo remoto, il metodo scelto e il ruolo.
- `run_strategy(peer_key, role, ctx, strategy)` esegue la strategia sotto la protezione di backoff, blacklist e mutex della perforazione simmetrica, restituendo `Vec<PunchedPath>`.

`resolve_glare` è l'arbitrato deterministico per le richieste simultanee. `PunchBackoff` applica un backoff esponenziale in base al numero di fallimenti, `PunchBlacklist` blocca temporaneamente la controparte dopo fallimenti consecutivi e `SymPunchLock` garantisce che in un dato momento venga eseguita una sola perforazione simmetrica pesante.

### Strategie integrate

- `ConePuncher`: dopo lo scambio degli indirizzi candidati invia sonde in entrambe le direzioni, adatto alla NAT conica.
- `SymPuncher`: `sym_to_cone()` è per conica contro simmetrica, `both_easy_sym()` è per simmetriche prevedibili su entrambi i lati; internamente usa `PortSpray` per spruzzare attorno alle porte previste.
- `TcpPuncher`: riutilizza la stessa porta locale per l'apertura simultanea TCP e verifica la connessione.

Tutte implementano `PunchStrategy` e forniscono `method`, `signal_range`, `initiate` e `respond`, richiamate da `PunchCoordinator`.

### `PunchHost` e `PunchSignal`

`PunchHost` astrae I/O e orologio: allocazione/ripristino di buffer, binding UDP, binding pool di porte, apertura simultanea TCP, sleep, tempo corrente, indirizzi riflessi e impostazione del TTL. Le implementazioni reali si trovano in `HioPunchHost` e `ObfsPunchHost` di `mpath-hio`; l'implementazione di simulazione è `SimPunchHost`.

`PunchSignal` richiede solo l'invio e la ricezione di `ControlMsg`. `CtlPunchSignal` può adattare qualsiasi `mpath_ctl::ControlChannel` a un canale di segnalazione.

### Crate correlati

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): tipi di NAT e passi.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): messaggi di controllo e canali di segnalazione.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): astrazione di collegamenti e indirizzi.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：host di socket reali.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：host deterministico e simulazione NAT.
