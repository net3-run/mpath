# Kontrolli i ngushtimit për shumë rrugë

Ofron kontroll të ngushtimit pa I/O, pa caktim dhe pa objekte trait për çdo rrugë logjike: hyn parashemba konfirmimesh, humbjeje paketcash dhe kalimi kohor, del dritarë, pacing dhe vendime dërgimi. Koha kalohet nga thirrësi si `Instant`; kontrolluesi nuk nis asnjë hronator.

Çdo rrugë e të njëjtit lidhje mban një instancë të pavarur. Katër algoritmet ndahen statikisht me `match`; gjatë ekzekutimit mund të ndërrohen në vend duke trashëguar dritarën, RTT-in, bajtet në transit dhe gjendjen e pacing-ut.

## Krahasim i performancës

${ ./bench/overview.md }

## Përdorimi dhe ndërfaqja

```rust
//! Shfaq dorëzimin e parashembave të konfirmimit dhe humbjes, konsumimin e vendimeve të dërgimit dhe ndërrimin në vend të modelit të kontrollit të ngushtimit.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Shtresa e transportit raporton një parashembull konfirmimi rrugë
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Orarësi kërkon nëse mund të dërgohet aktualisht dhe kufirin e një vetëm burst-i
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Ndërron modelin në vend gjatë ekzekutimit, ruaj dritarën, RTT-in, bajtet në transit dhe gjendjen e pacing-ut
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Ngjarja e humbjes së një pakete bën që dritara Balanced të tërhiqet
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Te ndërrimi i dytë trashëgon dritarën e reduktuar, jo ri-nisjen e ngadaltë
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Ndërtimi dhe ndërrimi

`Congestion::new(mode, cfg, now)` krijon kontrolluesin për modelin e caktuar, `with_default(cfg, now)` përdor `Highspeed`, `new_with_tuning` cakton shtesë parametrat e motorit të shpejtë, `from_core` ripërtërit nga një `CoreState` ekzistuese.

`switch_mode(mode, now)` zëvendëson algoritmin në vend dhe kthen `SwitchEvent`, që përmban modelin e vjetër, modelin e ri dhe `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` e trashëguar.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` shërbejnë për pyetje ose migrim të gjendjes së brendshme.

### Hyrje ngjirjesh

Fushat e `AckSample` përfshijnë `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` dhe `delivered_time`; `ack_delay` zbritet nga vonesa e radhës. `on_ack` dorëzon një konfirmim të vetëm, `on_ack_with` / `on_ack_rate` mund të përcjellin parashemba shtesë ritmi.

`persistent` te `LossSample` tregon se një raund ripërtëritjeje ende s'është rregulluar. `on_loss` dorëzon humbjen, `on_loss_detail(sample, repeat_loss)` me `repeat_loss` shënon humbje të përsëritur të një pakete ripërsëritje (LADR); humbjet e përsëritura brenda periudhës së ftohes së ripërtëritjes nuk e zvogëlojnë dritarën përsëri.

