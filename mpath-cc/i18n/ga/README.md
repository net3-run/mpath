# Rialú plódaithe ilchonair

Soláthraíonn sé rialú plódaithe do gach conair loighciúil gan I/O, gan leithdháileadh cuimhne agus gan réada trait: glacann sé samplaí deimhnithe, caillteanais phacáistí agus theorann ama isteach, agus tugann sé fuinneog, pacing agus cinntí seolta amach. Soláthraíonn an glálaí an t-am trí `Instant` a chur isteach; ní thosnaíonn an rialtóir aon lasc ama.

Bíonn cás neamhspleách den rialtóir ag gach ceann de chonairí an cheangail chéanna. Úsáidtear `match` chun na ceithre algartam a roghnú go statach, agus is féidir modh a mhalartú ar an láthair le linn rith, ag tógáil na fuinneoige, an RTT, na mbeart atá ar an mbealach agus stádas an pacing ar aghaidh.

## Comparáid fheidhmíochta

${ ./bench/overview.md }

## Úsáid agus comhéadan

```rust
//! Léirítear samplaí deimhnithe agus caillteanais a chur isteach, cinntí seolta a phróiseáil, agus modh rialaithe plódaithe a mhalartú ar an láthair.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Tuairiscíonn an ciseal iompair sampla deimhnithe conaire amháin
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Fiafraíonn an sceidealaitheoir an bhféadfar seoladh faoi láthair agus cad é uasteorainn toirte do bhaisce amháin
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Malartaítear an modh ar an láthair le linn rith, agus coinnítear an fhuinneog, an RTT, na bearta atá ar an mbealach agus stádas an pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Laghdaítear fuinneog Balanced de bharr eachtra caillteanais phacáistí
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Nuair a mhalartaítear arís é, tógtar an fhuinneog laghdaithe ar aghaidh in seachas tosú arís le tosú mall
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Cruthú agus malartú

Cruthaíonn `Congestion::new(mode, cfg, now)` rialtóir sa mhodh sonraithe; úsáideann `with_default(cfg, now)` `Highspeed`; ceadaíonn `new_with_tuning` paraiméadair an innill ardluais a shonrú freisin; agus athchóiríonn `from_core` ó `CoreState` atá ann cheana féin.

Cuireann `switch_mode(mode, now)` algartam nua in áit an algartaim ar an láthair agus filleann sé `SwitchEvent`, ina bhfuil an seanmhodh, an modh nua agus na luachanna `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` a tógadh ar aghaidh.

Úsáidtear `mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` chun an staid inmheánach a fhiosrú nó a aistriú.

### Ionchur imeachtaí

I measc réimsí `AckSample` tá `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` agus `delivered_time`; baintear `ack_delay` as an moill scuaine. Cuireann `on_ack` deimhniú amháin isteach, agus is féidir samplaí ráta breise a chur le `on_ack_with` / `on_ack_rate`.

Léiríonn `persistent` i `LossSample` nach bhfuil an fhadhb réitithe fós tar éis babhta amháin téarnaimh. Cuireann `on_loss` caillteanas pacáistí isteach; úsáideann `on_loss_detail(sample, repeat_loss)` `repeat_loss` chun pacáiste athsheolta a chailltear arís a mharcáil (LADR); ní laghdaítear an fhuinneog arís de bharr caillteanais athuair le linn tréimhse fuaraithe an téarnaimh.

Glanann `on_timeout(now)` na bearta atá ar an mbealach, tugann sé an fhuinneog anuas go dtí an íosteora agus atosaíonn sé ag toirsiú. Láimhsíonn `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` marcáil phlódaithe ECN, agus déanann `refund_spurious_loss(byte)` aisíoc ar bhearta a measadh go mícheart a bheith caillte.

### Seoladh a chlárú agus a fhiosrú

Cláraíonn `on_sent(byte)` líon na mbeart a tugadh don chárta líonra; taifeadann `on_sent_at(byte, now)` am an tseolta freisin le haghaidh ríomh an pacing; cláraíonn `on_overhead_at` méid an tseolta lena n-áirítear forchostas na gceanntásc.

Filleann `decision(now)` `SendDecision`:

- `can_send`: an bhfuil líon na mbeart atá ar an mbealach níos lú ná an fhuinneog.
- `pacing_delay`: an fad atá fós le fanacht go n-osclófar an chéad fhuinneog ama pacing eile.
- `cwnd`, `inflight`: an fhuinneog reatha agus na bearta atá ar an mbealach.
- `burst_byte_max`: uasteorainn toirte do bhaisce amháin, mar atá `min(uasteorainn_chumraíochta, cwnd)`; laghdaíonn `Smooth` í go 8 KiB freisin. Caithfidh an glálaí an t-íosluach a thógáil fós le MTU na conaire agus leis an spás atá fágtha sa scuaine seolta.

Filleann `pto()` meastachán ar theorann ama an athsheolta, soicind amháin mura bhfuil aon sampla ann; filleann `pacing_wait_for(byte, now)` an t-am atá le fanacht chun líon sonraithe beart a sheoladh.

Filleann `snapshot()` `CongestionSnapshot`, ina bhfuil `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` agus `state`. Soláthraíonn `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` rochtain ghearr ar na luachanna sin.

### Modhanna

| Modh        | Cur chuige                                                                                                    | Úsáid                                       |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Bandaleithead agus RTT íosta a mheas, rothlú de réir ProbeBw agus toirsiú ProbeRtt chun an fhuinneog a laghdú | Comhaid mhóra, cúltacaí                     |
| `Smooth`    | Moill scuaine a thabhairt i gcóngar don spriocluach, agus RTT bonnlíne a athnuachan go tréimhsiúil            | Nuashonruithe cúlra, físeán, cluichí        |
| `Balanced`  | Tosú mall, fás ciúbach, cúlú caillteanais RFC 9438 (beta = 0.7) agus tréimhse fuaraithe téarnaimh             | Úsáid ghinearálta réamhshocraithe           |
| `Fixed`     | Fuinneog sheasta agus ráta pacing seasta                                                                      | Naisc faoi shrian, tástálacha cinntitheacha |

Coigeartaíonn `Highspeed` an pacing de réir bandaleithead seachadta, grádán na moille scuaine agus fána an chaillteanais phacáistí. Nuair atá an mhoill scuaine faoi bhun 10 ms agus gan í ag ardú, déileáiltear leis an gcaillteanas mar chaillteanas randamach: fágtar an fhuinneog mar atá, cuirtear cúiteamh leis an pacing go `bandaleithead / (1 - ráta_caillteanais)`, le huasteorainn +25%, agus déanann athsheoladh roghnach na fíorchaillteanais a chúiteamh. Nuair a aithnítear gearradh de bharr buicéad comharthaí ISP, glasáiltear an ráta tomhaiste; nuair a bhaintear an srian luais, déantar toirsiú céimneach de réir `2x → 4x → 8x`.

Is é moill scuaine `Smooth` ná `rtt - min_rtt - ack_delay`; mura sáraítear an sprioc agus mura ndéanann an caillteanas pacáistí níos measa, seachnaítear an leathú; athnuachtar an RTT bonnlíne tar éis fuinneoige 60 soicind. Tá uasteorainn na toirte aonair socraithe go 8 KiB.

Déanann `Fixed` neamhaird den tionchar a bhíonn ag deimhnithe agus ag caillteanas pacáistí ar an bhfuinneog, agus ní nuashonraíonn sé ach na staitisticí; úsáideann cás nua an ráta seasta atá sa chumraíocht, agus nuair a aistrítear chuige le linn rith, úsáidtear an ráta pacing reatha.

### Cumraíocht

| Réimse               | Réamhluach   | Brí                                                   |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 beart | Fuinneog thosaigh                                     |
| `min_cwnd`           | 2 400 beart  | Íosteora na fuinneoige                                |
| `max_cwnd`           | 64 MiB       | Uasteora na fuinneoige                                |
| `pacing_gain_ppm`    | 1 000 000    | Gnóthachan pacing, i gcodanna in aghaidh an mhilliúin |
| `burst_byte_max`     | 64 KiB       | Uasteorainn toirte aonair                             |
| `target_queue_delay` | 10 ms        | Spriocmhoill scuaine `Smooth`                         |

I modh `Fixed`, seasann `pacing_gain_ppm` do ráta pacing seasta, i mbearta in aghaidh an tsoicind, seachas do ghnóthachan. Clampaíonn `sanitized()` an fhuinneog agus an spriocmhoill go raonta réasúnta.

### Ionchódú, díchódú agus uirlisí uimhriúla

Tá `Encode` agus `Decode` ó [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) curtha i bhfeidhm ag `CongestionConfig`, `CongestionMode`, `CongestionState` agus `CongestionSnapshot`. Ionchódaítear `Duration` mar `u64` atá i micrashoicindí, agus na modhanna agus na stáits mar `u8`; tugtar earráid ar luachanna enum neamhshainithe. Ní úsáidtear `SendDecision` agus `HighspeedTuning` ach go háitiúil, agus ní théann siad isteach san fhormáid tarchurtha.

Soláthraíonn an modúl `num` `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, ag úsáid ríomhaireachta pointe sheasta 64-giotán chun roinnt bhogearraí 128-giotán a sheachaint; soláthraíonn an modúl `time` `micro`; is scagaire luach foircneach fuinneog sleamhnach O(1) é `MinMax`. Nuair is gá duit an bandaleithead seachadta a mheas tú féin, is féidir leat `DeliveryRateEstimator` agus `RateSample`, `PktRateState` a úsáid go díreach.

## Mionsonraí ar mheastóireacht na feidhmíochta

${ ./bench/detail.md }
