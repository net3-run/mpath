# Protocolo de Transferência Confiável Multi-Caminho

`MpSession` é uma máquina de estados de transferência confiável multi-caminho sem I/O: o chamador fornece datagramas recebidos e `Instant`, e obtém datagramas a enviar. O aperto de mão, o espaço de números de pacote independente por caminho, a retransmissão seletiva entre caminhos, o agendamento de fluxos e o controle de congestão são todos concluídos dentro da máquina de estados.

Na mesma sessão, é possível selecionar por fluxo o canal de envio `Control` / `Highspeed` / `Smooth`, e cada caminho mantém dois canais de controle de congestão: de alta velocidade e suave; os caminhos podem ser adicionados, aposentados, assumidos in loco e reatribuídos, para uso com múltiplas placas de rede, roaming e failover.

O núcleo não depende de runtime assíncrono. O formato de cabeamento reutiliza [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), os algoritmos de congestão reutilizam [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), os drivers assíncronos estão em [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) e [hio](https://atomgit.com/net3/hio).

## Desempenho

${ ./bench/overview.md }

## Uso e Interface

```rust
//! Demonstração de como criar dois pares de `MpSession` sem runtime em uma fila de loopback em memória e trocar dados.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Obtém os datagramas a enviar neste ciclo e os entrega ao par, pacote a pacote
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // O servidor pré-configura a porta local; o cliente adiciona ativamente o caminho do servidor
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Aperto de mão ida-e-volta até ambos entrarem em Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Abre um fluxo ordenado de alta velocidade, escreve e encerra
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Impulsiona a remontagem no par e obtém o bloco completo
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` cria a sessão; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` consultam o estado da conexão.

A entrada de dados é `on_datagram(path_id, &[u8], now)` e a sem cópia `on_datagram_bytes(path_id, Bytes, now)`, cujo valor de retorno é o número de bytes consumidos. A saída de dados é `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, ou o uso de `poll_transmit_into` de `TxSink` para escrever em local na pool de buffers do chamador. `next_timer(now)` retorna o próximo instante em que é necessário impulsionar.

Interface de fluxos: `open_stream(class, ordered)` cria o fluxo, `queue_send` / `queue_send_or_return` escrevem, `finish_stream` encerra o envio, `poll_chunk` obtém `Chunk { stream, data, fin }`, `set_stream_class` permite alternar o canal in loco para fluxos ativos.

Datagramas não confiáveis em nível de sessão são processados por `max_datagram_payload`, `queue_datagram` e `poll_datagram`.

### Gerenciamento de Caminhos

`add_path` / `add_path_with_caps` / `add_path_with_meta` adicionam caminhos e retornam o número do caminho. `add_path_with_meta` seleciona o MTU inicial e o limite de sondagem com base na família de endereços: IPv4 começa de 1340 bytes, limite 1472; IPv6 começa de 1200 bytes, limite 1452; com dica de jumbo, pode chegar a 8972. Com `MAY_FRAGMENT`, pula-se a sondagem ascendente; sem fragmentação, `on_path_emsgsize` reduz o limite superior com zero RTT e depois sonda para cima com passos de platô e paragem antecipada. Se pacotes pequenos passam normalmente mas grandes se perdem continuamente, detecta-se buraco negro, rebaixa-se para 1200 e re-sonda com backoff de 3, 8, 15 e 30 segundos.

- `add_path_at` assume in loco um slot aposentado com um novo enlace, preservando o estado dos números de pacote da linha.
- `retire_path` / `retire_stale_path` aposentam um caminho específico ou de longa ausência de resposta; `free_path_slot_cnt` consulta slots recuperáveis.
- `rebind_path` reatribui o par após mudança de endereço; `find_rebind_path` localiza caminhos reatribuíveis.
- `on_path_lost` marca o caminho como perdido; `drain_path` fecha após esvaziar pacotes em trânsito.
- `register_peer_addr` / `is_known_peer` mantêm endereços de par aceitos; `observed_addr` / `announce_observed_addr` tratam endereços observados por NAT.

### Fluxos, Congestão e Datagramas

`StreamClass` divide-se em `Control` (sinalização e diretório), `Highspeed` (lote em primeiro plano) e `Smooth` (plano de fundo e baixa latência); a ordem de agendamento é `Control > Highspeed > Smooth`, e `Smooth` mantém um piso anti-esmorecimento. `set_congestion_mode(mode, now)` alterna o modo `mpath-cc` para todos os caminhos não confiáveis.

`PathState` é `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` determina se ainda pode transportar tráfego. `CloseReason` distingue fechamento normal, tempo limite, ocupado, erro de protocolo, recusa, incompatibilidade de versão e incompatibilidade de sessão, entre outros.

### Observabilidade

`stats()` retorna `SessionStats`, incluindo estado, número da sessão, quantidade de caminhos, caminhos ativos, janela e bytes em trânsito, taxa de entrega e taxa de pacing, `srtt` mínimo, latência de fila máxima, pior taxa de perda, número de pacotes retransmitidos, buffer de recebimento e fila de envio.

`path_stat_into(&mut Vec<PathStat>)` preenche um snapshot por caminho, com campos como `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` oferecem consultas individuais.

### Formato de Cabeamento e FEC

O módulo `wire` exporta cabeçalho de 11 bytes, frames componíveis, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` e `PacketKind`, entre outros tipos, permitindo construir ou inspecionar pacotes fora da sessão.

O módulo `fec` exporta `FecEncoder`, `FecDecoder` e `FecParityFrame`, oferecendo correção forward de erros por grupo fora da sessão; `fec_group_len` e `fec_parity_cnt` de `MpConfig` controlam a proporção padrão dentro da sessão.

### Configuração

| Campo                              | Valor padrão   | Significado                                       |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | MTU inicial e máximo                              |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Janela da sessão                                  |
| `path_max`                         | 32             | Máximo de caminhos                                |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | ACK com atraso e menor frequência                 |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Keepalive e tempo limite de ociosidade            |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | Tamanho do grupo FEC e nº de pacotes de paridade  |
| `cc`                               | padrão         | Configuração de controle de congestão por caminho |

## Detalhes de Avaliação de Desempenho

${ ./bench/detail.md }
