# Višestazovna kontrola zagušenja

Za svaku logičku putanju pruža kontrolu zagušenja bez I/O-a, alokacija i trait objekata: ulaz su uzorci potvrda, gubitaka paketa i isteka vremena, a izlaz prozor, pacing i odluke o slanju. Pozivatelj prosljeđuje vrijeme kao `Instant`, a kontroler ne pokreće mjerače vremena.

Svaka od više putanja iste veze ima neovisnu instancu. Za četiri algoritma koristi se statičko usmjeravanje poziva putem `match`; tijekom rada mogu se mijenjati na mjestu uz nasljeđivanje prozora, RTT-a, bajtova u prijenosu i stanja pacinga.

## Usporedba performansi

${ ./bench/overview.md }

## Upotreba i sučelja

```rust
//! Prikazuje prijavu uzoraka potvrda i gubitaka, obradu odluka o slanju i promjenu načina kontrole zagušenja na mjestu.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Sloj prijenosa prijavljuje jedan uzorak potvrde putanje
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Raspoređivač provjerava može li se trenutno slati i gornju granicu naleta za jednu seriju
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Tijekom rada mijenja način na mjestu, zadržavajući prozor, RTT, bajtove u prijenosu i stanje pacinga
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Događaj gubitka paketa uzrokuje smanjenje prozora Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Prilikom ponovne promjene nasljeđuje se smanjeni prozor umjesto ponovnog sporog pokretanja
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Stvaranje i promjena načina rada

`Congestion::new(mode, cfg, now)` stvara kontroler navedenog načina rada, `with_default(cfg, now)` koristi `Highspeed`, `new_with_tuning` dodatno određuje parametre mehanizma `Highspeed`, a `from_core` obnavlja kontroler iz postojećeg `CoreState`.

`switch_mode(mode, now)` zamjenjuje algoritam na mjestu i vraća `SwitchEvent`, koji sadrži stari i novi način rada te naslijeđene vrijednosti `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` služe za dohvat ili migraciju unutarnjeg stanja.

### Ulazni događaji

Polja `AckSample` uključuju `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` i `delivered_time`; od kašnjenja u redu čekanja oduzima se `ack_delay`. `on_ack` prijavljuje pojedinačnu potvrdu, a `on_ack_with` / `on_ack_rate` mogu priložiti dodatne uzorke brzine.

Polje `persistent` u `LossSample` označava da gubitak nije otklonjen ni nakon jednog kruga oporavka. `on_loss` prijavljuje gubitak paketa, a `on_loss_detail(sample, repeat_loss)` pomoću `repeat_loss` označava ponovni gubitak retransmitiranog paketa (LADR); ponovljeni gubitci tijekom razdoblja hlađenja oporavka ne uzrokuju ponovno smanjenje prozora.

`on_timeout(now)` briše bajtove u prijenosu, spušta prozor na donju granicu i ponovno pokreće ispitivanje. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` obrađuju ECN oznake zagušenja, a `refund_spurious_loss(byte)` nadoknađuje pogrešno utvrđeni gubitak.

### Evidencija slanja i upiti

`on_sent(byte)` bilježi broj bajtova predanih mrežnoj kartici; `on_sent_at(byte, now)` istodobno bilježi trenutak slanja za izračun pacinga; `on_overhead_at` bilježi poslanu količinu uključujući režiju zaglavlja.

`decision(now)` vraća `SendDecision`:

- `can_send`: je li količina bajtova u prijenosu manja od prozora.
- `pacing_delay`: koliko je još potrebno čekati do otvaranja sljedećeg vremenskog prozora pacinga.
- `cwnd`, `inflight`: trenutni prozor i bajtovi u prijenosu.
- `burst_byte_max`: gornja granica jednog naleta, iznosi `min(konfigurirana gornja granica, cwnd)`; `Smooth` je dodatno sužava na 8 KiB. Pozivatelj je i dalje mora dodatno ograničiti prema MTU-ju putanje i preostalom kapacitetu reda za slanje, uzimajući najmanju vrijednost.

`pto()` vraća procjenu vremena isteka za retransmisiju, a bez uzoraka jednu sekundu; `pacing_wait_for(byte, now)` vraća vrijeme čekanja potrebno za slanje navedenog broja bajtova.

