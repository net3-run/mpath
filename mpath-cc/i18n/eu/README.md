# Bide anitzeko estase kontrola

Bide logiko bakoitzarentzako estase kontrola: I/O gabe, esleitze gabe, trait objekturik gabe. Sarrera egiaztapen-, galera- eta denbora-irriztada-laginak; irteera leihoa, pacing eta bidatze erabakia. Deitzekoak `Instant` bidez ematen dio denbora kontrolatzaileari; kontrolatzaileak ez du temporizadorea hasten.

Konektatze bereko bide anitzek instantzia independenteak dituzte. Lau algoritmo `match` bidez banatzen dira estatikoki; exekuzioan tokian alda daiteke eta leihoa, RTT, bidean dagoen byte eta pacing egoera ondorengotu.

## Prestazio konparaketa

${ ./bench/overview.md }

## Erabilera eta interfazea

```rust
//! Egiaztapen- eta galera-laginak bidaltzeko, bidatze erabakia kontsumitzeko eta estase kontrol modua tokian aldatzeko adibidea.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transferentzia geruzak bide-egiaztapen lagin bat gora jasotzen du
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Edukaria orain bidali daitekeen edo ez eta partida bakarreko burst muga kontsultatzen du
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Exekuzioan modua tokian aldatzen du, leihoa, RTT, bidean dagoen byte eta pacing egoera gordez
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Galera gertaerak Balanced leihoa urratzen du
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Berriro aldatzean leihoa murriztuta ondorengotzen du, hasieraldi motela berriro hasi gabe
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Eraikitzea eta aldatzea

`Congestion::new(mode, cfg, now)` modu zehatzeko kontrolatzailea sortzen du, `with_default(cfg, now)` `Highspeed` erabiltzen du, `new_with_tuning` abiadura handiko motorraren parametroak zehazten ditu eta `from_core` dagoen `CoreState`-tik berreskuratzen du.

`switch_mode(mode, now)` tokian algoritmoa ordezten du eta `SwitchEvent` itzultzen du, modu zaharra, modu berria eta ondorengatutako `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` barne.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` egoera barnekoa kontsultatzeko edo migratzeko erabiltzen dira.

### Gertaera sarrera

`AckSample`-en eremuak hauek dira: `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` eta `delivered_time`; `ack_delay` ilararen atzerapenetik kentzen da. `on_ack` egiaztapen bakana bidaltzen du, eta `on_ack_with` / `on_ack_rate` abiadura-lagin gehigarriak erantsi ditzakete.

`LossSample`-ren `persistent` berreskuratze-ziklo bat oraindik zuzendu ez duela adierazten du. `on_loss` galera bidaltzen du, eta `on_loss_detail(sample, repeat_loss)` `repeat_loss` erabiliz berrbidatutako paketea berriro galdu dela markatzen du (LADR); berreskuratze hozte-muterdian errepikatutako galerek ez dute leihoa berriz murrizten.

`on_timeout(now)` bidean dagoen byteak garbitzen ditu, leihoa muga behearaino jaitsi eta berriro probatzen du. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ECN estase-markak kudeatzen dituzte, eta `refund_spurious_loss(byte)` okerreko galera itzultzen du.

### Bidatze erregistroa eta kontsulta

`on_sent(byte)` sare-kartara utzitako byte-zenbakia erregistratzen du; `on_sent_at(byte, now)` bidatze-unurra ere erregistratzen du, pacing kalkulurako; `on_overhead_at` goiburuko gehigarriak barne bidatutako kantitatea erregistratzen du.

`decision(now)` `SendDecision` itzultzen du:

- `can_send`: bidean dagoen byteak leihatik txikiagoak diren edo ez.
- `pacing_delay`: hurrengo pacing denbora-leihoaren irekitzean zenbat denbora itxaron behar den.
- `cwnd`, `inflight`: uneko leihoa eta bidean dagoen byteak.
- `burst_byte_max`: partida bakarreko burst muga, `min(konfigurazio-muga, cwnd)`; `Smooth`-ek 8 KiB-ra murrizten du. Deitzekoak oraindik bide MTU eta bidatze-ilararen gainera minimoa hartu behar du.

`pto()` berrbidatze denbora-irriztada estimatua itzultzen du, laginik ez denean segundo bat; `pacing_wait_for(byte, now)` byte zehatzak bidaltzeko itxaron denbora itzultzen du.

