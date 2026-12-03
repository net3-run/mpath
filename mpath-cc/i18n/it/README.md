# Controllo di Congestione Multi-Percorso

Fornisce un controllo di congestione per ogni percorso logico senza I/O, senza allocazione e senza oggetti trait: in ingresso sample di ACK, perdite e timeout; in uscita finestra, pacing e decisioni di invio. Il tempo viene passato dal chiamante come `Instant`; il controller non avvia timer.

I percorsi della stessa connessione detengono ciascuno un'istanza indipendente. Quattro algoritmi sono disposti staticamente tramite `match`; in esecuzione la modalità può essere commutata in posto, ereditando finestra, RTT, byte in volo e stato di pacing.

## Confronto Prestazioni

${ ./bench/overview.md }

## Uso e Interfaccia

```rust
//! Dimostra la submit di sample di ACK e perdite, il consumo delle decisioni di invio e la commutazione in posto della modalità di controllo di congestione.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Il layer di trasporto riporta un sample di ACK del percorso
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Il scheduler interroga se è possibile inviare e il limite di burst per batch
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Commuta la modalità in posto a runtime, preservando finestra, RTT, byte in volo e stato di pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Un evento di perdita fa arretrare la finestra Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Alla commutazione successiva eredita la finestra ridotta, anziché ripartire lo slow start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Costruzione e Commutazione

`Congestion::new(mode, cfg, now)` crea un controller per la modalità specificata; `with_default(cfg, now)` usa `Highspeed`; `new_with_tuning` specifica inoltre i parametri del motore ad alta velocità; `from_core` ripristina da un `CoreState` esistente.

`switch_mode(mode, now)` sostituisce l'algoritmo in posto e restituisce un `SwitchEvent` contenente la modalità precedente, la nuova modalità e i valori ereditati di `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` servono a interrogare o migrare lo stato interno.

### Input di Eventi

I campi di `AckSample` includono `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` e `delivered_time`; `ack_delay` viene detratto dalla coda di ritardo. `on_ack` sottopone un singolo ACK; `on_ack_with` / `on_ack_rate` possono allegare ulteriori sample di velocità.

Il flag `persistent` di `LossSample` indica che un round di recupero non ha ancora riparato la perdita. `on_loss` sottopone una perdita; `on_loss_detail(sample, repeat_loss)` usa `repeat_loss` per segnalare che un pacchetto ritrasmesso è di nuovo perso (LADR); perdite ripetute durante il cooldown di recupero non riducono la finestra più volte.

`on_timeout(now)` azzerà i byte in volo, abbassa la finestra al limite inferiore e riparte la probing. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` gestiscono i marker di congestione ECN; `refund_spurious_loss(byte)` restituisce una perdita falsa.

### Registrazione e Query di Invio

`on_sent(byte)` registra i byte consegnati alla scheda di rete; `on_sent_at(byte, now)` registra anche l'istante di invio, utile al calcolo del pacing; `on_overhead_at` registra la quantità inviata includendo l'overhead di header.

`decision(now)` restituisce un `SendDecision`:

- `can_send`: se i byte in volo sono inferiori alla finestra.
- `pacing_delay`: quanto attendere prima dell'apertura della prossima finestra di pacing.
- `cwnd`, `inflight`: finestra corrente e byte in volo.
- `burst_byte_max`: limite di burst per singola batch, pari a `min(limite configurato, cwnd)`; `Smooth` restringe ulteriormente a 8 KiB. Il chiamante deve comunque prendere il minimo con MTU del percorso e capacità residua della coda di invio.

`pto()` restituisce la stima del timeout di ritrasmissione; un secondo in assenza di sample. `pacing_wait_for(byte, now)` restituisce il tempo di attesa per inviare il numero di byte specificato.

`snapshot()` restituisce un `CongestionSnapshot` contenente `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` e `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` offrono accesso rapido.

### Modalità

| Modalità    | Approccio                                                                                    | Caso d'uso                                  |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Stima banda e RTT minimo, rotazione via ProbeBw e probing di riduzione finestra via ProbeRtt | File grandi, backup                         |
| `Smooth`    | Avvicina il ritardo di coda al valore target, aggiornamento periodico del RTT di base        | Aggiornamenti in background, video, gaming  |
| `Balanced`  | Slow start, crescita cubica, back-off perdite RFC 9438 (beta = 0.7) e cooldown di recupero   | Predefinito generico                        |
| `Fixed`     | Finestra fissa e velocità di pacing fissa                                                    | Collegamenti vincolati, test deterministici |

`Highspeed` aggiusta il pacing in base a banda consegnata, gradiente del ritardo di coda e pendenza delle perdite. Con ritardo di coda sotto 10 ms e non in crescita, tratta come perdita casuale: finestra invariata, pacing compensato a `banda / (1 - tasso_perdita)`, tetto +25%; le perdite reali sono coperte da ritrasmissione selettiva. Dopo il rilevamento del clipping token-bucket ISP, blocca la velocità misurata; al rilascio del limite, esplora a gradini `2x → 4x → 8x`.

Il ritardo di coda in `Smooth` è `rtt - min_rtt - ack_delay`; se non superato e le perdite non peggiorano, si salta l'halving; il RTT di base viene aggiornato dopo una finestra di 60 secondi. Il limite di burst per batch è fisso a 8 KiB.

`Fixed` ignora l'effetto di ACK e perdite sulla finestra, aggiornando solo le statistiche; una nuova istanza usa la velocità fissa configurata; in commutazione a runtime eredita la corrente velocità di pacing.

### Configurazione

| Campo                | Valore predefinito | Significato                        |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byte        | Finestra iniziale                  |
| `min_cwnd`           | 2 400 byte         | Limite inferiore finestra          |
| `max_cwnd`           | 64 MiB             | Limite superiore finestra          |
| `pacing_gain_ppm`    | 1 000 000          | Guadagno pacing, in milionesimi    |
| `burst_byte_max`     | 64 KiB             | Limite di burst per batch          |
| `target_queue_delay` | 10 ms              | Ritardo di coda target di `Smooth` |

Nella modalità `Fixed`, `pacing_gain_ppm` rappresenta una velocità di pacing fissa in byte al secondo, non un guadagno. `sanitized()` vincola finestra e ritardo target a un intervallo ragionevole.

### Codifica e Utilità Numeriche

`CongestionConfig`, `CongestionMode`, `CongestionState` e `CongestionSnapshot` implementano `Encode` e `Decode` di [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` è codificato come microsecondi `u64`; modalità e stato sono codificati come `u8`; valori di enum non definiti restituiscono errore. `SendDecision` e `HighspeedTuning` sono solo locali e non entrano nel formato di linea.

Il modulo `num` fornisce `mul_div`, `mul_div_ppm`, `mul_div_ns` e `byte_per_sec`, utilizzando l'aritmetica a virgola fissa a 64 bit per evitare la divisione a 128 bit a livello software; il modulo `time` fornisce `micro`; `MinMax` è un filtro di valori min/max a finestra mobile in O(1). Quando è necessario stimare in autonomia la banda di consegna, è possibile utilizzare direttamente `DeliveryRateEstimator` insieme a `RateSample` e `PktRateState`.

## Dettagli Benchmark Prestazionali

${ ./bench/detail.md }
