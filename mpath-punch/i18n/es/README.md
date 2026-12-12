# Coordinación de NAT traversal independiente del tiempo de ejecución

`mpath-punch` se encarga de establecer la conexión entre dos rutas después de atravesar el NAT: intercambia los tipos de NAT y las direcciones candidatas de ambos extremos, selecciona una estrategia de conexión directa, cónica, simétrica o de retransmisión y, tras una detección exitosa, entrega un enlace listo para la sesión; si UDP no está disponible, puede alternar a una apertura simultánea por TCP.

El crate en sí no interactúa con sockets ni con el reloj: toda la E/S se realiza a través de `PunchHost` y toda la señalización se inyecta mediante `PunchSignal`. Así, la misma estrategia puede ejecutarse en el tiempo de ejecución real de `hio` ([mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)) o en el simulador determinista ([mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)).

## Uso e interfaz

```rust
//! Demuestra la selección de una estrategia de NAT traversal según los tipos de NAT de ambos extremos y la verificación de los paquetes de detección.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Para un NAT cónico frente a un NAT simétrico predecible, se utiliza la predicción del puerto en el lado simétrico.
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // El paquete de detección tiene un tamaño fijo de 32 bytes e incluye un valor mágico y una comprobación CRC32.
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // El extremo remoto responde con un Pong que contiene su propio nonce.
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

El código completo está disponible en [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Selección de estrategia

`select_punch_method(local, remote)` convierte los `NatType` de ambos extremos en un `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) y consulta una tabla de decisión para obtener un `PunchMethod`:

- `Direct`: ambos extremos están en la red pública; se establece una conexión directa.
- `Cone`: uno de los extremos es abierto o ambos son cónicos.
- `SymToCone`: combinación de un NAT cónico y uno simétrico.
- `BothEasySym`: ambos extremos son NAT simétricos con un paso predecible.
- `TcpSimOpen`: el llamador selecciona por separado un `TcpPuncher` cuando la ruta UDP no está disponible; la tabla de decisión no devuelve este valor.
- `RelayOnly`: uno de los extremos es desconocido o es un NAT simétrico estricto; solo se puede utilizar una retransmisión.

### `PunchProfile` y direcciones candidatas

`PunchProfile` contiene el `nat`, el paso de predicción `stride`, un `nonce` para resolver conflictos y hasta `MAX_CANDIDATE_CNT` `Candidate`. Cada `Candidate` está compuesto por un `LinkAddr`, una prioridad y un indicador que señala si se trata de una dirección reflejada. Implementa `Encode` / `Decode`, por lo que puede incluirse directamente en el cuerpo de un mensaje de control.

### `PunchPacket`

El paquete de detección tiene un tamaño fijo de 32 bytes. Tras el valor mágico y la versión aparecen, en orden, `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce` y `seq`; los últimos 4 bytes corresponden a la CRC32.

- `ping(session_token, sender_nonce, seq)` genera un paquete de detección.
- `pong(local_nonce)` genera una respuesta.
- `encode_to(buf)` escribe los datos en `buf` y devuelve la longitud.
- `decode_verify(pkt)` comprueba la longitud, el valor mágico, la versión y la CRC32.

### `PunchCoordinator`

Flujo completo para coordinar una operación de NAT traversal:

- `negotiate(signal, local, req_id)` intercambia los `PunchProfile`, determina el `GlareRole` según el valor del `nonce` y devuelve el perfil del extremo remoto, el método seleccionado y el rol.
- `run_strategy(peer_key, role, ctx, strategy)` ejecuta la estrategia bajo la protección de los mecanismos de retroceso, lista negra y bloqueo mutuo para el NAT traversal simétrico, y devuelve un `Vec<PunchedPath>`.

`resolve_glare` resuelve de forma determinista la situación de inicio simultáneo. `PunchBackoff` aplica un retroceso exponencial según el número de fallos; `PunchBlacklist` bloquea temporalmente al extremo remoto tras fallos consecutivos; y `SymPunchLock` garantiza que solo se ejecute una operación pesada de NAT traversal simétrico a la vez.

### Estrategias integradas

- `ConePuncher`: intercambia las direcciones candidatas y envía paquetes de detección en ambas direcciones; es adecuada para NAT cónicos.
- `SymPuncher`: `sym_to_cone()` se utiliza para conectar un NAT cónico con uno simétrico, mientras que `both_easy_sym()` se emplea cuando ambos extremos son simétricos y predecibles; internamente utiliza `PortSpray` para realizar una dispersión de puertos cerca de los puertos predichos.
- `TcpPuncher`: reutiliza el mismo puerto local para realizar una apertura simultánea de TCP y verificar la conexión.

Todas ellas implementan `PunchStrategy` y proporcionan `method`, `signal_range`, `initiate` y `respond`, que son invocados por `PunchCoordinator`.

### `PunchHost` y `PunchSignal`

`PunchHost` abstrae la E/S y el reloj: asigna y libera búferes, vincula sockets UDP, gestiona un conjunto de puertos, realiza aperturas simultáneas de TCP, gestiona el reposo, obtiene la hora actual, maneja las direcciones reflejadas y configura el TTL. Las implementaciones reales se encuentran en `HioPunchHost` y `ObfsPunchHost` de `mpath-hio`, mientras que la implementación de simulación es `SimPunchHost`.

`PunchSignal` solo requiere enviar y recibir `ControlMsg`. `CtlPunchSignal` puede adaptar cualquier `mpath_ctl::ControlChannel` a un canal de señalización.

### Crates relacionados

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): tipos de NAT y pasos de predicción.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): mensajes de control y canales de señalización.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): abstracciones de enlaces y direcciones.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Anfitrión de sockets real.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Anfitrión determinista y simulación de NAT.
