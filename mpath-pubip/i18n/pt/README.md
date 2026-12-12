# Endereços públicos de pilha dupla e detecção da topologia de rede

`mpath-pubip` fornece detecção assíncrona de endereços públicos IPv4 / IPv6 de pilha dupla para NAT traversal multipath, classificação do comportamento STUN multi-fonte, inicialização a frio da DHT Mainline do BitTorrent em IPv6 e monitoramento de reconexão após interrupções entre plataformas.

Ele separa os endereços públicos das interfaces físicas, os endereços virtuais da rede de sobreposição e os endereços privados da LAN: a descoberta de endereços públicos é votada por consenso de quórum entre provedores de diferentes ASNs, evitando falsificação por um único nó; a rede de sobreposição identifica automaticamente Tailscale / WireGuard / ZeroTier e exclui `docker`, `clash` e `198.18.0.0/15`.

## Uso e interfaces

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Inicia o serviço em segundo plano para monitoramento de endereços públicos e alterações na rede do sistema
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // Aguarda que a primeira detecção STUN de pilha dupla e a DHT do BT alcancem consenso de quórum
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

Serviço de detecção e manutenção de atividade de pilha dupla executado no loop de eventos `hio`:

- Detecção concorrente para IPv4 e IPv6, sem bloqueio mútuo quando uma pilha está indisponível;
- Corrida de compensação baseada em EWMA RTT e resfriamento exponencial, com votação agrupada por provedor (`ConsensusTally`);
- Integração com `PlatformNetMonitor` (`AF_NETLINK` no Linux, `PF_ROUTE` no macOS e fallback por sondagem multiplataforma), que aciona uma atualização após janela de debounce quando ocorrem alterações nas interfaces ou rotas.

### `DhtProber` e inicialização a frio por espelhamento

Consulta prioritariamente, por meio do [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh), os registros AAAA dos nós raiz do BitTorrent em servidores DoH como Alibaba e Tencent, e envia requisições BEP 32 / BEP 42 com `"want": ["n4", "n6"]`. Quando necessário, baixa os arquivos `.torrent` oficiais do Ubuntu dos espelhos TUNA da Universidade Tsinghua e da Universidade de Ciência e Tecnologia da China, iniciando a frio a rede DHT local de baixa latência por meio de trackers IPv6 e mensagens `PORT` do BT.

### Leitura de instantâneos e replicação entre núcleos

`current` oferece leitura de instantâneos recentes, por thread e sem alocação.

`replica_channel()` cria um canal SPSC; `add_replica_tx(tx)` associa o remetente ao serviço e envia imediatamente uma cópia do instantâneo atual. `spawn_replica_listener(rx)` inicia um monitor de réplica no núcleo worker, permitindo compartilhar endpoints públicos sem depender de mutexes ou variáveis atômicas.

`trigger_refresh()` solicita que o serviço em segundo plano inicie imediatamente uma nova detecção.

## Chaves de recurso

Por padrão, dependências pesadas não são habilitadas, permitindo que `bbb` e o núcleo `msync` mantenham tamanho livre de TLS:

- `doh`: resolução DoH conforme RFC 8484, introduzindo o [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) e a pilha TLS/requisições do `hio`;
- `dht`: codificação e decodificação da DHT Mainline do BitTorrent, permitindo detecção online quando combinada com `doh`;
- `mirror`: inicialização a frio por espelhamento da DHT em IPv6, com dependência implícita de `doh` e `dht`;
- `netmon`: monitoramento nativo de eventos de rede via `AF_NETLINK` no Linux e `PF_ROUTE` no macOS; se desabilitado, recorre à sondagem periódica;
- `full`: todos os recursos acima.

Reflexão STUN, varredura de placas de rede locais, votação por consenso e tipos de configuração permanecem sempre disponíveis.
