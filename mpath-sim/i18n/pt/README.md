# Simulador de redes determinísticas e NAT

`mpath-sim` permite que protocolos multipath sejam executados inteiramente em memória: um relógio virtual avança eventos discretos, um gateway NAT de 9 estados define mapeamentos e filtros, e os links aplicam atraso, perda de pacotes e limitação de largura de banda conforme configurado. O mesmo código pode simular em milissegundos cenários de WAN de minutos, com resultados reproduzíveis.

Não se vincula a placas de rede reais nem depende de um tempo de execução assíncrono. Através do `SimWorld`, expõe nós, sockets, links e hosts de hole punching para serem acionados diretamente por testes unitários e casos de regressão.

## Uso e interfaces

```rust
//! Exemplo de conclusão do handshake e transmissão de um fluxo numa rede virtual determinística.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Uma semente fixa torna a perda de pacotes, a variação e a temporização totalmente reproduzíveis.
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // Vincula um socket virtual e obtém o endereço público do servidor.
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Avança o tempo virtual 2 ms de cada vez, até que ambos os lados completem o handshake.
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // Envia um fluxo e o lê no lado oposto, terminando com FIN.
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("Tempo virtual {:?} recebeu {} bytes", world.elapsed(), got.len());
  Ok(())
}
```

O código completo está em [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` cria um handle de mundo clonável; a mesma semente e sequência de operações produzem resultados idênticos.

- `add_node` / `add_node_with_nat`: adiciona um nó e seu comportamento de NAT, retornando o ID do nó.
- `bind_socket` / `bind_socket_with_mtu`: vincula um socket UDP ou TCP virtual a um nó.
- `node_pub_addr`: obtém o endereço público de um nó após o mapeamento NAT.
- `set_node_profile` / `set_socket_profile`: substitui os parâmetros do link.
- `set_blackout` / `set_socket_blackout`: simula interrupção do link.
- `rebind_nat`: faz com que um nó troque de IP público, cobrindo cenários de roaming.
- `node_stat`: lê as contagens acumuladas de envio e recebimento, perda de pacotes e ECN.
- `now` / `elapsed` / `advance_by` / `step`: avança o tempo virtual.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: captura de pacotes e rastreamento de cabeçalhos por pacote.

### `LinkProfile`

Descreve as características físicas e operacionais de um link unidirecional; os valores padrão correspondem a um link limpo de 20 ms:

- `prop_delay`, `jitter`: atraso de propagação e variação uniforme.
- `bw_bps`, `queue_byte_cap`: largura de banda de gargalo DropTail e limite da fila.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: bucket de tokens de taxa única ou dupla, capaz de descartar pacotes ou marcar ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: perda de pacotes independente e perda em rajadas via Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: desordem e picos de atraso de cauda pesada.
- `ack_compress_span`: combina ACKs pequenos.
- `blackout`, `block_udp`, `mtu`: interrupção do link, bloqueio apenas de UDP e blackhole de MTU do caminho.
- `codel_target`, `codel_interval`, `codel_ecn`: gerenciamento ativo de filas CoDel.
- `tcp_rto`: tempo de espera para retransmissão após a perda de um segmento em transporte TCP confiável.

`SimLinkStat` resume os bytes e pacotes enviados e recebidos em cada direção, além das causas de perda — aleatória, de fila, de bucket de tokens, NAT, MTU, CoDel e blackhole —, as marcações ECN e as contagens de retransmissão TCP.

### `SimNat`

`SimNat` é um gateway de estado real que roteia conforme o `NatType`: mantém mapeamentos independentes de endpoint para NATs do tipo cone, aloca portas com base na tupla de destino para NATs simétricos e implementa, respectivamente, filtros de entrada independentes de endpoint, relacionados ao endereço e relacionados à porta. `with_port_range` pode restringir ou ampliar o espaço de portas mapeadas, útil para criar cenários de simetria estrita.

### Acionamento de sessões

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: avança o envio, o recebimento e os temporizadores de um par de sessões.
- `drive_flow_li(world, flow_li, step)`: avança simultaneamente múltiplos `SimFlow`, compartilhando o mesmo nó de gargalo.
- `run_pair(world, future_a, future_b, max_sim_dur)`: realiza polling concorrente em dois futures no tempo virtual, adequado para fluxos assíncronos como hole punching.

### Hole punching e retransmissão

`world.host(node_id)` retorna um `SimPunchHost`, que implementa `mpath_punch::PunchHost` e permite que estratégias reais de hole punching sejam executadas em nós simulados. `SimControlPair::new(world, ep_a, ep_b, one_way)` gera um par de canais de controle com atraso de propagação, implementando simultaneamente `ControlChannel` e `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` adiciona um cabeçalho de 4 bytes `ChannelData` a qualquer link, usando o canal para multiplexar o tráfego de retransmissão; `RelayQueue::push_drop_oldest` e `PushOutcome` fornecem uma fila com limite e uma política de descarte, enquanto `ChannelDataHdr` cuida da codificação e decodificação do cabeçalho.

### Captura de pacotes e rastreamento

`PcapWriter` pode gerar arquivos no formato libpcap, facilitando a inspeção com o Wireshark; `SimPacketTrace` registra o nó, o tipo de pacote, o número de sequência e o comprimento de cada pacote enviado, permitindo verificar sobrecargas e a proporção de FEC.

### Crates relacionadas

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): Sessão sans-I/O a ser testada.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Abstração de link e buffer.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): Definições de tipo NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Execução da estratégia de "punching" em um host simulado.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): Implementação da mesma sessão em um ambiente de execução real.
