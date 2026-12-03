# Mehrpfad-Stauvermeidung

Stellt für jeden logischen Pfad Stauvermeidung ohne I/O, ohne Allokation und ohne Trait-Objekte bereit: Eingang von ACK-, Verlust- und Timeout-Proben, Ausgang von Fenster, Pacing und Sendeentscheidung. Die Zeit wird vom Aufrufer als `Instant` übergeben, der Controller startet keine Timer.

Mehrere Pfade desselben Zusammenhangs halten jeweils eigene Instanzen. Vier Algorithmen werden per `match` statisch dispatched; während der Ausführung kann in-place umgeschaltet werden, wobei Fenster, RTT, In-Flight-Bytes und Pacing-Zustand übernommen werden.

## Leistungsvergleich

${ ./bench/overview.md }

## Nutzung und Schnittstelle

```rust
//! Demonstriert das Einreichen von ACK- und Verlustproben, den Konsum von Sendeentscheidungen und die In-Place-Umschaltung des Stauvermeidungsmodus.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transportprotokollebene meldet eine Pfad-ACK-Probe
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Scheduler fragt ab, ob gesendet werden kann und welches das Einzelsturm-Limit ist
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Modus in-place umschalten, dabei Fenster, RTT, In-Flight-Bytes und Pacing-Zustand beibehalten
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Ein Verlustereignis lässt das Balanced-Fenster zurückfahren
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Bei der nächsten Umschaltung wird das reduzierte Fenster übernommen, statt erneut in den langsamen Start einzutreten
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstruktion und Umschaltung

`Congestion::new(mode, cfg, now)` erstellt einen Controller im angegebenen Modus, `with_default(cfg, now)` verwendet `Highspeed`, `new_with_tuning` gibt zusätzlich Parameter für die Highspeed-Engine an, `from_core` stellt einen bestehenden `CoreState` wieder her.

`switch_mode(mode, now)` ersetzt den Algorithmus in-place und gibt ein `SwitchEvent` zurück, das den alten Modus, den neuen Modus sowie das übernommene `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` enthält.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` dienen zum Abfragen oder Migrations des internen Zustands.

### Ereigniseingaben

Die Felder von `AckSample` umfassen `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` und `delivered_time`; `ack_delay` wird aus der Warteschlangendelay abgezogen. `on_ack` reicht eine einzelne ACK ein, `on_ack_with` / `on_ack_rate` können zusätzliche Ratenproben mitliefern.

`persistent` in `LossSample` zeigt an, dass eine Wiederherstellungsrunde noch nicht abgeschlossen ist. `on_loss` meldet einen Verlust, `on_loss_detail(sample, repeat_loss)` markiert den erneuten Verlust eines erneut übermittelten Pakets per `repeat_loss` (LADR); wiederkehrender Verlust innerhalb der Wiederherstellungs-Abkühlphase reduziert das Fenster nicht erneut.

