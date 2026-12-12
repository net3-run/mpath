# Adreces públiques de doble pila i detecció de topologia de xarxa

`mpath-pubip` proporciona detecció asíncrona de les adreces públiques IPv4 / IPv6 de doble pila per a la penetració NAT multipath, classificació del comportament STUN multientrada, inici en fred de BitTorrent IPv6 Mainline DHT i monitoratge de reconexió en cas de caiguda entre plataformes.

Separa les adreces públiques de les interfícies físiques, les adreces virtuals de la xarxa de cobertura i les adreces privades de la xarxa local: el descobriment públic es basa en el vot per consens amb quòrum de proveïdors amb ASNs diferents, cosa que evita que un sol node falsifiqui dades; la xarxa de cobertura identifica automàticament Tailscale / WireGuard / ZeroTier i exclou `docker`, `clash` i `198.18.0.0/15`.

## Ús i interfícies

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Inicia el servei de segon pla que monitoritza les adreces públiques i els canvis de xarxa del sistema
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Espera que la primera detecció STUN de doble pila i la detecció BT DHT assoleixin el consens del quòrum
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

Servei de detecció de doble pila i manteniment de connexió que s'executa al bucle d'esdeveniments `hio`:

- les deteccions IPv4 i IPv6 es fan de manera concurrent; quan una pila no està disponible, no bloqueja l'altra;
- competició compensada basada en l'RTT EWMA i un refredament exponencial, amb vot agrupat per proveïdor (`ConsensusTally`);
- integració de `PlatformNetMonitor` (`AF_NETLINK` a Linux, `PF_ROUTE` a macOS i retrocés a sondeig multiplataforma); quan canvia una interfície o una ruta, la actualització es desencadena després d'un període d'estabilització.

### `DhtProber` i inici en fred a partir d'imatges

mitjançant [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), consulta prioritàriament els registres AAAA dels nodes arrel de BitTorrent de DoH d'Alibaba, Tencent i altres proveïdors, i envia sol·licituds BEP 32 / BEP 42 amb `"want": ["n4", "n6"]`. Si cal, descarrega els fitxers `.torrent` oficials d'Ubuntu de les imatges de TUNA de Tsinghua i de la Universitat de Ciència i Tecnologia de la Xina, i inicia en fred la xarxa DHT local de baixa latència mitjançant trackers IPv6 i paquets BT `PORT`.

### Lectura de captures i replicació entre nuclis

`current` ofereix una lectura de la captura més recent, específica de cada fil i sense assignacions.

`replica_channel()` crea un canal SPSC; `add_replica_tx(tx)` vincula l'emissor al servei i envia immediatament una còpia de la captura actual. `spawn_replica_listener(rx)` inicia un oient mirall en un nucli de treball i permet compartir els punts finals públics sense dependre de mutexos ni variables atòmiques.

`trigger_refresh()` sol·licita al segon pla que iniciï immediatament una detecció.

## Interruptors de funcionalitats

de manera predeterminada no s'activen les dependències pesants, de manera que `bbb` i el mòdul central `msync` mantenen un volum sense TLS:

- `doh`: resolució DoH segons RFC 8484; incorpora [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) i la pila TLS/sol·licituds de `hio`;
- `dht`: codificació i descodificació de BitTorrent Mainline DHT; combinat amb `doh`, permet la detecció en línia;
- `mirror`: inici en fred a partir d'imatges per a IPv6 DHT; implica `doh` i `dht`;
- `netmon`: monitoratge natiu d'esdeveniments de xarxa mitjançant `AF_NETLINK` a Linux i `PF_ROUTE` a macOS; si no està activat, es retrocedeix al sondeig;
- `full`: totes les funcionalitats anteriors.

La reflexió STUN, l'escaneig de targetes de xarxa locals, el vot per consens i els tipus de configuració sempre estan disponibles.
