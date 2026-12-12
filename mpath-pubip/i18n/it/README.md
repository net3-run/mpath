# Rilevamento degli indirizzi pubblici dual-stack e della topologia di rete

`mpath-pubip` fornisce, per il NAT traversal multi-path, il rilevamento asincrono di indirizzi pubblici IPv4 / IPv6 dual-stack, la classificazione del comportamento STUN multi-sorgente, l'avvio a freddo della DHT Mainline di BitTorrent su IPv6 e il monitoraggio della riconnessione cross-platform in caso di disconnessione.

Separa gli indirizzi pubblici delle interfacce fisiche, gli indirizzi virtuali della rete overlay e gli indirizzi privati della LAN: la scoperta degli indirizzi pubblici avviene tramite votazione a maggioranza (quorum) da provider appartenenti a diversi ASN, evitando la falsificazione da parte di un singolo nodo; la rete overlay riconosce automaticamente Tailscale / WireGuard / ZeroTier ed esclude `docker`, `clash` e `198.18.0.0/15`.

## Utilizzo e interfacce

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Avvia il servizio in background per il monitoraggio degli indirizzi pubblici e delle variazioni di rete del sistema
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Attende che il primo rilevamento STUN dual-stack e la DHT di BT raggiungano il consenso a maggioranza (quorum)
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

Servizio di rilevamento dual-stack e di mantenimento attivo eseguito nel loop di eventi `hio`:

- Rilevamento concorrente per IPv4 e IPv6; l'inattività di uno stack non blocca l'altro;
- Racing system a compensazione basato su EWMA RTT e raffreddamento esponenziale, con votazione raggruppata per provider (`ConsensusTally`);
- Integrazione con `PlatformNetMonitor` (`AF_NETLINK` su Linux, `PF_ROUTE` su macOS e fallback a polling cross-platform); in caso di variazioni dell'interfaccia o del routing, il refresh viene attivato dopo una finestra di debounce.

### `DhtProber` e avvio a freddo tramite mirror

Attraverso [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) interroga prioritariamente i record AAAA dei nodi root di BitTorrent via i server DoH di Alibaba, Tencent e altri, inviando richieste BEP 32 / BEP 42 con `"want": ["n4", "n6"]`. Se necessario, scarica i file `.torrent` ufficiali di Ubuntu dai mirror TUNA (Tsinghua) e USTC, avviando a freddo la rete DHT locale a bassa latitudine tramite tracker IPv6 e messaggi BT `PORT`.

### Lettura di snapshot e replica cross-core

`current` fornisce una lettura locale al thread, senza allocazioni, dello snapshot più recente.

`replica_channel()` crea un canale SPSC; `add_replica_tx(tx)` associa il mittente al servizio e invia immediatamente una copia dello snapshot corrente. `spawn_replica_listener(rx)` avvia un listener replica su un core worker, consentendo di condividere gli endpoint pubblici senza ricorrere a mutex o variabili atomiche.

`trigger_refresh()` richiede al background di avviare immediatamente un nuovo rilevamento.

## Opzioni di abilitazione delle funzionalità

Per impostazione predefinita non vengono abilitate le dipendenze pesanti; `bbb` e il modulo core `msync` mantengono così una dimensione priva di TLS:

- `doh`: risoluzione DoH secondo RFC 8484, che introduce [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) e lo stack TLS/richieste di `hio`;
- `dht`: codifica/decodifica della DHT Mainline di BitTorrent; abbinata a `doh` consente il rilevamento online;
- `mirror`: avvio a freddo tramite mirror per la DHT IPv6, con dipendenze implicite da `doh` e `dht`;
- `netmon`: monitoraggio nativo degli eventi di rete tramite `AF_NETLINK` su Linux e `PF_ROUTE` su macOS; se non abilitato, si passa al polling;
- `full`: tutte le funzionalità precedenti.

Il reflection STUN, la scansione delle interfacce di rete locali, la votazione a consenso e i tipi di configurazione sono sempre disponibili.