`on_timeout(now)` setzt In-Flight-Bytes auf null, reduziert das Fenster auf den Mindestwert und startet die Neuauskunft. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` verarbeitet ECN-Verlustemarkierungen, `refund_spurious_loss(byte)` gibt falsch positiv erkannte Verluste zurück.

### Sendebuchung und Abfrage

`on_sent(byte)` bucht die an die Netzwerkkarte übergebenen Bytes; `on_sent_at(byte, now)` protokolliert zusätzlich den Sendezeitpunkt für die Pacing-Berechnung; `on_overhead_at` bucht die Sendemenge einschließlich Header-Overhead.

`decision(now)` gibt ein `SendDecision` zurück:

- `can_send`: ob die In-Flight-Bytes unter dem Fenster liegen.
- `pacing_delay`: wie lange bis zum nächsten Öffnen des Pacing-Zeitfensters noch gewartet werden muss.
- `cwnd`, `inflight`: aktuelles Fenster und In-Flight-Bytes.
- `burst_byte_max`: Einzelsturm-Limit, als `min(Konfigurationslimit, cwnd)`; bei `Smooth` zusätzlich auf 8 KiB begrenzt. Der Aufrufer muss weiterhin das Minimum mit dem Pfad-MTU und dem Sendewarteschlangen-Saldo bilden.

`pto()` liefert die Schätzung für den Re-Transmission-Timeout, ohne Proben einen Sekundenwert; `pacing_wait_for(byte, now)` gibt an, wie lange gewartet werden muss, um die angegebenen Bytes zu senden.

`snapshot()` liefert ein `CongestionSnapshot` mit `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` und `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` bieten Direktzugriff.

### Modi

| Modus       | Ansatz                                                                                                         | Verwendung                              |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Schätzt Bandbreite und minimalen RTT, rotiert nach ProbeBw und führt ProbeRtt-Fensterreduktion durch           | Große Dateien, Backups                  |
| `Smooth`    | Bringt die Warteschlangendelay nahe am Zielwert, aktualisiert den Baseline-RTT zyklisch                        | Hintergrund-Updates, Video, Gaming      |
| `Balanced`  | Langsamer Start, kubisches Wachstum, RFC 9438 Verlustreduktion (beta = 0,7) und Wiederherstellungs-Abkühlphase | Standard-Allzweck                       |
| `Fixed`     | Fester Fensterwert und fixe Pacing-Rate                                                                        | Begrenzte Links, deterministische Tests |

`Highspeed` passt Pacing anhand der durchgelieferten Bandbreite, des Gradienten der Warteschlangendelay und der Verluststeigung an. Liegt die Warteschlangendelay unter 10 ms und steigt nicht, wird wie bei zufälligem Verlust behandelt: Das Fenster bleibt unverändert, Pacing kompensiert bis zu `Bandbreite / (1 - Verlustrate)`, Obergrenze +25 %, echte Verluste werden per selektiver Neusendung nachgeliefert. Wird ein ISP-Token-Bucket-Trimming erkannt, wird die gemessene Rate gesperrt; nach Aufhebung der Drosselung erfolgt die Neuauskunft in Schritten von `2x → 4x → 8x`.

Bei `Smooth` wird die Warteschlangendelay als `rtt - min_rtt - ack_delay` berechnet; wird das Ziel nicht überschritten und der Verlust verschlechtert sich nicht, wird die Halbierung übersprungen; der Baseline-RTT wird nach einem 60-Sekunden-Fenster aktualisiert. Das Einzelsturm-Limit ist auf 8 KiB festgelegt.

`Fixed` ignoriert den Einfluss von ACKs und Verlusten auf das Fenster und aktualisiert nur die Statistiken; neue Instanzen verwenden die konfigurierte Fixrate, bei Umschaltung während der Ausführung bleibt die aktuelle Pacing-Rate bestehen.

### Konfiguration

| Feld                 | Standardwert | Bedeutung                                              |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 Byte  | Initiales Fenster                                      |
| `min_cwnd`           | 2 400 Byte   | Fenster-Minimum                                        |
| `max_cwnd`           | 64 MiB       | Fenster-Maximum                                        |
| `pacing_gain_ppm`    | 1 000 000    | Pacing-Verstärkung, in Einheiten von einem Millionstel |
| `burst_byte_max`     | 64 KiB       | Einzelsturm-Limit                                      |
| `target_queue_delay` | 10 ms        | `Smooth`-Ziel-Warteschlangendelay                      |

Im Modus `Fixed` steht `pacing_gain_ppm` für eine fixe Pacing-Rate in Bytes pro Sekunde, nicht für eine Verstärkung. `sanitized()` begrenzt Fenster und Ziel-Verzögerung auf sinnvolle Bereiche.

### Kodierung und numerische Hilfsmittel

`CongestionConfig`, `CongestionMode`, `CongestionState` und `CongestionSnapshot` implementieren `Encode` und `Decode` aus [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` wird als Mikrosekunden-`u64` kodiert, Modus und Status als `u8`; undefinierte Aufzählungswerte liefern einen Fehler. `SendDecision` und `HighspeedTuning` werden ausschließlich lokal verwendet und sind nicht Teil des Drahtformats.

Das Modul `num` stellt `mul_div`, `mul_div_ppm`, `mul_div_ns` und `byte_per_sec` bereit und nutzt 64-Bit-Festpunktarithmetik, um Software-128-Bit-Division zu vermeiden; das Modul `time` stellt `micro` bereit; `MinMax` ist ein O(1)-Gleitfenster-Extremwertfilter. Um die Lieferbandbreite selbst zu schätzen, können `DeliveryRateEstimator` sowie `RateSample` und `PktRateState` direkt verwendet werden.

## Details der Leistungsbewertung

${ ./bench/detail.md }
