# Controlul congestionii multipătru

Pentru fiecare cale logică, oferă un control al congestionii fără I/O, fără alocare, fără obiecte de trăsături: primește eșantioane de recunoaștere, pierdere de pachete și expirare, și produce fereastra, ritmizarea și decizia de trimitere. Timpul este transmis de apelant prin `Instant`; controllerul nu pornește timere.

Calele multiple ale aceleiași conexiuni dețin fiecare o instanță independentă. Cele patru algoritme sunt dispatchate static prin `match`; în timpul executării se pot comuta pe loc, moștenind fereastra, RTT, octeții în tranzit și starea de ritmizare.

## Compararea performanțelor

${ ./bench/overview.md }

## Utilizare și interfață

```rust
//! Demonstrează trimiterea de eșantioane de recunoaștere și pierdere, consumul deciziilor de trimitere și comutarea pe loc a modului de control al congestionii.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Stratul de transport raportează un eșantion de recunoaștere pe cale
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Programatorul interoghează dacă se poate trimite în prezent și limita de rafal pentru o singură serie
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Comutare pe loc a modului în timpul executării, păstrând fereastra, RTT, octeții în tranzit și starea de ritmizare
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Un eveniment de pierdere de pachete face ca fereastra Balanced să se retragă
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // La a doua comutare se moștenește fereastra redusă, nu o repornere lentă
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Construcție și comutare

`Congestion::new(mode, cfg, now)` creează un controller pentru modul specificat; `with_default(cfg, now)` utilizează `Highspeed`; `new_with_tuning` specifică suplimentar parametrii motorului de viteză mare; `from_core` restaurează dintr-o stare `CoreState` existentă.

`switch_mode(mode, now)` înlocuiește pe loc algoritmul și returnează un `SwitchEvent` care conține modul vechi, modul nou și valorile moștenite: `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` servesc la interogarea sau migrarea stării interne.

### Introducere evenimente

Câmpurile `AckSample` includ `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` și `delivered_time`; `ack_delay` se scade din întârzierea de coadă. `on_ack` trimite o singură recunoaștere; `on_ack_with` / `on_ack_rate` poate include eșantioane suplimentare de rată.

Câmpul `persistent` al `LossSample` indică faptul că o rundă de recuperare nu a reparat încă problema. `on_loss` trimite un eveniment de pierdere; `on_loss_detail(sample, repeat_loss)` marchează cu `repeat_loss` pierderea repetată a unui pachet retransmis (LADR); pierderile repetate în perioada de răcire a recuperării nu reduc fereastra de două ori.

`on_timeout(now)` golește octeții în tranzit, coboară fereastra la limita inferioară și redeschide explorarea. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` procesează markerii de congestie ECN; `refund_spurious_loss(byte)` restituie pierderile false.

### Înregistrare și interogare trimitere

`on_sent(byte)` înregistrează numărul de octeți predați interfeței de rețea; `on_sent_at(byte, now)` înregistrează și momentul trimiterii, pentru calculul ritmizării; `on_overhead_at` înregistrează volumul trimis inclusiv suprasarcina de antet.

`decision(now)` returnează un `SendDecision`:

- `can_send`: dacă octeții în tranzit sunt sub fereastra curentă.
- `pacing_delay`: cât trebuie așteptat până la deschiderea următoarei ferestre de ritmizare.
- `cwnd`, `inflight`: fereastra curentă și octeții în tranzit.
- `burst_byte_max`: limita de rafal pe singură serie, calculată ca `min(limita configurată, cwnd)`; `Smooth` o restrânge suplimentar la 8 KiB. Apellantul trebuie încă să ia valoarea minimă dintre MTU-ul căii și spațiul disponibil în coada de trimitere.

`pto()` returnează o estimare a timpului de așteptare pentru retransmisie; în lipsa eșantioanelor, o secundă. `pacing_wait_for(byte, now)` returnează timpul de așteptare necesar pentru trimiterea unui număr specific de octeți.

`snapshot()` returnează un `CongestionSnapshot` care conține `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` și `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` oferă acces rapid.

### Moduri

| Mod         | Principiu                                                                                                   | Utilizare                              |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Estimează banda și RTT-ul minim, rotește după ProbeBw și explorează cu reducerea fereștrii ProbeRtt         | Fișiere mari, copiere de rezervă       |
| `Smooth`    | Aproximează întârzierea de coadă la valoarea țintă, reîmprospătând periodic RTT-ul de referință             | Actualizări în fundal, video, jocuri   |
| `Balanced`  | Pornire lentă, creștere cubică, retragere la pierdere conform RFC 9438 (beta = 0,7) și răcire la recuperare | General, implicit                      |
| `Fixed`     | Fereastră fixă și rată de ritmizare fixă                                                                    | Linkuri limitate, testare deterministă |

`Highspeed` ajustează ritmizarea pe baza benzii livrate, a gradientului de întârziere de coadă și a pantei de pierdere. Când întârzierea de coadă este sub 10 ms și nu crește, se tratează ca pierdere aleatorie: fereastra rămâne neschimbată, ritmizarea se compensează la `bandă / (1 - rata_pierderii)`, cu plafon +25%; pierderile reale sunt compensate prin retransmisie selectivă. La identificarea decupării prin coș de jetoane ISP, se fixează rata măsurată; la ridicarea restricției, se explorează pe trepte `2x → 4x → 8x`.

Întârzierea de coadă pentru `Smooth` este `rtt - min_rtt - ack_delay`; dacă nu depășește ținta și pierderea nu se agravează, se omite halvarul. RTT-ul de referință se reîmprospătează după o fereastră de 60 de secunde. Limita de rafal pe singură serie este fixă, 8 KiB.

`Fixed` ignoră efectul recunoașterilor și pierderilor asupra fereștrii, actualizând doar statisticile; o instanță nouă folosește rata fixă din configurație, iar la comutare în timpul executării se păstrează rata de ritmizare curentă.

### Configurare

| Câmp                 | Valoare implicită | Semnificație                               |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 octeți     | Fereastra inițială                         |
| `min_cwnd`           | 2 400 octeți      | Limita inferioară a fereștrii              |
| `max_cwnd`           | 64 MiB            | Limita superioară a fereștrii              |
| `pacing_gain_ppm`    | 1 000 000         | Câștig de ritmizare, în zecimile de milion |
| `burst_byte_max`     | 64 KiB            | Limita de rafal pe singură serie           |
| `target_queue_delay` | 10 ms             | Întârzierea de coadă țintă pentru `Smooth` |

În modul `Fixed`, `pacing_gain_ppm` reprezintă rata fixă de ritmizare, în octeți pe secundă, nu un câștig. `sanitized()` limitează fereastra și întârzierea țintă la un interval rezonabil.

### Codificare-decodificare și utilitare numerice

`CongestionConfig`, `CongestionMode`, `CongestionState` și `CongestionSnapshot` implementează `Encode` și `Decode` din [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` se codifică ca microsecunde `u64`; modul și starea se codifică ca `u8`; valorile de enumerație nedefinite returnează eroare. `SendDecision` și `HighspeedTuning` sunt utilizate doar local și nu intră în formatul de linie.

Modulul `num` oferă `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, utilizând operații cu punct fix pe 64 de biți pentru a evita împărțirea pe 128 de biți în software; modulul `time` oferă `micro`; `MinMax` este un filtru de valori minime și maxime pe fereastră glisantă O(1). Atunci când este necesară estimarea autonomă a lățimii de bandă de livrare, se poate folosi direct `DeliveryRateEstimator` împreună cu `RateSample`, `PktRateState`.

## Detalii evaluări performanță

${ ./bench/detail.md }
