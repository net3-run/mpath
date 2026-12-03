# Control de congestión multirruta

Proporciona control de congestión para cada ruta lógica sin E/S, sin asignaciones y sin objetos trait: recibe muestras de confirmaciones, pérdidas y tiempos de espera, y genera la ventana, el pacing y las decisiones de envío. El llamador pasa el tiempo mediante `Instant`; el controlador no inicia temporizadores.

Cada ruta de una misma conexión mantiene una instancia independiente. Los cuatro algoritmos se resuelven mediante despacho estático con `match`; se puede cambiar de modo in situ durante la ejecución heredando la ventana, el RTT, los bytes en tránsito y el estado de pacing.

## Comparativa de rendimiento

${ ./bench/overview.md }

## Uso e interfaces

```rust
//! Demuestra cómo registrar muestras de confirmación y pérdida, consumir decisiones de envío y cambiar el modo de control de congestión in situ.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // La capa de transporte informa de una muestra de confirmación de la ruta
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // El planificador consulta si se puede enviar ahora y el límite de ráfaga por lote
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Cambia el modo in situ durante la ejecución, conservando la ventana, el RTT, los bytes en tránsito y el estado de pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Un evento de pérdida hace que Balanced reduzca su ventana
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Al cambiar de nuevo, hereda la ventana reducida en lugar de reiniciar el arranque lento
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Construcción y cambio de modo

`Congestion::new(mode, cfg, now)` crea un controlador con el modo indicado; `with_default(cfg, now)` usa `Highspeed`; `new_with_tuning` permite especificar además los parámetros del motor de alta velocidad; y `from_core` restaura a partir de un `CoreState` existente.

`switch_mode(mode, now)` sustituye el algoritmo in situ y devuelve `SwitchEvent`, que contiene el modo anterior, el nuevo y los valores heredados de `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight` y `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` sirven para consultar o migrar el estado interno.

### Entrada de eventos

Los campos de `AckSample` incluyen `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` y `delivered_time`; `ack_delay` se descuenta del retardo de cola. `on_ack` registra una única confirmación, mientras que `on_ack_with` / `on_ack_rate` pueden incluir muestras de tasa adicionales.

El campo `persistent` de `LossSample` indica que la pérdida persiste tras una ronda de recuperación. `on_loss` registra una pérdida; `on_loss_detail(sample, repeat_loss)` usa `repeat_loss` para marcar que un paquete retransmitido se ha vuelto a perder (LADR). Las pérdidas repetidas durante el enfriamiento de la recuperación no vuelven a reducir la ventana.

`on_timeout(now)` pone a cero los bytes en tránsito, reduce la ventana al mínimo y reanuda el sondeo. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` procesan las marcas de congestión ECN, y `refund_spurious_loss(byte)` revierte las pérdidas detectadas por error.

### Registro y consulta de envíos

`on_sent(byte)` registra los bytes entregados a la tarjeta de red; `on_sent_at(byte, now)` también anota el instante de envío para los cálculos de pacing; `on_overhead_at` registra el volumen enviado incluida la sobrecarga de las cabeceras.

`decision(now)` devuelve `SendDecision`:

- `can_send`: indica si los bytes en tránsito son inferiores a la ventana.
- `pacing_delay`: cuánto falta para que se abra la siguiente ventana de tiempo de pacing.
- `cwnd`, `inflight`: la ventana actual y los bytes en tránsito.
- `burst_byte_max`: límite por ráfaga, calculado como `min(límite_de_configuración, cwnd)`; `Smooth` lo reduce además a 8 KiB. El llamador debe seguir tomando el mínimo entre este valor, la MTU de la ruta y el espacio disponible en la cola de envío.

`pto()` devuelve la estimación del tiempo de espera para retransmisión, o un segundo si no hay muestras; `pacing_wait_for(byte, now)` devuelve el tiempo de espera necesario para enviar el número de bytes indicado.

`snapshot()` devuelve `CongestionSnapshot`, con `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` y `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state` y `loss_ppm` proporcionan acceso directo.

### Modos

| Modo        | Enfoque                                                                                                               | Uso                                              |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Estima el ancho de banda y el RTT mínimo, cicla por ProbeBw y realiza sondeos ProbeRtt reduciendo la ventana          | Archivos grandes, copias de seguridad            |
| `Smooth`    | Aproxima el retardo de cola al valor objetivo y actualiza periódicamente el RTT base                                  | Actualizaciones en segundo plano, vídeo y juegos |
| `Balanced`  | Arranque lento, crecimiento cúbico, retroceso por pérdidas según RFC 9438 (beta = 0.7) y enfriamiento de recuperación | Uso general predeterminado                       |
| `Fixed`     | Ventana fija y tasa de pacing fija                                                                                    | Enlaces restringidos, pruebas deterministas      |

`Highspeed` combina el ancho de banda de entrega, el gradiente del retardo de cola y la pendiente de pérdidas para ajustar el pacing. Si el retardo de cola es inferior a 10 ms y no aumenta, las pérdidas se tratan como aleatorias: la ventana no cambia y el pacing se compensa hasta `ancho_de_banda / (1 - tasa_de_pérdidas)`, con un límite de +25 %; las pérdidas reales se cubren mediante retransmisión selectiva. Tras detectar un recorte por el cubo de tokens del ISP, fija la tasa medida; al levantarse la limitación, sondea por escalones `2x → 4x → 8x`.

En `Smooth`, el retardo de cola es `rtt - min_rtt - ack_delay`; se omite la reducción a la mitad si no supera el objetivo y las pérdidas no empeoran. El RTT base se actualiza tras una ventana de 60 segundos. El límite por ráfaga se fija en 8 KiB.

`Fixed` ignora el efecto de las confirmaciones y las pérdidas sobre la ventana y solo actualiza las estadísticas; una instancia nueva usa la tasa fija de la configuración, mientras que al cambiar a este modo durante la ejecución conserva la tasa de pacing actual.

### Configuración

| Campo                | Valor predeterminado | Significado                              |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bytes         | Ventana inicial                          |
| `min_cwnd`           | 2 400 bytes          | Límite inferior de la ventana            |
| `max_cwnd`           | 64 MiB               | Límite superior de la ventana            |
| `pacing_gain_ppm`    | 1 000 000            | Ganancia de pacing, en partes por millón |
| `burst_byte_max`     | 64 KiB               | Límite por ráfaga                        |
| `target_queue_delay` | 10 ms                | Retardo de cola objetivo de `Smooth`     |

En el modo `Fixed`, `pacing_gain_ppm` representa una tasa de pacing fija, en bytes por segundo, no una ganancia. `sanitized()` ajusta la ventana y el retardo objetivo a intervalos razonables.

### Codificación, decodificación y utilidades numéricas

`CongestionConfig`, `CongestionMode`, `CongestionState` y `CongestionSnapshot` implementan `Encode` y `Decode` de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` se codifica como un `u64` de microsegundos, y los modos y estados como `u8`; los valores de enumeración no definidos devuelven un error. `SendDecision` y `HighspeedTuning` solo se usan localmente y no forman parte del formato de transmisión.

El módulo `num` proporciona `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, y utiliza aritmética de punto fijo de 64 bits para evitar la división de 128 bits por software; el módulo `time` proporciona `micro`; `MinMax` es un filtro de extremos de ventana deslizante O(1). Cuando necesites estimar por tu cuenta el ancho de banda de entrega, puedes utilizar directamente `DeliveryRateEstimator`, `RateSample` y `PktRateState`.

## Detalle de las pruebas de rendimiento

${ ./bench/detail.md }
