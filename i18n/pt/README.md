# Arquitetura de transmissão por múltiplos caminhos e múltiplos transportes

O `mpath` é uma pilha independente de protocolos de transmissão multipath para nós multiplataforma com alta latência, alta perda de pacotes e baixa capacidade computacional. Utiliza o driver assíncrono unificado do `hio`, baseado em conclusão e prontidão, e um pool de buffers zero-copy, desacoplando o estabelecimento de conexões no plano de controle, o hole punching para travessia de NAT, a transmissão e recepção por múltiplos transportes e o controle de congestionamento por fluxo em uma família de crates conectáveis.

## Limites dos módulos e topologia de dependências

```mermaid
flowchart TD
  App["Aplicação de camada superior ou rede virtual"] --> Boot["mpath-boot (hole punching em 4 canais dual-stack, STUN, abertura TCP simultânea e bootstrap de multiplexação)"]
  Msync["msync (mecanismo de sincronização incremental multipath e linha de comando)"] --> Boot
  Bbb["bbb (terminal multiplataforma multipath para redes instáveis, previsão local e reconexão transparente)"] --> Boot
  Bbb --> BbbTerm["bbb-term (máquina de estados pura para análise VT, sincronização diferencial e previsão local)"]
  Boot --> Hio["mpath-hio (runtime zero-copy do hio, transportes UDP/TCP e camada de montagem)"]
  Boot --> Obfs["mpath-obfs (ofuscação de fluxo baseada em ihash e demultiplexação de sessões O(1))"]
  Boot --> Punch["mpath-punch (estratégia de hole punching dual-stack, DualStackProfile e coordenador)"]
  Boot --> PubIp["mpath-pubip (detecção dual-stack de IP público, BT IPv6 DHT e monitoramento de rede)"]
  Boot --> Ssh["mpath-ssh (canal de controle SSHv2 nativo do hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (resolução DoH multifonte e filtragem antienvenenamento)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (máquina de estados multipath sans-I/O)"]
  Hio --> Ctl["mpath-ctl (inicialização do controle e sinalização unificada)"]
  Hio --> Punch
  Hio --> Link["mpath-link (endereços de enlace e AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion e enumeração estática de múltiplas estratégias)"]

  Sim["mpath-sim (publish=false, simulação discreta de rede e retransmissão multiplexada)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Coordenação da camada de controle e fluxo de hole punching

O `mpath-ctl` depende apenas de `mpath-codec` e `thiserror`, sem acoplamento à classificação de NAT, às estratégias de hole punching ou ao plano de dados. Os diferentes tipos de sinalização isolam seus espaços de roteamento por meio do envelope unificado de mensagens `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: inicialização de sessão e negociação de metadados multipath
- `0x0100..=0x01FF`: troca de perfis de capacidade de hole punching e coordenação anticolisão entre as duas extremidades
- `0x0200..=0x02FF`: sinalização de hole punching cooperativo em múltiplas portas UDP Cone
- `0x0300..=0x03FF`: previsão de portas de NAT simétrico e sinalização de hole punching por varredura de portas
- `0x0400..=0x04FF`: sinalização de coordenação para abertura TCP simultânea
- `0x8000..=0xFFFF`: extensões de controle personalizadas para aplicações de camada superior

```mermaid
sequenceDiagram
  participant A as Nó A (mpath-hio / simulação)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Nó B

  A->>Ctl: estabelecer canal de controle da conexão (SSH stdio / retransmissor / conexão direta)
  Ctl-->>B: estabelecer canal de controle bidirecional confiável
  Note over A,B: caminho de contingência pronto; a sessão pode ser estabelecida sem espera via RelayLink

  par Fase 1: troca de perfis e decisão de papéis (0x0100)
    A->>B: PunchProfile (NatType, endereços candidatos, local_nonce)
    B->>A: PunchProfile (NatType, endereços candidatos, remote_nonce)
  end
  Note over A,B: quando ambos os lados iniciam hole punching simultaneamente, a comparação local_nonce > remote_nonce resolve o impasse anticolisão sem manter estado

  alt Condições de conexão direta atendidas
    Note over A,B: estratégia selecionada segundo a matriz NAT 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: sinalização de temporização coordenada PunchStrategy::initiate
    B-->>A: PunchStrategy::respond responde e vincula o socket local
    A<-->B: sondagem concorrente com o mesmo handle e validação de PunchPacket
    Note over A,B: transferência de Vec<PunchedPath> ao mpath-core para agregação multipath, sem troca de fd
  else bloqueio por NAT simétrico ou recuo após tempo limite do caminho
    Note over A,B: entra em backoff e proteção por lista de bloqueio, mantendo o RelayLink como caminho de contingência
  end
```

## Design assíncrono e zero-copy

