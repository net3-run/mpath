# Monipolkuinen ahtaumanhallinta

Tarjoaa jokaiselle logiiselle polkulle ahtaumanhallintaa ilman I/O-operaatioita, muistiallokaatiota tai trait-olioita: syötteinä vahvistus-, pakkohäviö- ja aikakatkaisunäytteet, tuloksena ikkuna, pacing ja lähetyspäätös. Aika välitetään kutsujan `Instant`-tyypinä; hallinta ei käynnistä ajastimia.

Samasta yhteydestä peräisin olevat polut toimivat omilla erillisillä instansseillaan. Neljä algoritmia hajautetaan staattisesti `match`:illa; ajon aikana voi vaihtaa algoritmia paikallaan perien ikkunan, RTT:n, vireillä olevat tavut ja pacing-tilan.

## Suorituskyvyn vertailu

${ ./bench/overview.md }

## Käyttö ja rajapinnat

```rust
//! Esimerkki vahvistus- ja pakkohäviö näytteiden toimittamisesta, lähetyspäätösten käsittelystä ja ahtaumanhallintatilan paikallisesta vaihdosta.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Siirtokerros raportoi yhden polun vahvistusnäytteen
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Ajastaja kysyy, voidaanko lähettää nyt, ja yhden erän burst-yläraja
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Vaihdetaan tilaa ajon aikana paikallaan, säilyttäen ikkunan, RTT:n, vireillä olevat tavut ja pacing-tila
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Pakkohäviötilanne supistaa Balanced-tilan ikkunaa
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Seuraavassa vaihdossa periä supistettua ikkunaa eikä aloittaa uuden slow startin
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Luonti ja vaihto

`Congestion::new(mode, cfg, now)` luo hallintan määritetyllä tilalla, `with_default(cfg, now)` käyttää `Highspeed`-tilaa, `new_with_tuning` määrittää lisäparametreja korkean nopeuden moottorille ja `from_core` palauttaa olemassa olevasta `CoreState`-instanssista.

`switch_mode(mode, now)` korvaa algoritmin paikallaan ja palauttaa `SwitchEvent`-olion, joka sisältää vanhan tilan, uuden tilan sekä periytetyt `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight` ja `pacing_rate`-arvot.

`mode`, `cfg`, `tuning` / `set_tuning` ja `core_ref` / `into_core` käytetään sisätilan tarkistamiseen tai siirtämiseen.

### Tapahtumasyötteet

`AckSample`:n kentät sisältävät `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` ja `delivered_time`; `ack_delay` vähennetään jonottamisviiveestä. `on_ack` toimittaa yksittäisen vahvistuksen; `on_ack_with` / `on_ack_rate` voi liittää lisänopeusnäytteitä.

`LossSample`:n `persistent`-kenttä osoittaa, että palautuskaikki ei ole vielä korjautunut. `on_loss` toimittaa pakkohäviön; `on_loss_detail(sample, repeat_loss)` merkitsee `repeat_loss`-flagilla uudelleenlähetetyn paketin uudelleen katoamisen (LADR). Palautusviiveen aikana toistuva pakkohäviö ei supista ikkunaa toistuvasti.

`on_timeout(now)` tyhjentää vireillä olevat tavut, laskee ikkunan alarajaan ja käynnistää uudelleen tutkimuksen. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` käsittelee ECN-ahtausmerkinnät; `refund_spurious_loss(byte)` palauttaa virheellisen pakkohäviömerkinnän.

### Lähetysten rekisteröinti ja kyselyt

`on_sent(byte)` rekisteröi verkkokortille siirrettyjen tavujen määrän; `on_sent_at(byte, now)` kirjaa myös lähetysajankohdan pacingin laskentaa varten; `on_overhead_at` rekisteröi lähetyksen kokonaismäärän sisältäen palkin yliajoerän.

`decision(now)` palauttaa `SendDecision`:n:

- `can_send`: ovatko vireillä olevat tavut pienemmät kuin ikkuna.
- `pacing_delay`: kuinka kauan täytyy odottaa seuraavan pacing-ikkunan avautumista.
- `cwnd`, `inflight`: nykyinen ikkuna ja vireillä olevat tavut.
- `burst_byte_max`: yhden burstin yläraja, laskettuna `min(määritetty yläraja, cwnd)`; `Smooth`-tila rajaa lisäksi 8 KiB:iin. Kutsujan tulee vielä verrata polun MTU:han ja lähettämisjonon jäljellä olevaan määrään ja valita pienin.

`pto()` palauttaa uudelleenlähetysaikakatkaisun arvion; ilman näytteitä se on yksi sekunti. `pacing_wait_for(byte, now)` palauttaa ajan, jonka täytyy odottaa annettujen tavujen lähettämiseen.

