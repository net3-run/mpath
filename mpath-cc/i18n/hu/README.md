# Több útvonalú torlódás-irányítás

Minden logikai útvonalhoz I/O-mentes, allokáció-mentes, trait-objektum-mentes torlódás-irányítást biztosít: bemenetként megerősítési, csomagveszteségi és időtúllépési mintákat fogad, kimenetként ablakot, pacing-et és küldési döntést ad. Az időt a hívó oldal `Instant` formájában adja, a vezérlő nem indít időzítőt.

Egy kapcsolathoz tartozó több útvonal különálló példányt hordoz. A négy algoritmus `match`-tel történik statikus dispatch, futás közben helyben átkapcsolhatók, és örökölik az ablakot, az RTT-t, az úton lévő byte-okat és a pacing-állapotot.

## Teljesítmény-összehasonlítás

${ ./bench/overview.md }

## Hasálat és interfész

```rust
//! Megerősítési és csomagveszteségi minták beküldését, küldési döntések feldolgozását és a torlódás-irányítási mód helyben történő átkapcsolását mutatja be.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // A transport-réteg egy útvonal-megerősítési minta bejelentését
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Az ütemező lekérdezi, hogy jelenleg lehet-e küldeni, és mi az egyetlen batch kitörési felső korlátja
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Futás közbeni helyben történő módváltás, az ablak, RTT, úton lévő byte-ok és pacing-állapot megőrzésével
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Egy csomagveszteségi esemény miatt a Balanced ablaka visszalép
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // A következő átkapcsoláskor a csökkentett ablakot örökli, nem pedig újból lassú indítással indul
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstruálás és átkapcsolás

A `Congestion::new(mode, cfg, now)` a megadott módú vezérlőt hozza létre, a `with_default(cfg, now)` a `Highspeed` módot használja, a `new_with_tuning` a nagysebességű motor paramétereit is megadja, a `from_core` meglévő `CoreState`-ből állít vissza.

A `switch_mode(mode, now)` helyben cseréli az algoritmust, és `SwitchEvent`-et ad vissza, amelyben szerepel a régi mód, az új mód és az örökölt `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight` és `pacing_rate`.

A `mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` a belső állapot lekérdezésére vagy migrálására szolgál.

### Esemény-bemenetek

Az `AckSample` mezői: `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` és `delivered_time`; az `ack_delay`-t a várakozási késleltetésből vonják le. Az `on_ack` egyetlen megerősítést küld, az `on_ack_with` / `on_ack_rate` további sebességmintát is tartalmazhat.

A `LossSample` `persistent` mezője azt jelzi, hogy egy felépítő kör még nem javította. Az `on_loss` csomagveszteséget küld, az `on_loss_detail(sample, repeat_loss)` a `repeat_loss`-szal jelzi, hogy az újraküldött csomag ismét elvész (LADR); a felépítő hűtési időszakban az ismételt csomagveszteség nem ismételi meg az ablakcsökkentést.

Az `on_timeout(now)` törli az úton lévő byte-okat, az ablak alsó korlátra csökken, és új felderítés indul. Az `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` az ECN torlódási jelöléseket kezeli, a `refund_spurious_loss(byte)` a hamis csomagveszteséget visszatéríti.

### Küldési nyilvántartás és lekérdezés

Az `on_sent(byte)` a hálózati kártyának átadott byte-számot rögzíti; az `on_sent_at(byte, now)` a küldési időpontot is rögzíti a pacing számításához; az `on_overhead_at` a fejléces overhead-vel együtt vett küldési mennyiséget rögzíti.

A `decision(now)` `SendDecision`-t ad vissza:

- `can_send`: hogy az úton lévő byte-ok kisebbek-e az ablaknál.
- `pacing_delay`: mennyit kell várni a következő pacing-nyitásig.
- `cwnd`, `inflight`: a jelenlegi ablak és az úton lévő byte-ok.
- `burst_byte_max`: az egyetlen batch kitörés felső korlátja, `min(beállított felső határ, cwnd)`; a `Smooth` mód 8 KiB-re szorítja. A hívó oldalnak továbbra is az útvonal MTU-jával és a küldési sor szabad kapacitásának minimumát kell venni.

A `pto()` az újraküldési időtúllépés becslését adja vissza, nincs minta esetén másodperccel; a `pacing_wait_for(byte, now)` a megadott byte-szám elküldéséhez szükséges várakozási időt adja vissza.

A `snapshot()` `CongestionSnapshot`-ot ad vissza, amely tartalmazza a `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` és `state` mezőket. A `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` gyors hozzáférést biztosít.

### Módok

| Mód         | Megközelítés                                                                                         | Felhasználás                            |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | sávszélesség és minimális RTT becslés, ProbeBw körözés és ProbeRtt ablakcsökkentő felderítés         | nagy fájlok, mentések                   |
| `Smooth`    | a várakozási késleltetést a célértékhez közelebb viszi, periodikusan frissíti a bázis RTT-t          | háttérfrissítés, videó, játék           |
| `Balanced`  | lassú indítás, köbös növekedés, RFC 9438 csomagveszteségi visszaállás (beta = 0,7) és felépítő hűtés | alapértelmezett általános               |
| `Fixed`     | fix ablak és fix pacing-sebesség                                                                     | korlátozott hálózat, determinista teszt |

A `Highspeed` a szállított sávszélesség, a várakozási késleltetés gradiense és a csomagveszteségi meredekség alapján állítja a pacing-et. Ha a várakozási késleltetés 10 ms alatt marad és nem nő, véletlen csomagveszteségként kezeli: az ablak nem változik, a pacing a `sávszélesség / (1 - veszteségi ráta)` értékre kompenzál, felső határ +25%, a tényleges veszteséget a szelektív újraküldés pótolja. ISP token bucket levágás felismerése után a mérési sebességet rögzíti, a sebességkorlátozás feloldásakor `2x → 4x → 8x` lépcsőkben felderít.

A `Smooth` várakozási késleltetése `rtt - min_rtt - ack_delay`, ha nem lép túl a célértéken és a csomagveszteség nem romlik, kihagyja a felezést; a bázis RTT 60 másodperces ablakban frissül. Az egyetlen batch kitörés felső korlátja fixen 8 KiB.

A `Fixed` figyelmen kívül hagyja a megerősítések és a csomagveszteség ablakra gyakorolt hatását, csak a statisztikákat frissíti; az újonnan létrehozott példány a beállításban megadott fix sebességet használja, futás közbeni átkapcsoláskor a jelenlegi pacing-sebességet követi.

### Beállítás

| Mező                 | Alapérték   | Jelentés                                  |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byte | Kezdeti ablak                             |
| `min_cwnd`           | 2 400 byte  | Ablak alsó korlát                         |
| `max_cwnd`           | 64 MiB      | Ablak felső korlát                        |
| `pacing_gain_ppm`    | 1 000 000   | Pacing-nyereség, tizedmilliomod egységben |
| `burst_byte_max`     | 64 KiB      | Egyszeri kitörés felső korlát             |
| `target_queue_delay` | 10 ms       | A `Smooth` cél várakozási késleltetése    |

A `Fixed` módban a `pacing_gain_ppm` a fix pacing-sebességet jelöli byte/másodperc egységben, nem pedig nyereséget. A `sanitized()` az ablakot és a célkésleltetést ésszerű határokba szorítja.

### Kódolás/dekódolás és numerikus eszközök

A `CongestionConfig`, `CongestionMode`, `CongestionState` és `CongestionSnapshot` a [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) `Encode` és `Decode` interfészét valósítja. A `Duration` mikromásodpercben `u64`-ként kódolódik, a mód és állapot `u8`-ként; a nem definiált enum-értékek hibát adnak vissza. A `SendDecision` és a `HighspeedTuning` csak helyi használatra szolgál, nem kerül a vonal-formátumba.

A `num` modul `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` elemeket biztosít, és 64 bites fixpontos aritmetikával kerüli el a szoftveres 128 bites osztást; a `time` modul `micro`-t biztosít; a `MinMax` egy O(1) csúszóablakos szélsőérték-szűrő. Ha saját magának kell megbecsülnie a szállítási sávszélességet, közvetlenül használhatja a `DeliveryRateEstimator`-t, valamint a `RateSample`-t és a `PktRateState`-et.

## Teljesítmény-értékelés részletei

${ ./bench/detail.md }