`snapshot()` vraća `CongestionSnapshot`, koji sadrži `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` i `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` omogućuju brz pristup.

### Načini rada

| Način rada  | Pristup                                                                                                                   | Namjena                                      |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Procjenjuje propusnost i najmanji RTT, kruži kroz ProbeBw i provodi ProbeRtt ispitivanje smanjenjem prozora               | Velike datoteke, sigurnosne kopije           |
| `Smooth`    | Približava kašnjenje u redu čekanja ciljnoj vrijednosti i povremeno osvježava osnovni RTT                                 | Pozadinska ažuriranja, video, igre           |
| `Balanced`  | Sporo pokretanje, kubični rast, smanjenje prozora pri gubitku prema RFC-u 9438 (beta = 0.7) i razdoblje hlađenja oporavka | Zadano, opće namjene                         |
| `Fixed`     | Fiksni prozor i fiksna brzina pacinga                                                                                     | Ograničene veze, deterministička ispitivanja |

`Highspeed` kombinira propusnost isporuke, gradijent kašnjenja u redu čekanja i nagib stope gubitaka paketa kako bi prilagodio pacing. Kada je kašnjenje u redu čekanja manje od 10 ms i ne raste, gubici se tretiraju kao slučajni: prozor ostaje nepromijenjen, pacing se nadoknađuje do `propusnost / (1 - stopa gubitka)`, najviše +25%, a stvarni gubici nadoknađuju se selektivnom retransmisijom. Nakon što prepozna oblikovanje prometa ISP-ovim spremnikom tokena, zaključava izmjerenu brzinu; kada se ograničenje brzine ukloni, provodi ispitivanje u stupnjevima `2x → 4x → 8x`.

Kašnjenje u redu čekanja za `Smooth` iznosi `rtt - min_rtt - ack_delay`; ako ne premašuje ograničenje i gubitak se ne pogoršava, preskače se prepolovljenje; osnovni RTT osvježava se nakon vremenskog prozora od 60 sekundi. Gornja granica jednog naleta fiksna je na 8 KiB.

`Fixed` zanemaruje utjecaj potvrda i gubitaka na prozor i ažurira samo statistiku; novostvorene instance koriste fiksnu brzinu iz konfiguracije, a pri prelasku tijekom rada zadržava se trenutna brzina pacinga.

### Konfiguracija

| Polje                | Zadana vrijednost | Značenje                                            |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bajtova    | Početni prozor                                      |
| `min_cwnd`           | 2 400 bajtova     | Donja granica prozora                               |
| `max_cwnd`           | 64 MiB            | Gornja granica prozora                              |
| `pacing_gain_ppm`    | 1 000 000         | Pojačanje pacinga, izraženo u milijuntim dijelovima |
| `burst_byte_max`     | 64 KiB            | Gornja granica jednog naleta                        |
| `target_queue_delay` | 10 ms             | Ciljno kašnjenje u redu čekanja za `Smooth`         |

U načinu rada `Fixed` `pacing_gain_ppm` predstavlja fiksnu brzinu pacinga u bajtovima po sekundi, a ne pojačanje. `sanitized()` ograničava prozor i ciljno kašnjenje na razuman raspon.

### Kodiranje i dekodiranje te numerički alati

`CongestionConfig`, `CongestionMode`, `CongestionState` i `CongestionSnapshot` implementiraju `Encode` i `Decode` iz [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` kodira se kao `u64` u mikrosekundama, a načini rada i stanja kao `u8`; za nedefinirane vrijednosti enumeracija vraća se pogreška. `SendDecision` i `HighspeedTuning` koriste se samo lokalno i ne ulaze u format prijenosa.

Modul `num` pruža `mul_div`, `mul_div_ppm`, `mul_div_ns` i `byte_per_sec`, koristi 64-bitnu fiksnu aritmetiku kako bi izbjegao softversko 128-bitno dijeljenje; modul `time` pruža `micro`; `MinMax` je O(1) filtar ekstrema kliznog prozora. Kada trebate sami procijeniti propusnost dostave, možete izravno koristiti `DeliveryRateEstimator` i `RateSample`, `PktRateState`.

## Detalji procjene performansi

${ ./bench/detail.md }