`on_timeout(now)` zbraz bajtet në transit, dritara zbritet te kufiri i poshtëm dhe fillet eksplorim i ri. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` trajtojnë shenjat e ngushtimit ECN, `refund_spurious_loss(byte)` kthen humbjet e gabuara.

### Regjistrimi dhe kërkesa e dërgimit

`on_sent(byte)` regjistron numrin e bajteve të dhëna kartës rrjeti; `on_sent_at(byte, now)` shënon njëkohësisht momentin e dërgimit, për llogaritjen e pacing-ut; `on_overhead_at` regjistron sasinë e dërguar përfshirë koston e krahës.

`decision(now)` kthen `SendDecision`:

- `can_send`: nëse bajtet në transit janë më të mëdha se dritara.
- `pacing_delay`: sa kohë duhet pritur deri te hapja e radhës së dritares kohore të pacing-ut.
- `cwnd`, `inflight`: dritara aktuale dhe bajtet në transit.
- `burst_byte_max`: kufiri i një burst-i, marr `min(kufiri i konfiguruar, cwnd)`; `Smooth` e ngjesh sërish te 8 KiB. Thirrësi duhet edhe të marrë minimumin me MTU-në e rrugës dhe hapësirën e lirë të radhës së dërgimit.

`pto()` kthen vlerësimin e kalimit kohor të ripërsëritjes, një sekondë kur mungojnë parashemba; `pacing_wait_for(byte, now)` kthen kohën e nevojshme për të dërguar numrin e dhënë bajtesh.

`snapshot()` kthen `CongestionSnapshot`, me `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` dhe `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` ofrojnë akses të shpejtë.

### Modelet

| Modeli      | Qasja                                                                                                                | Përdorimi                                 |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Vlerëson gjerësinë e bandës dhe RTT-in minimal, rrotullon sipas ProbeBw dhe bën eksplorim me ulje dritareje ProbeRtt | skedarë të mëdha, kopyra rezervë          |
| `Smooth`    | Aproximon vlonen e radhës me vlerën e synuar, rinovon RTT-in bazë në mënyrë periodike                                | përditësime në prapaskenar, video, lojëra |
| `Balanced`  | Nisje e ngadaltë, rritje kubike, tërheqje humbjeje sipas RFC 9438 (beta = 0.7) dhe ftohje ripërtëritjeje             | parazgjedhje e përgjithshme               |
| `Fixed`     | Dritarë e fiksuar dhe ritëm pacing i fiksuar                                                                         | link me kufizime, teste përcaktuese       |

`Highspeed` rregullon pacing duke kombinuar gjerësinë e bandës së dorëzuar, gradientin e vlonës së radhës dhe pjerrtën e humbjes. Kur vonesa e radhës është nën 10 ms dhe nuk po rritet, trajtohet si humbje e rastësishme: dritara nuk lëviz, pacing kompensohet te `banda / (1 - norma e humbjes)`, kufi +25%, humbjet reale mbushen me ripërsëritje selektive. Pas njohjes së prerjes nga token-bucket i ISP, fiksohet ritmi i matur; kur limitimi hiqet, eksplorohet me hapa `2x → 4x → 8x`.

Vonesa e radhës te `Smooth` llogaritet si `rtt - min_rtt - ack_delay`; kur nuk ekalon kufirin dhe humbjet nuk keqësohen, anuhet zbritja në gjysmë; RTT-i bazë rinovohet pas një dritareje 60 sekondëshe. Kufiri i një burst-i është i fiksuar në 8 KiB.

`Fixed` e injoron ndikimin e konfirmimeve dhe humbjeve mbi dritarën, përditëson vetëm statistikat; instancat e reja përdorin ritmin e fiksuar nga konfigurimi, te ndërrimi gjatë ekzekutimit vazhdon me ritmin aktual të pacing-ut.

### Konfigurimi

| Fusha                | Vlera e parazgjedhur | Kuptimi                               |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bajta         | Dritara fillestare                    |
| `min_cwnd`           | 2 400 bajta          | Kufiri i poshtëm i dritares           |
| `max_cwnd`           | 64 MiB               | Kufiri i sipërm i dritares            |
| `pacing_gain_ppm`    | 1 000 000            | Fitimi i pacing, në njësi milionesh   |
| `burst_byte_max`     | 64 KiB               | Kufiri i një burst-i                  |
| `target_queue_delay` | 10 ms                | Vonesa e synuar e radhës për `Smooth` |

Në modelin `Fixed`, `pacing_gain_ppm` shprehet si ritëm fiks pacing, në njësibajta në sekondë, jo si fitim. `sanitized()` shtyn dritarën dhe vlonen e synuar brenda intervalit të arsyeshëm.

### Kodimi-diekodimi dhe mjete numerike

`CongestionConfig`, `CongestionMode`, `CongestionState` dhe `CongestionSnapshot` zbatojnë `Encode` dhe `Decode` nga [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` kodohet si mikrosekonda `u64`, modelet dhe gjendjet si `u8`; vlerat e padefinuara të enumerimeve kthejnë gabim. `SendDecision` dhe `HighspeedTuning` përdoren vetëm lokalisht dhe nuk hyjnë në formatin e telit.

Moduli `num` ofron `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, duke përdorur operacione me pikë fikse 64-bit për të shmangur pjesëtimin 128-bit në softuer; moduli `time` ofron `micro`; `MinMax` është një filtër ekstremesh me dritare rrëshqitëse O(1). Kur duhet të vlerësoni vetë gjerësinë e brezit të dorëzimit, mund të përdorni drejtpërdrejt `DeliveryRateEstimator` me `RateSample`, `PktRateState`.

## Detaje vlerësimi i performancës

${ ./bench/detail.md }
