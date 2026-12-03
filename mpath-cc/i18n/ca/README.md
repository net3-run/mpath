# Control d'engorjament multipasseu

Proporciona un control d'engorjament sense I/O, sense assignacions ni objectes de trait per a cada passeu lògic: accepta mostres de reconeixement, pèrdua de paquets i expiració de temps, i genera la finestra, el pacing i la decisió d'enviament. El temps es passa des del cridanter mitjançant `Instant`; el controlador no inicia temporitzadors.

Cada passeu d'una mateixa connexió manté una instància independent. Els quatre algoritmes es desprenen estàticament amb `match` i es poden canviar in situ en execució, heretant la finestra, l'RTT, els bytes en trànsit i l'estat del pacing.

## Comparació de rendiment

${ ./bench/overview.md }

## Ús i interfície

```rust
//! Mostra com enviar mostres de reconeixement i pèrdua de paquets, consumir decisions d'enviament i canviar in situ el mode de control d'engorjament.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // La capa de transport informa d'una mostra de reconeixement del passeu
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // El planificador consulta si es pot enviar ara i el límit de ráfega d'un únic lot
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Canvi de mode in situ en execució, conservant finestra, RTT, bytes en trànsit i estat del pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Un esdeveniment de pèrdua de paquets fa retrocedir la finestra de Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // En un canvi posterior s'hereta la finestra reduïda, en lloc de reiniciar l'inici lent
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Construcció i canvi de mode

`Congestion::new(mode, cfg, now)` crea el controlador del mode especificat, `with_default(cfg, now)` utilitza `Highspeed`, `new_with_tuning` especifica addicionalment els paràmetres del motor d'alta velocitat, i `from_core` restaura des d'un `CoreState` existent.

`switch_mode(mode, now)` substitueix l'algoritme in situ i retorna un `SwitchEvent` que inclou el mode anterior, el nou mode i els valors heretats de `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight` i `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning` i `core_ref` / `into_core` s'utilitzen per consultar o migrar l'estat intern.

### Entrada d'esdeveniments

Els camps d'`AckSample` inclouen `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` i `delivered_time`; l'`ack_delay` es resta del retard de cua. `on_ack` envia un sol reconeixement, mentre que `on_ack_with` / `on_ack_rate` poden incloure mostres addicionals de velocitat.

El camp `persistent` d'`LossSample` indica que un cicle de recuperació encara no ha corregit la pèrdua. `on_loss` envia una pèrdua de paquets, i `on_loss_detail(sample, repeat_loss)` marca amb `repeat_loss` que un paquet retransmès s'ha perdut de nou (LADR); durant el període de refredament de recuperació, les pèrdues repetides no redueixen la finestra addicionalment.

`on_timeout(now)` buida els bytes en trànsit, baixa la finestra fins al llindar inferior i reinicia la detecció. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` gestionen les marques d'engorjament d'ECN, i `refund_spurious_loss(byte)` retorna els paquets pèrdues mal interpretades.

### Registre i consulta d'enviament

`on_sent(byte)` registra el nombre de bytes lliurats a la controladora de xarxa; `on_sent_at(byte, now)` registra també el moment d'enviament, per al càlcul del pacing; `on_overhead_at` registra l'enviament inclòs el sobrecost dels capçalers.

`decision(now)` retorna un `SendDecision`:

- `can_send`: si els bytes en trànsit són inferiors a la finestra.
- `pacing_delay`: temps restant fins a la propera obertura de la finestra temporal de pacing.
- `cwnd`, `inflight`: finestra actual i bytes en trànsit.
- `burst_byte_max`: límit màxim de ráfega per enviament, calculat com a `min(límit de configuració, cwnd)`; `Smooth` el restringeix addicionalment a 8 KiB. El cridanter encara ha de prendre el mínim amb el MTU del passeu i la capacitat lliura de la cua d'enviament.

`pto()` retorna una estimació de l'expiració de retransmissió, un segon en absència de mostres; `pacing_wait_for(byte, now)` retorna el temps d'espera per enviar el nombre de bytes especificat.

