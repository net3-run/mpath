# Control de conxestión multipasaxe

Control de conxestión sen I/O, sen asignación e sen obxectos trait para cada pasaxe lóxica: entra confirmacións, mostres de perda e de expiración; sae xanela, pacing e decisións de envío. O tempo pásao o chamador mediante `Instant`; o controlador non activa temporizadores.

Cada unha das múltiples pasaxes dunha conexión mantén unha instancia independente. Os catro algoritmos despáchanse estáticamente mediante `match`; en execución pódese conmutar in situ herdando a xanela, o RTT, os bytes en tránsito e o estado de pacing.

## Comparación de rendemento

${ ./bench/overview.md }

## Uso e interfaces

```rust
//! Demostra a presentación de confirmacións e mostres de perda, o consumo de decisións de envío e a conmutación in situ do modo de control de conxestión.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // A capa de transporte remite unha mostra de confirmación da pasaxe
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // O planificador consulta se é posible enviar agora e o tope de ráfaga nunha soa tanda
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Conmutación in situ do modo en execución, mantendo a xanela, o RTT, os bytes en tránsito e o estado de pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Un evento de perda fai que a xanela de Balanced retroceda
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Ao conmutar de novo herda a xanela xa reducida, sen reiniciar o inicio lento
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Construción e conmutación

`Congestion::new(mode, cfg, now)` crea o controlador no modo especificado; `with_default(cfg, now)` emprega `Highspeed`; `new_with_tuning` especifica ademais parámetros do motor de alta velocidade; `from_core` restaura desde un `CoreState` existente.

`switch_mode(mode, now)` substitúe in situ o algoritmo e devolve un `SwitchEvent` que contén o modo antigo, o novo modo e os valores heredados: `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` serven para consultar ou migrar o estado interno.

### Introdución de eventos

Os campos de `AckSample` inclúen `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` e `delivered_time`; de `ack_delay` deducese o atraso de cola. `on_ack` presenta unha confirmación individual; `on_ack_with` / `on_ack_rate` admiten ademais mostres de taxa adicionais.

O campo `persistent` de `LossSample` indica que unha ronda de recuperación aínda non resolveu a perda. `on_loss` presenta unha perda; `on_loss_detail(sample, repeat_loss)` marca con `repeat_loss` que un paquete retransmitido perdeu de novo (LADR); as perdas repetidas dentro do período de enfrío de recuperación non reducen a xanela por segunda vez.

`on_timeout(now)` baleira os bytes en tránsito, baixa a xanela ao límite inferior e reinicia o sondeio. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` processan as marcas de conxestión ECN; `refund_spurious_loss(byte)` devolve a perda espuria.

### Rexistro e consulta de envío

`on_sent(byte)` rexistra os bytes entregados á tarxeta de rede; `on_sent_at(byte, now)` rexistra tamén o instante de envío para o cálculo de pacing; `on_overhead_at` rexistra o volume de envío incluíndo a sobrecarga de cabecera.

`decision(now)` devolve `SendDecision`:

- `can_send`: se os bytes en tránsito son menores que a xanela.
- `pacing_delay`: canto tempo falta ata a apertura do seguinte intervalo de pacing.
- `cwnd`, `inflight`: xanela actual e bytes en tránsito.
- `burst_byte_max`: tope de ráfaga individual, obtido como `min(tope configurado, cwnd)`; `Smooth` acouta máis ata 8 KiB. O chamador debe seguir tomando o mínimo co MTU da pasaxe e a capacidade dispoñíbel da cola de envío.

`pto()` devolve a estimación da expiración de retransmisión; sen mostres, é dun segundo. `pacing_wait_for(byte, now)` devolve o tempo de espera necesario para enviar os bytes especificados.

`snapshot()` devolve `CongestionSnapshot` coas entradas `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` e `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` ofrecen acceso rápido.

### Modos

| Modo        | Achega                                                                                                   | Emprego                                       |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Estima a banda e o RTT mínimo; rotación ProbeBw e sondeio ProbeRtt de redución de xanela                 | Ficheiros grandes, copia de seguranza         |
| `Smooth`    | Achega o atraso de cola ao valor obxectivo; rexeneración periódica do RTT de base                        | Actualización en segundo plano, vídeo, xogos  |
| `Balanced`  | Inicio lento, crecemento cúbico, retroceso por perda RFC 9438 (beta = 0.7) e enfriamento de recuperación | Xeral por defeito                             |
| `Fixed`     | Xanela fixa e taxa de pacing fixa                                                                        | Enlaces con restricións, probas deterministas |

`Highspeed` axusta o pacing combinando a taxa de entrega, o gradiente do atraso de cola e a pendente da perda. Cando o atraso de cola é inferior a 10 ms e non sobe, trátase como perda aleatoria: a xanela non se movimenta, o pacing compénsase ata `banda / (1 - taxa de perda)` cun tope de +25 %, e as perdas reais cúmprense por retransmisión selectiva. Ao detectar un recorte do cubo de fichas do ISP, fíxase a taxa medida; ao levantarse a restrición, pódese sondear en esgares `2x → 4x → 8x`.

En `Smooth` o atraso de cola é `rtt - min_rtt - ack_delay`; se non se supera o límite e a perda non empeora, omítense as reducións á metade. O RTT de base rexénase tras unha xanela de 60 segundos. O tope de ráfaga individual fíxase en 8 KiB.

`Fixed` ignora o efecto das confirmacións e das perdas sobre a xanela e só actualiza as estatísticas; unha instancia nova emprega a taxa fixa da configuración, e ao conmutar en execución mantén a taxa de pacing actual.

### Configuración

| Campo                | Valor por defecto | Significado                              |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bytes      | Xanela inicial                           |
| `min_cwnd`           | 2 400 bytes       | Límite inferior da xanela                |
| `max_cwnd`           | 64 MiB            | Límite superior da xanela                |
| `pacing_gain_ppm`    | 1 000 000         | Ganancia de pacing, en partes por millón |
| `burst_byte_max`     | 64 KiB            | Tope de ráfaga individual                |
| `target_queue_delay` | 10 ms             | Atraso de cola obxectivo en `Smooth`     |

No modo `Fixed`, `pacing_gain_ppm` representa a taxa de pacing fixa, en bytes por segundo, e non unha ganancia. `sanitized()` acouta a xanela e o atraso obxectivo a un rango razoable.

### Codificación, decodificación e ferramentas numéricas

`CongestionConfig`, `CongestionMode`, `CongestionState` e `CongestionSnapshot` implementan `Encode` e `Decode` de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` codifícase en `u64` de microsegundos; modo e estado codifícanse en `u8`; os valores de enumeración indefinidos devolven un erro. `SendDecision` e `HighspeedTuning` só se usan localmente e non entran no formato de cable.

O módulo `num` proporciona `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, usando operacións de punto fixo de 64 bits para evitar a división de 128 bits por software; o módulo `time` proporciona `micro`; `MinMax` é un filtro de extremos de ventá deslizante O(1). Cando cómpre estimar por conta propia o ancho de banda de entrega, pódese usar directamente `DeliveryRateEstimator` xunto con `RateSample` e `PktRateState`.

## Detalle da avaliación de rendemento

${ ./bench/detail.md }