`snapshot()` palauttaa `CongestionSnapshot`:n, joka sisältää `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` ja `state`. Kentille `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state` ja `loss_ppm` on lyhytkäyttöiset tietopolut.

### Tilat

| Tila        | Lähestymistapa                                                                                            | Käyttötarkoitus                              |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Arvioi kaistanleveyden ja minimi-RTT:n; pyörittää ProbeBw-syklejä ja tekee ProbeRtt-ikkunanalennuskyselyn | Suuret tiedostot, varmuuskopiot              |
| `Smooth`    | Ahtaa jonottamisviivettä kohti kohdearvoa; päivittää perus-RTT:n jaksollisesti                            | Taustapäivitykset, video, pelit              |
| `Balanced`  | Slow start, kuutioitu kasvu, RFC 9438 mukainen pakkohäviösupistaminen (beta = 0.7) ja palautusviive       | Oletusyleiskäyttö                            |
| `Fixed`     | Kiinteä ikkuna ja kiinteä pacing-nopeus                                                                   | Rajatut liitännäiset, deterministiset testit |

`Highspeed` säätää pacingia käyttäen toimitetun kaistanleveyden, jonottamisviiveen gradientin ja pakkohäviön kaltevuuden. Kun jonottamisviive on alle 10 ms ja ei nouse, häviöt käsitellään satunnaisina: ikkuna pysyy ennallaan, pacing kompensoidaan `kaista / (1 - häviöaste)`-arvoon, yläräjä +25 %; todelliset häviöt korjataan selektiivisellä uudelleenlähetyksellä. Kun ISP:n token-bucket-leikkaus havaitaan, todellinen nopeus lukitaan; kun rajoitus puretaan, tutkitaan astetta `2x → 4x → 8x`.

`Smooth`:n jonottamisviive lasketaan kaavalla `rtt - min_rtt - ack_delay`; jos viive ei ylitä kohdetta eikä häviöt ole pahentuneet, ikkunan puolittaminen jätetään väliin. Perus-RTT päivitetään 60 sekunnin ikkunamittauksen jälkeen. Yhden burstin yläraja on kiinteästi 8 KiB.

`Fixed`-tila ohittaa vahvistusten ja pakkohäviöiden vaikutuksen ikkunaan ja päivittää vain tilastot. Uusi instanssi käyttää konfiguraatiossa määritettyä kiinteää nopeutta; ajon aikana tilaan siirryttäessä jatketaan nykyisellä pacing-nopeudella.

### Konfiguraatio

| Kenttä               | Oletusarvo   | Merkitys                                  |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 tavua | Ikkunan alkuarvo                          |
| `min_cwnd`           | 2 400 tavua  | Ikkunan alaraja                           |
| `max_cwnd`           | 64 MiB       | Ikkunan yläraja                           |
| `pacing_gain_ppm`    | 1 000 000    | Pacing-voimakkuus, yksikkönä miljoonasosa |
| `burst_byte_max`     | 64 KiB       | Yhden burstin yläraja                     |
| `target_queue_delay` | 10 ms        | `Smooth`:n kohdejonottamisviive           |

`Fixed`-tilassa `pacing_gain_ppm` tarkoittaa kiinteää pacing-nopeutta tavua per sekunti - ei voimakkuutta. `sanitized()` rajaa ikkunan ja kohdeviiveen järkeväksi välille.

### Koodaus ja numeeriset apurit

`CongestionConfig`, `CongestionMode`, `CongestionState` ja `CongestionSnapshot` toteuttavat [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec):n `Encode`- ja `Decode`-rajapinnat. `Duration` koodataan mikrosSekunteina `u64`:ksi, tilat ja hallintatilat `u8`:ksi; määrittelemätömät enumiarvot palauttavat virheen. `SendDecision` ja `HighspeedTuning` käytetään vain paikallisesti eivätkä ne sisälly lähemuotoon.

`num`-moduuli tarjoaa seuraavat: `mul_div`, `mul_div_ppm`, `mul_div_ns` ja `byte_per_sec`; ne käyttävät 64-bittistä kiinteän pisteen laskentaa välttääkseen ohjelmistopohjaisen 128-bittisen jaon. `time`-moduuli tarjoaa `micro`-funktion. `MinMax` on O(1)-aikainen liukuvan ikkunan ääriarvosuodatin. Kun toimituskaistanleveys on arvioitava itse, voit käyttää suoraan seuraavia: `DeliveryRateEstimator`, `RateSample` ja `PktRateState`.

## Suorituskyvyn mittauksen tiedot

${ ./bench/detail.md }
