# ການຄວບຄຸມຄວາມຊືນຫຼາຍລາຍທາງ

ໃຫ້ການຄວບຄຸມຄວາມຊືນທີ່ບໍ່ມີ I/O, ບໍ່ມີການສະໝັກ, ແລະ ບໍ່ມີລິເຊັກຕ໌ແບບ trait ສຳລັບແຕ່ລະລາຍທາງໂລຈິກ: ຮັບຕົວຢ່າງຄຳຢັ້ງຢືນ, ການເສຍແປກ ແລະ ການເກີນເວລາເຂົ້າມາ, ແລະ ອອກນິວດ, pacing ແລະ ການຕັດສິນການສົ່ງອອກ. ເວລາຖືກສົ່ງເຂົ້າໂດຍຝ່າຍເອີ້ນເປັນ `Instant`, ຕົວຄວບຄຸມບໍ່ເລີ່ມ timer.

ລາຍທາງຫຼາຍເສັ້ນໃນການເຊື່ອມຕໍ່ດຽວກັນ ຕ່າງກັນແຕ່ຮັກສາຕົວແທນອື່ນໆ. ອານຸກອນໄພ 4 ປະເພດໃຊ້ `match` ແບບສະຖິດ, ໃນຂະບວນການແຮ່ງສາມາດປ່ຽນແປງໃນທີ່ໄດ້ ແລະ ຕາມມານິວດ, RTT, ຍີ່ຫໍ້ໃນການສົ່ງ ແລະ ສະພາບການ pacing.

## ປຽບທຽບປະສິດທິພາບ

${ ./bench/overview.md }

## ການໃຊ້ງານ ແລະ API

```rust
//! ສະແດງການສົ່ງຕົວຢ່າງຄຳຢັ້ງຢືນ ແລະ ການເສຍແປກ, ຮັບການຕັດສິນການສົ່ງ ແລະ ປ່ຽນແປງໂຕລະກຳຄວບຄຸມຄວາມຊືນໃນທີ່.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // ຊັ້ນການສົ່ງແຈ້ງຕົວຢ່າງຄຳຢັ້ງຢືນລາຍທາງ 1 ເທື່ອ
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // ຕົວຈັດແຈ້ງຖາມວ່າປັດຈຸບັນສາມາດສົ່ງໄດ້ບໍ່ ແລະ ຂີດການສົ່ງໃນຄັ້ງດຽວ
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // ປ່ຽນແປງໂຕລະກຳໃນທີ່, ຮັກສານິວດ, RTT, ຍີ່ຫໍ້ໃນການສົ່ງ ແລະ ສະພາບການ pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // ອາການການເສຍແປກເຮັດໃຫ້ນິວດ Balanced ຫຼຸດລົງ
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // ເມື່ອປ່ຽນແປງຄັ້ງຕໍ່ໄປ ຕາມມານິວດທີ່ຫຼຸດລົງແລ້ວ, ບໍ່ແມ່ນເລີ່ມ slow start ໃໝ່
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### ການສ້າງ ແລະ ການປ່ຽນແປງ

`Congestion::new(mode, cfg, now)` ສ້າງຕົວຄວບຄຸມໂຕລະກຳທີ່ກຳນົດ, `with_default(cfg, now)` ໃຊ້ `Highspeed`, `new_with_tuning` ກຳນົດພາຣາມິເຕີໂຕເລຊີງໄຊ໌ເພີ່ມເຕີມ, `from_core` ຕັ້ງຄືນຈາກ `CoreState` ທີ່ມີຢູ່ແລ້ວ.

`switch_mode(mode, now)` ປ່ຽນອານຸກອນໄພໃນທີ່ ແລະ ຍອດທັບ `SwitchEvent` ທີ່ເອີ້ນຢູ່ໃນລວມມີໂຕລະກຳເກົ່າ, ໂຕລະກຳໃໝ່ ແລະ `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` ທີ່ຕາມມາ.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` ໃຊ້ສຳລັບການຖາມ ຫຼື ປ່ຽນສະພາບພາຍໃນ.

### ຕົວປ້ອນອາການ

`AckSample` ມີເນື້ອໃນລວມ `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` ແລະ `delivered_time`; `ack_delay` ຈະຖືກລົບອອກຈາກໄລຍະຄາດຫວັງໃນ queue. `on_ack` ສົ່ງຄຳຢັ້ງຢືນດຽວ, `on_ack_with` / `on_ack_rate` ສາມາດເຕີມຕົວຢ່າງອັດຕາໄດ້.

`persistent` ໃນ `LossSample` ສະແດງວ່າຮອບການຄືນຄືນຍັງບໍ່ທັນແກ້ໄຂ. `on_loss` ສົ່ງການເສຍແປກ, `on_loss_detail(sample, repeat_loss)` ໃຊ້ `repeat_loss` ຕິດແຖກການເສຍແປກໃນຄັ້ງສົ່ງຄືນ (LADR); ການເສຍແປກຊ້ຳໃນໄລຍ່ຄາດຄືນຄືນບໍ່ໄດ້ຫຼຸດນິວດຊ້ຳ.

