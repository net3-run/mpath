# Detección de direcciones públicas de doble pila y topología de red

`mpath-pubip` proporciona detección asíncrona de direcciones públicas IPv4 / IPv6 de doble pila para la penetración NAT multipath, clasificación del comportamiento STUN multifuente, arranque en frío de la DHT Mainline de BitTorrent IPv6 y escucha de reconexión tras desconexión multiplataforma.

Separa las direcciones públicas de las interfaces físicas, las direcciones virtuales de la red de superposición y las direcciones privadas de la LAN: el descubrimiento de direcciones públicas se resuelve por voto de consenso de quórum entre proveedores de diferentes ASN, evitando la falsificación por un único nodo; la red de superposición identifica automáticamente Tailscale / WireGuard / ZeroTier y excluye `docker`, `clash` y `198.18.0.0/15`.

## Uso e interfaces

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Iniciar el servicio en segundo plano de escucha de direcciones públicas y cambios de red del sistema
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Esperar a que la primera detección STUN de doble pila y la DHT de BT alcancen el consenso de quórum
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

Servicio de detección y mantenimiento de actividad de doble pila que se ejecuta en el bucle de eventos `hio`:

- IPv4 e IPv6 se detectan de forma concurrente; si una pila no está disponible, no bloquea a la otra;
- Acelerador de carrera compensado basado en EWMA RTT y enfriamiento exponencial, con votación agrupada por proveedor (`ConsensusTally`);
- Integra `PlatformNetMonitor` (`AF_NETLINK` en Linux, `PF_ROUTE` en macOS y sondeo de respaldo multiplataforma); cuando cambian las interfaces de red o las rutas, se activa una actualización tras la ventana de debounce.

### `DhtProber` y arranque en frío de espejos

Consulta prioritariamente, a través de [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), los registros AAAA de los nodos raíz de BitTorrent mediante DoH de Alibaba, Tencent y otros proveedores, y envía solicitudes BEP 32 / BEP 42 con `"want": ["n4", "n6"]`. Si es necesario, descarga los archivos `.torrent` oficiales de Ubuntu desde los espejos TUNA de Tsinghua y de la Universidad de Ciencia y Tecnología de China, y arranca en frío la red DHT local de baja latencia mediante el Tracker IPv6 y los mensajes `PORT` de BT.

### Lectura de instantáneas y replicación entre núcleos

`current` proporciona una lectura de la instantánea más reciente, local al hilo y sin asignaciones.

`replica_channel()` crea un canal SPSC; `add_replica_tx(tx)` asocia el emisor al servicio y envía inmediatamente una copia de la instantánea actual. `spawn_replica_listener(rx)` inicia un listener de réplica en un núcleo worker, permitiendo compartir los endpoints públicos sin depender de mutexes ni variables atómicas.

`trigger_refresh()` solicita que el servicio en segundo plano inicie una detección de inmediato.

## Conmutadores de características

Por defecto no se activan las dependencias pesadas, por lo que `bbb` y el núcleo `msync` mantienen un tamaño sin TLS:

- `doh`: resolución DoH según RFC 8484; introduce [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) y la pila TLS/solicitudes de `hio`;
- `dht`: codificación y decodificación de la DHT Mainline de BitTorrent; combinada con `doh`, permite la detección en línea;
- `mirror`: arranque en frío de espejos DHT IPv6; implica `doh` y `dht`;
- `netmon`: escucha nativa de eventos de red mediante `AF_NETLINK` en Linux / `PF_ROUTE` en macOS; si no está activada, se recurre al sondeo;
- `full`: todas las anteriores.

La reflexión STUN, el escaneo de interfaces de red locales, la votación por consenso y los tipos de configuración siempre están disponibles.