`snapshot()` `CongestionSnapshot` itzultzen du, `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` eta `state` barne. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` sarrera azkarra eskaintzen dute.

### Moduak

| Modua       | Ideia                                                                                               | Erabilera                                   |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Bandu zabalera eta min RTT estimatu, ProbeBw biraketa eta ProbeRtt leiho-jaitsiera probaketa egin   | Fitxategi handiak, bakupak                  |
| `Smooth`    | Ilara-atzerapena balio helburuaren hurbil mantendu, oinarrizko RTT periodikoki berriztu             | Atzeko-prozesu eguneratzeak, bideoa, jokoa  |
| `Balanced`  | Hasieraldi motela, hazkunde kubikoa, RFC 9438 galera-urratzea (beta = 0.7) eta berreskuratze hoztea | Orokorreko lehenetsia                       |
| `Fixed`     | Leiho finkoa eta pacing abiadura finkoa                                                             | Muga dagoen loturak, proba deterministikoak |

`Highspeed` banaketa-bandu zabalera, ilara-atzerapen gradientea eta galera-malda erabiltzen ditu pacing doitzeko. Ilara-atzerapena 10 ms baino txikiagoa bada eta ez bada igotzen, ausarriko galera gisa tratatzen da: leihoa ez da mugitzen, pacing konpensoa `bandu zabalera / (1 - galera-tasa)`-ra egiten da, +25 % murgiturarekin, eta benetako galera aukerako berrbidatzeak osatzen du. ISP token-ontzi ebakidura identifikatuta, neurtutako abiadura blokeatzen du; abiadura-murriztea desblokeatzean `2x → 4x → 8x` igoera-graduaziotan probatzen du.

`Smooth`-ren ilara-atzerapena `rtt - min_rtt - ack_delay` da; muga gainditu ez badu eta galera okerrazten ez badu, erdia egitea saltatzen du; oinarrizko RTT-a 60 segundoko leihoaren ondoren berrizten da. Partida bakarreko burst muga finkoa 8 KiB da.

`Fixed`-ek egiaztapenen eta galeren leihoaren gaineko eragina baztertzen du, estatistikak soilik eguneratzen ditu; instantzia berriak konfigurazioan finkatutako abiadura erabiltzen du, eta exekuzioan sartzean uneko pacing abiadura jarraitzen du.

### Konfigurazioa

| Eremua               | Balio lehenetsia | Esanahia                              |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byte      | Lehenetsi-lerihoa                     |
| `min_cwnd`           | 2 400 byte       | Leiho muga behera                     |
| `max_cwnd`           | 64 MiB           | Leiho muga goira                      |
| `pacing_gain_ppm`    | 1 000 000        | Pacing irabazia, milioika unitatean   |
| `burst_byte_max`     | 64 KiB           | Partida bakarreko burst muga          |
| `target_queue_delay` | 10 ms            | `Smooth`-ren ilara-atzerapen helburua |

`Fixed` moduan `pacing_gain_ppm` pacing abiadura finkoa adierazten du, byte segundoko unitatetan, irabaziaren ordez. `sanitized()` leihoa eta atzerapen helburua muga arrazoigarrietara murrizten ditu.

### Kodeketa eta balio tresnak

`CongestionConfig`, `CongestionMode`, `CongestionState` eta `CongestionSnapshot` [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)ren `Encode` eta `Decode` inplementatzen dituzte. `Duration` mikrossegundoetan `u64` gisa kodetzen da; modua eta egoera `u8` gisa; definitu gabeko enumera-balioak akatsa itzultzen dute. `SendDecision` eta `HighspeedTuning` lokalizki soilik erabiltzen dira, ez dute xare-formatuan sartzen.

`num` moduluak `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` eskaintzen ditu, 64 biteko puntu finkoko aritmetika erabiliz softwareko 128 biteko zatiketa saihesteko; `time` moduluak `micro` eskaintzen du; `MinMax` O(1) leiho irristakorreko muturren iragazkia da. Entrega-banda-zabalera zuk zeuk estimatu behar duzunean, zuzenean erabil ditzakezu `DeliveryRateEstimator`, `RateSample` eta `PktRateState`.

## Prestazio balorazio xehetasunak

${ ./bench/detail.md }
