# Coordinación de perforación NAT independente do tempo de execución

`mpath-punch` encárgase de establecer as dúas rutas despois de atravesar o NAT: intercambia os tipos de NAT e as enderezas candidatas de ambas as partes, selecciona unha estratexia de conexión directa, de cono, simétrica ou de retransmisión e, tras unha detección satisfactoria, entrega a ligazón directamente á sesión; cando UDP non está dispoñible, tamén pode alternar a TCP para unha apertura simultánea.

O propio crate non accede a sockets nin ao reloxo: toda a E/S realízase a través de `PunchHost` e toda a sinalización inxéctase mediante `PunchSignal`, polo que a mesma estratexia pode executarse tanto no tempo de execución real de `hio` en [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) como no simulador determinista [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Uso e interfaces

```rust
//! Demostra como seleccionar a estratexia de perforación segundo os tipos de NAT de ambas as partes e como verificar os paquetes de detección.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // O NAT de cono emprega a predición de portos do lado simétrico fronte a un NAT simétrico predecible
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Os paquetes de detección teñen un tamaño fixo de 32 bytes e inclúen un magic e unha comprobación CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // A contraparte responde cun Pong usando o seu propio nonce
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

O código completo está dispoñible en [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Selección de estratexia

`select_punch_method(local, remote)` reduce os `NatType` de ambas as partes a `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) e consulta a táboa de decisión para obter un `PunchMethod`:

- `Direct`: ambas as partes están na rede pública e conéctanse directamente.
- `Cone`: calquera das partes é de tipo aberto ou ambas son de cono.
- `SymToCone`: combinación dun cono cun NAT simétrico.
- `BothEasySym`: ambas as partes son NAT simétricos con paso predecible.
- `TcpSimOpen`: o chamador selecciona por separado un `TcpPuncher` cando a ruta UDP non está dispoñible; a táboa de decisión non o devolve.
- `RelayOnly`: calquera das partes é descoñecida ou presenta un NAT simétrico estrito, polo que só se pode empregar retransmisión.

### `PunchProfile` e enderezas candidatas

`PunchProfile` inclúe `nat`, o paso de predición `stride`, o `nonce` empregado para resolver conflitos e ata `MAX_CANDIDATE_CNT` obxectos `Candidate`. Cada `Candidate` está formado por un `LinkAddr`, unha prioridade e un indicador de se se trata dunha endereza reflexionada. Implementa `Encode` / `Decode` e pode incluírse directamente na carga útil dunha mensaxe de control.

### `PunchPacket`

O paquete de detección ten un tamaño fixo de 32 bytes; despois do magic e da versión aparecen, por orde, `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` e `seq`, e os últimos 4 bytes conteñen o CRC32.

- `ping(session_token, sender_nonce, seq)` xera un paquete de detección.
- `pong(local_nonce)` xera a resposta.
- `encode_to(buf)` escribe en `buf` e devolve a lonxitude.
- `decode_verify(pkt)` verifica a lonxitude, o magic, a versión e o CRC32.

### `PunchCoordinator`

Proceso completo para coordinar unha perforación:

- `negotiate(signal, local, req_id)` intercambia o `PunchProfile`, obtén o `GlareRole` segundo o valor do `nonce` e devolve o perfil remoto, o método seleccionado e o papel.
- `run_strategy(peer_key, role, ctx, strategy)` executa a estratexia baixo a protección do retroceso, da lista negra e do bloqueo mutuo para a perforación simétrica, e devolve un `Vec<PunchedPath>`.

`resolve_glare` resolve de maneira determinista as iniciacións simultáneas. `PunchBackoff` aplica un retroceso exponencial segundo o número de fallos, `PunchBlacklist` bloquea temporalmente a contraparte tras fallos consecutivos e `SymPunchLock` garante que só se execute unha perforación simétrica pesada en cada momento.

### Estratexias integradas

- `ConePuncher`: intercambia as enderezas candidatas e envía paquetes de detección en ambas as direccións; é axeitado para NAT de cono.
- `SymPuncher`: `sym_to_cone()` úsase para cono contra simétrico, mentres que `both_easy_sym()` se emprega cando ambas as partes son simétricas e predecibles; internamente utiliza `PortSpray` para pulverizar arredor dos portos preditos.
- `TcpPuncher`: reutiliza o mesmo porto local para realizar unha apertura simultánea de TCP e verificar a conexión.

Todas implementan `PunchStrategy` e proporcionan `method`, `signal_range`, `initiate` e `respond`, que son chamados por `PunchCoordinator`.

### `PunchHost` e `PunchSignal`

`PunchHost` abstracta a E/S e o reloxo: asigna e libera búferes, vincula UDP, vincula un conxunto de portos, realiza aperturas simultáneas de TCP, suspende a execución, obtén a hora actual, xestiona as enderezas reflexionadas e configura o TTL. As implementacións reais están en `HioPunchHost` e `ObfsPunchHost` dentro de `mpath-hio`; a de simulación é `SimPunchHost`.

`PunchSignal` só require enviar e recibir `ControlMsg`. `CtlPunchSignal` permite adaptar calquera `mpath_ctl::ControlChannel` a un canle de sinalización.

### Crates relacionados

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): tipos de NAT e pasos de predición.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): mensaxes de control e canles de sinalización.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstraccións de ligazóns e enderezas.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：hospedeiro real de socket.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：hospedeiro determinista e simulación NAT.