`on_timeout(now)` ລ້າຍຍີ່ຫໍ້ໃນການສົ່ງ, ນິວດລົງຮອດຂີດຕໍ່າ ແລະ ປຶ້ນໃໝ່. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ປະກອບການເຕືອນຄວາມຊືນ ECN, `refund_spurious_loss(byte)` ຍອດຄືນການເສຍແປກທີ່ຊະຕຸນ.

### ການດຳລົງລະບົບ ແລະ ການຖາມ

`on_sent(byte)` ດຳລົງຈຳນວນຍີ່ຫໍ້ທີ່ສົ່ງໃຫ້ NIC; `on_sent_at(byte, now)` ດຳລົງເວລາສົ່ງດ້ວຍ, ເພື່ອໃຫ້ pacing ຄິດໄລ່; `on_overhead_at` ດຳລົງຈຳນວນການສົ່ງລວມ overhead.

`decision(now)` ຍອດທັບ `SendDecision`:

- `can_send`: ຍີ່ຫໍ້ໃນການສົ່ງນ້ອຍກວ່ານິວດບໍ່.
- `pacing_delay`: ຄາດຫວັງເທົ່າໃດຈົນຮອດຕາເວັນ pacing ຕໍ່ໄປເປີດ.
- `cwnd`, `inflight`: ນິວດປັດຈຸບັນ ແລະ ຍີ່ຫໍ້ໃນການສົ່ງ.
- `burst_byte_max`: ຂີດການສົ່ງໃນຄັ້ງດຽວ, ຕົວເລກລຶກຂອງ `min(ຂີດ, cwnd)`; `Smooth` ຈະຫຼຸດລົງເຫຼືອ 8 KiB. ຝ່າຍເອີ້ນຍັງຕ້ອງລຶກຂອງ MTU ລາຍທາງ ແລະ ຊ້ອນຖ້ວນ queue ກັບ.

`pto()` ຍອດທັບການຄາດຄະເນເວລາສົ່ງຄືນ, ເມື່ອບໍ່ມີຕົວຢ່າງໄດ້ 1 ວິນາທີ; `pacing_wait_for(byte, now)` ຍອດທັບເວລາທີ່ຕ້ອງຄາດສຳລັບການສົ່ງຈຳນວນຍີ່ຫໍ້ທີ່ກຳນົດ.

`snapshot()` ຍອດທັບ `CongestionSnapshot`, ລວມ `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` ແລະ `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` ມີການເຊື່ອມກັບໄວໆ.

### ໂຕລະກຳ

| ໂຕລະກຳ      | ແນວຄິດ                                                                                  | ການນຳໃຊ້                          |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | ຄາດຄະເນແຖບເສັ້ນ ແລະ RTT ຕ່ຳສຸດ, ວຽນໄປມາຕາມ ProbeBw ແລະ ຕົກທົດ ProbeRtt ເພື່ອຫຼຸດໜ້າບ່າວ | ໄຟລ໌ຂະໜາດໃຫຍ່, ຊ້ຳສຳຮັບ           |
| `Smooth`    | ໃຊ້ເວລາລໍຖ້າໃນຄອກຄ່ຳໃຫ້ໃກ້ຄ່າປົກກະຕິ, ປັບແກ້ RTT ສູນກາງເປັນປະໂຫຍກ                       | ປັບປ່ຽນຫຼັງຫ້ອງ, ວິດີໂອ, ເກມ      |
| `Balanced`  | ອ່ອນເລີ່ມ, ແຕ່ງຕົວແບບຄິວບິກ, ຄຸມເສຍແປກຕາມ RFC 9438 (beta = 0.7) ແລະ ໄລຍະພັກຫຼັງຄືນຄືນ   | ເປົ້າໝາຍທົ່ວໄປ                    |
| `Fixed`     | ໜ້າບ່າວຄົງທີ່ ແລະ ອັດຕາ pacing ຄົງທີ່                                                   | ເສັ້ນໃຫ້ຂີດຈຳກັດ, ການທົດສອບແນ່ນອນ |

`Highspeed` ດູງປັບ pacing ໂດຍໃຊ້ແຖບເສັ້ນທີ່ສົ່ງແລ້ວ, ຄວາມຮຸນແຮງຂອງເວລາລໍຖ້າໃນຄອກຄ່ຳ ແລະ ຄວາມຊັນຂອງການເສຍແປກ. ເມື່ອເວລາລໍຖ້າໃນຄອກຄ່ຳຕ່ຳກວ່າ 10 ms ແລະ ບໍ່ຂຶ້ນ, ວັງຈຳນຳເປັນການເສຍແປກສຸດໄພ: ໜ້າບ່າວບໍ່ປ່ຽນ, ຕັບແທນ pacing ເປັນ `ແຖບເສັ້ນ / (1 - ອັດຕາເສຍ)`, ຕົ້ນສູງສຸດ +25%, ການເສຍແປກຈິງແກ້ໄຂດ້ວຍການສົ່ງຄືນເລືອກເອົາ. ເມື່ອພົບ ISP ກັດຖອນ token bucket, ວັດແທນອັດຕາທີ່ວັດໄດ້, ເມື່ອປ່ອຍຂີດຈຳກັດ ຕົກທົດດ້ວຍຂັ້ນ `2x → 4x → 8x`.