`snapshot()` retorna un `CongestionSnapshot` que inclou `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` i `state`. Es proporcionen accessors ràpids per a `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state` i `loss_ppm`.

### Modes

| Mode        | Enfoque                                                                                                                 | Ús                                         |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Estima l'amplada de banda i el RTT mínim, rota segons ProbeBw i fa deteccions de reducció de finestra amb ProbeRtt      | Fitxers grans, còpies de seguretat         |
| `Smooth`    | Apropa el retard de cua al valor objectiu i actualitza el RTT de referència de forma periòdica                          | Actualitzacions en segon pla, vídeo, jocs  |
| `Balanced`  | Inici lent, creixença cúbica, retrocés per pèrdues segons RFC 9438 (beta = 0.7) i període de refredament de recuperació | General predeterminat                      |
| `Fixed`     | Finestra fixa i velocitat de pacing fixa                                                                                | Enllaços restringits, proves deterministes |

`Highspeed` ajusta el pacing combinant l'amplada de banda lliurada, el gradient del retard de cua i la pendent de pèrdues. Quan el retard de cua és inferior a 10 ms i no augmenta, es tracta com a pèrdua aleatòria: la finestra no canvia, el pacing es compensa fins a `amplada de banda / (1 - taxa de pèrdua)` amb un sostre del +25 %, i les pèrdues reals es cubren amb retransmissió selectiva. Un cop es detecta la retallada de cubella de tokens de l'operador, es fixa la velocitat realment mesurada; en alliberar el límit de velocitat, es fa una exploració escalonada `2x → 4x → 8x`.

El retard de cua de `Smooth` és `rtt - min_rtt - ack_delay`; quan no supera el llindar i les pèrdues no empitjoren, s'omés la reducció per la meitat. El RTT de referència es actualitza després d'una finestra de 60 s. El límit de ráfega individual és fix a 8 KiB.

`Fixed` ignora l'efecte dels reconeixements i les pèrdues sobre la finestra i només actualitza les estadístiques; una instància nova utilitza la velocitat fixa de la configuració, mentre que en canviar-hi en execució es manté la velocitat de pacing actual.

### Configuració

| Camp                 | Valor per defecte | Significat                         |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bytes      | Finestra inicial                   |
| `min_cwnd`           | 2 400 bytes       | Límit inferior de finestra         |
| `max_cwnd`           | 64 MiB            | Límit superior de finestra         |
| `pacing_gain_ppm`    | 1 000 000         | Guany de pacing, en parts per miló |
| `burst_byte_max`     | 64 KiB            | Límit de ráfega per enviament      |
| `target_queue_delay` | 10 ms             | Retard de cua objectiu de `Smooth` |

En mode `Fixed`, `pacing_gain_ppm` representa la velocitat de pacing fixa, en bytes per segon, no el guany. `sanitized()` tanca la finestra i el retard objectiu dins d'un rang raonable.

### Codificació i eines numèriques

`CongestionConfig`, `CongestionMode`, `CongestionState` i `CongestionSnapshot` implementen `Encode` i `Decode` de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` es codifica com a `u64` en microsegons, el mode i l'estat com a `u8`; els valors d'enumeració no definits retornen error. `SendDecision` i `HighspeedTuning` només s'utilitzen localment i no formen part del format de cable.

El mòdul `num` ofereix `mul_div`, `mul_div_ppm`, `mul_div_ns` i `byte_per_sec`, utilitzant aritmètica de coma fixa de 64 bits per evitar la divisió de 128 bits per programari; el mòdul `time` ofereix `micro`; `MinMax` és un filtre de valors extrems en finestra lliscant O(1). Quan calgui estimar per compte propi la banda de passada de lliurament, es pot fer servir directament `DeliveryRateEstimator` amb `RateSample` i `PktRateState`.

## Detall de l'avaluació de rendiment

${ ./bench/detail.md }
