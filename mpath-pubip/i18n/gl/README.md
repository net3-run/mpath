# Enderezas públicas de dúas pilas e detección da topoloxía de rede

`mpath-pubip` proporciona detección asíncrona de enderezas públicas IPv4 / IPv6 de dúas pilas para a superación de NAT multipath, clasificación do comportamento STUN multi-orixe, arranque en frío de DHT Mainline IPv6 de BitTorrent e supervisión multiplataforma da reconexión tras desconexións.

Separa os enderezas públicos das interfaces físicas, os enderezas virtuais da rede de sobreposición e os enderezas privados da rede local: a descuberta pública realízase mediante votación por consenso de quórum entre provedores de distintos ASN, evitando que un único nodo falsifique; a rede de sobreposición identifica automaticamente Tailscale / WireGuard / ZeroTier e exclúe `docker`, `clash` e `198.18.0.0/15`.

## Uso e interfaces

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Inicia o servizo de fondo para supervisar os enderezas públicos e os cambios na rede do sistema
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Agarda a que a primeira detección STUN de dúas pilas e a detección BT DHT acaden consenso de quórum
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

Servizo de detección de dúas pilas e mantemento de actividade executado no bucle de eventos `hio`:

- Realiza detección concurrente por separado para IPv4 e IPv6, de xeito que a indispoñibilidade dunha soa pila non bloquee a outra;
- Emprega un mecanismo de carreira compensatoria baseado en EWMA RTT e enfriamento exponencial, con votación agrupada por provedor (`ConsensusTally`);
- Integra `PlatformNetMonitor` (`AF_NETLINK` en Linux, `PF_ROUTE` en macOS e un mecanismo de sondeo alternativo multiplataforma) e activa unha actualización tras unha xanela de debounce cando cambian as interfaces de rede ou as rutas.

### `DhtProber` e arranque en frío mediante espellos

Mediante [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), consulta prioritariamente os rexistros AAAA dos nodos raíz de BitTorrent nos DoH de Alibaba, Tencent e outros provedores, e envía solicitudes BEP 32 / BEP 42 con `"want": ["n4", "n6"]`. Cando sexa necesario, descarga os ficheiros oficiais `.torrent` de Ubuntu dos espellos TUNA da Universidade Tsinghua e da Universidade de Ciencia e Tecnoloxía de China, e inicia en frío a rede DHT local de baixa latencia mediante trackers IPv6 e mensaxes `PORT` de BT.

### Lectura de instantáneas e replicación entre núcleos

`current` ofrece lectura de instantáneas actualizadas, por fío e sen asignacións.

`replica_channel()` crea un canle SPSC; `add_replica_tx(tx)` asocia o emisor ao servizo e envía de inmediato unha copia da instantánea actual. `spawn_replica_listener(rx)` inicia un oínte de réplica no núcleo de traballo, permitindo compartir os puntos finais públicos sen depender de mutex nin variables atómicas.

`trigger_refresh()` solicita que o servizo de fondo inicie inmediatamente unha detección.

## Interruptores de funcionalidades

Por defecto non se activan dependencias pesadas, polo que `bbb` e o núcleo `msync` manteñen un tamaño sen TLS:

- `doh`: resolución DoH conforme ao RFC 8484; incorpora [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) e a pila TLS/solicitudes de `hio`;
- `dht`: codificación e decodificación de DHT Mainline de BitTorrent; con `doh` permite realizar detección en liña;
- `mirror`: arranque en frío mediante espellos para DHT IPv6; implica `doh` e `dht`;
- `netmon`: supervisión nativa de eventos de rede mediante `AF_NETLINK` en Linux e `PF_ROUTE` en macOS; se non está activada, recorre ao sondeo;
- `full`: todas as anteriores.

Os reflexos STUN, o escaneo das tarxetas de rede locais, a votación por consenso e os tipos de configuración permanecen sempre dispoñibles.