- Transferência de propriedade baseada em conclusão: `AsyncLink<B: OwnedBuf>` devolve a propriedade do buffer pela mesma via por meio de `send_to(dst, buf)` e `recv_from(buf)`. Em conjunto com `SlabPage` e `LocalSlabPool`, isso elimina alocações de heap em regime permanente, ativa automaticamente o processamento em lote com `UDP_SEGMENT` no Linux e funciona de forma transparente no Windows e no macOS.
- Desacoplamento entre plano de controle e plano de dados: `ControlBootstrap` e `ControlChannel` são responsáveis apenas pelo estabelecimento da conexão para sinalização inicial e pela distribuição de mensagens sem acoplamento, adaptando-se a SSH stdio, retransmissores, transportes personalizados ou inicialização por conexão direta.
- Hole punching simétrico e conectável: `PunchStrategy<B, H>` encapsula de forma unificada `initiate` no lado ativo e `respond` no lado passivo. As estratégias Cone, Sym (incluindo a matriz de sockets EasyTier 84/25 e a pulverização de portas LCG durante todo o ciclo) e abertura TCP simultânea são integradas ao `mpath-punch`. O `DualStackProfile` executa simultaneamente disputas concorrentes por quatro canais independentes: IPv4 público, IPv6 público, IPv4 de overlay/intranet (Tailscale / LAN) e IPv6 de overlay. A sessão é estabelecida no primeiro canal bem-sucedido, e os demais são agregados dinamicamente online por meio do `HioMpPathAdder`. A MTU do caminho usa famílias de sondagem diferenciadas para IPv4 `1340->1472 B` e IPv6/overlay `1200->1452 B`, combinando a proteção `dont_frag_ok`, a redução do limite superior com zero RTT ao ocorrer `EMSGSIZE` e a detecção de buracos negros em fluxos mistos para reduzir o nível e sondar novamente conforme necessário.
- Multipath assíncrono sem bloqueio e escalonamento de congestionamento por fluxo: cada caminho bloqueado é drenado de forma assíncrona por uma tarefa TX independente, eliminando o bloqueio de head-of-line causado por caminhos lentos. O `StreamClass` atribui `Highspeed` a fluxos de alta taxa de transferência e vídeo sob demanda (com gradiente de atraso desacoplado da perda aleatória de pacotes e desbloqueio adaptativo de novas sondagens com limitação de taxa trTCM), e `Smooth` a fluxos de sincronização em segundo plano. Em conjunto com o escalonamento ECF/BLEST para RTTs heterogêneos, evita o bloqueio por reordenação quando a Internet pública e túneis de baixa latência são usados simultaneamente. Os subcaminhos TCP que declaram `RELIABLE_STREAM` ignoram a retransmissão em nível de pacote e o controle de congestionamento secundário.

## Seleção de simulação de rede e estrutura integrada

A seguir, uma comparação entre soluções comuns de simulação de rede em Rust:

| Solução                  | Mecanismo de execução                                                                 | Camada aplicável                                              | Compatibilidade com `hio` e máquinas de estado de transporte                                                                                                                                     |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Relógio virtual determinístico e filas combináveis                                    | Pilhas de protocolos UDP / QUIC                               | É a abordagem mais próxima, mas não se adapta nativamente a `AsyncLink<OwnedBuf>` e à matriz NAT multipath                                                                                       |
| `turmoil`                | Intercepta `tokio::net` para injetar atraso e perda de pacotes                        | Serviços distribuídos Tokio                                   | Vinculado ao `tokio`, não é aplicável a sans-I/O e `hio`                                                                                                                                         |
| `madsim`                 | Substitui o runtime Tokio e assume o controle do relógio e das fontes aleatórias      | Testes determinísticos de clusters Tokio                      | Fortemente vinculado ao `tokio`, introduz acoplamento intenso ao runtime                                                                                                                         |
| `Linkem`                 | `netns` do Linux e interfaces de rede virtuais `netem` do kernel                      | Testes de estresse de caixa-preta com binários reais no Linux | Depende de privilégios root no Linux e não permite reprodução local com precisão de milissegundos no macOS                                                                                       |
| [mpath-sim](./mpath-sim) | Relógio determinístico de eventos discretos, `LinkProfile` e NAT virtual de 9 estados | Núcleo do protocolo, máquina de hole punching e drivers `hio` | Nenhuma dependência externa de runtime; permite reproduzir em até 10 s, com precisão de milissegundos, perda de pacotes em WAN, limitação de taxa por token bucket de ISP e hole punching de NAT |

O pacote de simulação define `publish = false` no `Cargo.toml`. Os problemas são primeiro reproduzidos e corrigidos offline no [mpath-sim](./mpath-sim) e só depois testados em campo na Internet pública com várias máquinas.

## Lista de módulos

O workspace contém 17 pacotes de alta coesão, com todas as verificações estáticas que proíbem `Arc` / `Mutex` / variáveis atômicas e exigem `ihash` em todo o código ativadas:

### Camada de interfaces básicas e protocolos

