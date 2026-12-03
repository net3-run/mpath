# Controle de Congestionamento Multi-caminho

Fornece controle de congestionamento sem I/O, sem alocação e sem objetos trait para cada caminho lógico: recebe amostras de confirmação, perda e timeout, e produz janela, pacing e decisão de envio. O tempo é fornecido pelo chamador via `Instant`; o controlador não inicia timers.

Cada caminho de uma mesma conexão detém uma instância independente. Os quatro algoritmos são despachados estaticamente via `match`; durante a execução é possível alternar in place, herdando janela, RTT, bytes em trânsito e estado de pacing.

## Comparação de Desempenho

${ ./bench/overview.md }

## Uso e Interface

```rust
//! Demonstração de envio de amostras de confirmação e perda, consumo de decisões de envio e troca in place do modo de congestionamento.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // A camada de transporte reporta uma amostra de confirmação de caminho
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // O agendador consulta se é possível enviar e o limite de burst por lote
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Troca in place do modo durante a execução, preservando janela, RTT, bytes em trânsito e estado de pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Um evento de perda faz a janela de Balanced recuar
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Na próxima troca herda a janela reduzida, em vez de reiniciar o slow start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Construção e Alternância

`Congestion::new(mode, cfg, now)` cria um controlador no modo especificado; `with_default(cfg, now)` usa `Highspeed`; `new_with_tuning` especifica adicionalmente os parâmetros do motor de alta velocidade; `from_core` restaura a partir de um `CoreState` existente.

`switch_mode(mode, now)` substitui o algoritmo in place e retorna `SwitchEvent`, contendo o modo anterior, o novo modo e os valores herdados de `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` servem para consultar ou migrar o estado interno.

### Entrada de Eventos

Os campos de `AckSample` incluem `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` e `delivered_time`; `ack_delay` é subtraído do atraso de fila. `on_ack` registra uma confirmação individual; `on_ack_with` / `on_ack_rate` permitem anexar amostras de taxa adicionais.

`persistent` em `LossSample` indica que um ciclo de recuperação ainda não resolveu a perda. `on_loss` registra a perda de pacote; `on_loss_detail(sample, repeat_loss)` usa `repeat_loss` para marcar retransmissões que se perdem novamente (LADR). Perdas repetidas dentro do período de resfriamento de recuperação não reduzem a janela novamente.

`on_timeout(now)` zera os bytes em trânsito, reduz a janela ao limite inferior e reinicia a exploração. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` processam marcações de congestionamento ECN; `refund_spurious_loss(byte)` devolve pacotes perdidos por falsa detecção.

### Registro de Envio e Consulta

`on_sent(byte)` registra a quantidade de bytes entregues à placa de rede; `on_sent_at(byte, now)` registra também o momento do envio, para cálculo de pacing; `on_overhead_at` registra o volume enviado incluindo overhead de cabeçalho.

`decision(now)` retorna `SendDecision`:

- `can_send`: se os bytes em trânsito são menores que a janela.
- `pacing_delay`: tempo de espera até a próxima janela de pacing ser liberada.
- `cwnd`, `inflight`: janela atual e bytes em trânsito.
- `burst_byte_max`: limite de burst por lote, definido como `min(limite configurado, cwnd)`; `Smooth` restringe a 8 KiB. O chamador ainda deve tomar o mínimo com a MTU do caminho e a capacidade restante da fila de envio.

`pto()` retorna a estimativa de timeout de retransmissão; na ausência de amostras, é de um segundo. `pacing_wait_for(byte, now)` retorna o tempo de espera para enviar a quantidade de bytes especificada.

`snapshot()` retorna `CongestionSnapshot`, contendo `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` e `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` oferecem acesso rápido.

### Modos

| Modo        | Abordagem                                                                                                      | Aplicação                                   |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Estima largura de banda e RTT mínimo; rotaciona via ProbeBw e realiza probes de ProbeRtt com redução de janela | Arquivos grandes, backup                    |
| `Smooth`    | Aproxima o atraso de fila do valor alvo; atualiza periodicamente o RTT de referência                           | Atualizações em segundo plano, vídeo, jogos |
| `Balanced`  | Slow start, crescimento cúbico, recuo por perda conforme RFC 9438 (beta = 0,7) e resfriamento de recuperação   | Genérico padrão                             |
| `Fixed`     | Janela fixa e taxa de pacing fixa                                                                              | Links restritos, testes determinísticos     |

`Highspeed` ajusta o pacing com base na largura de banda entregue, no gradiente de atraso de fila e na inclinação de perdas. Quando o atraso de fila está abaixo de 10 ms e não sobe, o comportamento é tratado como perda aleatória: a janela permanece inalterada e o pacing é compensado para `largura de banda / (1 - taxa de perda)`, com teto de +25%; perdas reais são supridas por retransmissão seletiva. Ao detectar corte por token bucket do ISP, a taxa medida é travada; quando o limite é removido, a exploração segue a escada `2x → 4x → 8x`.

O atraso de fila de `Smooth` é `rtt - min_rtt - ack_delay`; se não exceder o alvo e as perdas não piorarem, a redução pela metade é omitida. O RTT de referência é atualizado a cada janela de 60 s. O limite de burst por lote é fixado em 8 KiB.

`Fixed` ignora o efeito de confirmações e perdas sobre a janela e atualiza apenas as estatísticas. Instâncias novas usam a taxa fixa da configuração; ao alternar para `Fixed` durante a execução, mantém a taxa de pacing atual.

### Configuração

| Campo                | Valor padrão | Descrição                                      |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bytes | Janela inicial                                 |
| `min_cwnd`           | 2 400 bytes  | Limite inferior da janela                      |
| `max_cwnd`           | 64 MiB       | Limite superior da janela                      |
| `pacing_gain_ppm`    | 1 000 000    | Ganho de pacing, em unidades de um milhãoésimo |
| `burst_byte_max`     | 64 KiB       | Limite de burst por lote                       |
| `target_queue_delay` | 10 ms        | Atraso de fila alvo de `Smooth`                |

No modo `Fixed`, `pacing_gain_ppm` representa a taxa de pacing fixa, em bytes por segundo, e não um ganho. `sanitized()` restringe a janela e o atraso alvo a um intervalo válido.

### Codificação/Decodificação e Ferramentas Numéricas

`CongestionConfig`, `CongestionMode`, `CongestionState` e `CongestionSnapshot` implementam `Encode` e `Decode` do [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` é codificado como `u64` em microsegundos; modo e estado são codificados como `u8`. Valores de enumeração não definidos retornam erro. `SendDecision` e `HighspeedTuning` são usados apenas localmente e não entram no formato de linha.

O módulo `num` fornece `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, usando aritmética de ponto fixo de 64 bits para evitar divisão de 128 bits em software; o módulo `time` fornece `micro`; `MinMax` é um filtro de extremos de janela deslizante O(1). Quando for necessário estimar a largura de banda de entrega por conta própria, é possível usar diretamente `DeliveryRateEstimator` com `RateSample` e `PktRateState`.

## Detalhes de Avaliação de Desempenho

${ ./bench/detail.md }