`Smooth` ເວລາລໍຖ້າໃນຄອກຄ່ຳແມ່ນ `rtt - min_rtt - ack_delay`, ເມື່ອບໍ່ເກີນຂີດ ແລະ ການເສຍບໍ່ຮຸນແຮງຂຶ້ນ ຢ່າງການຫຼຸດແຄ່ວ; RTT ສູນກາງປັບແກ້ຫຼັງ 60 ວິນາທີ. ຕົ້ນການສູ່ໃນຄັ້ງດຽວຄົງທີ່ 8 KiB.

`Fixed` ຕື່ນຄຳຢັ້ງຢືນ ແລະ ການເສຍແປກຕໍ່ນິວດ, ຫາງໃຈສະຖິຕິເທົ່ານັ້ນ; ຕົວແທນໃໝ່ໃຊ້ອັດຕາຄົງທີ່ໃນການຕັ້ງຄ່າ, ເມື່ອປ່ຽນເຂົ້າໃນຂະບວນການ ຕາມໃຊ້ອັດຕາ pacing ທີ່ມີຢູ່ແລ້ວ.

### ການຕັ້ງຄ່າ

| ເນື້ອໃນ              | ຄ່າເລີ່ມ  | ຄວາມໝາຍ                                 |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 ໄບ | ໜ້າບ່າວເລີ່ມຕົ້ນ                        |
| `min_cwnd`           | 2 400 ໄບ  | ຕົ້ນຕ່ຳສຸດຂອງໜ້າບ່າວ                    |
| `max_cwnd`           | 64 MiB    | ຕົ້ນສູງສຸດຂອງໜ້າບ່າວ                    |
| `pacing_gain_ppm`    | 1 000 000 | ການເພີ່ມ pacing, ໃຊ້ເປັນຫົວໜ່ວຍສ່ວນລ້ານ |
| `burst_byte_max`     | 64 KiB    | ຕົ້ນການສູ່ໃນຄັ້ງດຽວ                     |
| `target_queue_delay` | 10 ms     | ເວລາລໍຖ້າໃນຄອກຄ່ຳປົກກະຕິຂອງ `Smooth`    |

ໃນໂຕລະກຳ `Fixed` ຄ່າ `pacing_gain_ppm` ສະແດງອັດຕາ pacing ຄົງທີ່, ຄວາມໜ່ວຍເປັນຍີ່ຫໍ້ຕໍ່ວິນາທີ, ບໍ່ແມ່ນການເພີ່ມ. `sanitized()` ຈະເຊັກນິວດ ແລະ ເວລາເປົ້າໝາຍໃຫ້ຢູ່ໃນເຂດມາດຕະຖານ.

### ການສ້າງ code ແລະ ບໍລິການດ້ານຕົວເລກ

`CongestionConfig`, `CongestionMode`, `CongestionState` ແລະ `CongestionSnapshot` ລົງຫຼັກການ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ເປັນ `Encode` ແລະ `Decode`. `Duration` ຂຽມ code ເປັນໄມໂຄຣວິນາທີ `u64`, ໂຕລະກຳ ແລະ ສະຖານະຂຽມ code ເປັນ `u8`; ຄ່າ enum ທີ່ບໍ່ໄດ້ກຳນົດຈະຢ້ຽມຢາມຂໍ້ຜິດພາດ. `SendDecision` ແລະ `HighspeedTuning` ໃຊ້ພຽງທ້ອງຖິ່ນ, ບໍ່ເຂົ້າສູ່ wire format.

ໂມດູນ `num` ສະໜອງ `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` ໂດຍໃຊ້ການຄິດໄລ່ແບບຈຸດຄົງທີ່ 64 ບິດ ເພື່ອຫຼີກລ່ຽງການຫານ 128 ບິດແບບຊອບແວ; ໂມດູນ `time` ສະໜອງ `micro`; `MinMax` ແມ່ນຕົວກອງຄ່າສຸດຂົ້ວແບບປ່ອງເລື່ອນ O(1). ເມື່ອຕ້ອງການປະເມີນແບນວິດການສົ່ງດ້ວຍຕົນເອງ, ສາມາດໃຊ້ `DeliveryRateEstimator` ກັບ `RateSample`, `PktRateState` ໄດ້ໂດຍກົງ.

## ລາຍລະອຽດການປະເມີນປະສິດທິພາບ

${ ./bench/detail.md }