- [mpath-codec](./mpath-codec): codec binário que define `Reader`, `Writer`, `Encode` e `Decode`.
- [mpath-link](./mpath-link): modelo de endereços de enlace e bits de capacidade sem acoplamento ao runtime, que define o `AsyncLink<B: OwnedBuf>` assíncrono e zero-copy.
- [mpath-ctl](./mpath-ctl): abstrações desacopladas para estabelecimento de conexões no plano de controle e canais de sinalização, que definem `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` e `ControlMsg` particionado por domínios.
- [mpath-doh](./mpath-doh): resolvedor DoH RFC 8484 multifonte baseado em `hio`, com listas de permissão integradas de IPs de bootstrap nacionais e internacionais, corrida com requisições redundantes e filtragem de envenenamento.
- [mpath-nat](./mpath-nat): modelo `NatType` de 9 estados, codec STUN RFC 5389, `NatClassifier` e codecs sem estado para NAT-PMP (RFC 6886) / PCP (RFC 6887).
- [mpath-pubip](./mpath-pubip): detecção dual-stack de IPv4 / IPv6 público, extração segregada por categoria de endereços de redes de overlay (Tailscale/WireGuard), BT IPv6 Mainline DHT (BEP 32 / BEP 42) e inicialização a frio por meio de espelhos universitários, monitoramento multiplataforma de eventos de desconexão e cache SPSC entre núcleos.
- [mpath-obfs](./mpath-obfs): oferece cabeçalho de ofuscação `ihash` ultrarrápido (20 bytes) e AEAD `AES-128/256-GCM` / `AEGIS-128L` de passe único com aceleração de hardware (32 bytes), combinados com demultiplexação de sessões `O(1)` e proteção antirrepetição por janela deslizante de `2048` bits.

### Camadas de controle de congestionamento, núcleo, hole punching e runtime

- [mpath-cc](./mpath-cc): mecanismo de controle de congestionamento com enumeração estática de múltiplas estratégias (`Congestion` eleva o `CoreState` compartilhado e abrange as estratégias `Highspeed`, `Smooth`, `Balanced` e `Fixed`, além da alternância dinâmica).
- [mpath-core](./mpath-core): máquina de estados ARQ multipath puramente sans-I/O, com espaço independente de numeração de pacotes, rastreamento de pacotes em trânsito por anel de comprimento fixo `FlightRing`, bitmap deslizante `RecvBitmap`, `SNACK` de 64 bits entre caminhos, redução de frequência por `ACK_FREQUENCY`, retirada por `SkipSeq`, desvio `RELIABLE_STREAM`, clonagem microrredundante de pacotes finais e caminho de recepção zero-copy `on_datagram_bytes`.
- [mpath-punch](./mpath-punch): coordenação de hole punching concorrente dual-stack e implementação de múltiplas estratégias, com `DualStackProfile`, `PunchCoordinator` e estratégias integradas para Cone UDP (`0x0200`), varredura preditiva em NAT simétrico (`0x0300`) e abertura TCP simultânea (`0x0400`).
- [mpath-hio](./mpath-hio): runtime assíncrono zero-copy de núcleo único e transportes baseados em `hio`, que oferecem `SlabPage`, `LocalSlabPool`, transmissão e recepção em lote e offload de `UDP_SEGMENT` / `ECN_ECT0`, `MuxTimerWheel` com bitmap de 4 níveis, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, adição dinâmica de caminhos em operação com `HioMpPathAdder`, recuperação de slots de caminhos inativos e `MpShardHandle`.
- [mpath-boot](./mpath-boot): camada reutilizável de inicialização com hole punching dual-stack em 4 canais, corrida UDP, abertura TCP simultânea, agregação dinâmica e roaming, para integração direta por ferramentas de camada superior como `msync` e `bbb`.
- [mpath-ssh](./mpath-ssh): canal assíncrono do plano de controle SSHv2 implementado nativamente com `hio`, capaz de transportar `ControlMsg` por fluxos padrão sem criar um processo `ssh` externo.

### Pacotes de terminais de aplicação, mecanismo de sincronização e simulação

- [bbb-term](./bbb-term): máquina de estados de terminal sem dependências de runtime (analisador VT, cálculo de diferenças na grade Screen, renderização incremental ANSI e mecanismo de eco especulativo local).
- [bbb](./bbb): terminal interativo multiplataforma multipath para redes instáveis e ferramenta de execução de comandos de linha única, que combina hole punching em todos os canais pelo `mpath-boot`, eco preditivo pelo `bbb-term` e reconexão automática transparente.
- [msync](./msync): mecanismo de sincronização incremental multipath de alta velocidade baseado em fragmentação FastCDC, comparação de resumos por intervalo, envio direto incremental com zero RTT, `Rc<[ChunkMeta]>` e `ComputePool` SPSC por núcleo, repasse transparente adaptativo de `zstd`, inicialização de controle por SSH, pool fixo de múltiplas portas com aleatoriedade do sistema operacional e concorrência UDP/TCP desacoplada.
- [mpath-sim](./mpath-sim): pacote de simulação determinística de rede por eventos discretos, limitação de taxa por token bucket de ISP, retransmissor multiplexado `RelayLink` com `ChannelData`, NAT virtual de 9 estados, injeção de falhas de ponta a ponta e testes de hole punching de NAT (`publish = false`).
