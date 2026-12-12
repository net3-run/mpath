# การควบคุมการแออัดมัลติเส้นทาง

ให้การควบคุมการแออัดแบบไม่มี I/O ไม่มี allocation และไม่มี trait object สำหรับแต่ละเส้นทางตรรกะ: รับอินพุตจาก ACK การหายไปของแพ็กเก็ต และตัวอย่าง time-out ออกจากหน้าต่าง, pacing และการตัดสินใจส่ง เวลาถูกส่งจาก caller ผ่าน `Instant` ตัวควบคุมจะไม่เริ่มต้นตัวจับเวลาเอง

เส้นทางหลายเส้นทางใน connection เดียวกัน แต่ละเส้นทางถือ instance ของตัวเอง อัลกอริทึมสี่ตัวถูก dispatch แบบ static ผ่าน `match` สามารถสลับได้ในที่ أثناء runtime โดยสืบทอดหน้าต่าง, RTT, bytes ใน-flight และสถานะ pacing

## การเปรียบเทียบประสิทธิภาพ

${ ./bench/overview.md }

## การใช้งานและอินเทอร์เฟซ

```rust
//! สาธิตการส่ง ACK และตัวอย่างการหายไปของแพ็กเก็ต การบริโภคการตัดสินใจส่ง และการสลับโหมดการควบคุมการแออัดแบบ in-place

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // เลเยอร์เครือข่ายรายงานตัวอย่าง ACK ของเส้นทางหนึ่งครั้ง
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // scheduler ตรวจสอบว่าสามารถส่งได้หรือไม่และเพดาน burst ต่อ batch
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // สลับโหมดในระหว่าง runtime แบบ in-place โดยคงหน้าต่าง, RTT, bytes ใน-flight และสถานะ pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // เหตุการณ์การหายไปของแพ็กเก็ตทำให้หน้าต่างของ Balanced ถอยลง
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // เมื่อสลับอีกครั้งจะสืบทอดหน้าต่างที่ถูกปรับลดแล้ว โดยไม่เริ่ม slow-start ใหม่
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### การสร้างและการสลับ

`Congestion::new(mode, cfg, now)` สร้างตัวควบคุมในโหมดที่ระบุ `with_default(cfg, now)` ใช้ `Highspeed` `new_with_tuning` ระบุพารามิเตอร์ของเอนจินความเร็วสูงเพิ่มเติม `from_core` ฟื้นฟูจาก `CoreState` ที่มีอยู่

`switch_mode(mode, now)` แทนที่อัลกอริทึมในจุดเดิมและคืนค่า `SwitchEvent` ซึ่งประกอบด้วยโหมดเก่า โหมดใหม่ และค่าที่สืบทอดมา เช่น `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`

`mode`、`cfg`、`tuning` / `set_tuning`、`core_ref` / `into_core` ใช้สำหรับตรวจสอบหรือย้ายสถานะภายใน

### อินพุตเหตุการณ์

ฟิลด์ของ `AckSample` ได้แก่ `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` และ `delivered_time`; `ack_delay` จะถูกหักออกจากเวลาในคิว `on_ack` ส่ง ACK เดี่ยว `on_ack_with` / `on_ack_rate` สามารถแนบตัวอย่างอัตราเพิ่มเติมได้

`persistent` ของ `LossSample` หมายความว่ารอบการกู้คืนหนึ่งรอบยังไม่ได้รับการแก้ไข `on_loss` ส่งการหายไปของแพ็กเก็ต `on_loss_detail(sample, repeat_loss)` ใช้ `repeat_loss` ระบุว่าการส่งซ้ำหายไปอีกครั้ง (LADR); การหายไปซ้ำในช่วง cooldown ของการกู้คืนจะไม่ลดหน้าต่างซ้ำ

`on_timeout(now)` ทำล้าง bytes ใน-flight, ลดหน้าต่างลงไปที่เพดานล่าง และเริ่ม probe ใหม่ `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` จัดการเครื่องหมาย ECN congestion, `refund_spurious_loss(byte)` คืนค่า bytes ที่ถูกตัดสินว่าหายไปผิด

### การลงทะเบียนและ query การส่ง

`on_sent(byte)` ลงทะเบียนจำนวนไบต์ที่ส่งไปยัง NIC; `on_sent_at(byte, now)` บันทึกเวลาส่งพร้อมกัน สำหรับการคำนวณ pacing; `on_overhead_at` ลงทะเบียนปริมาณส่งรวม overhead ของ header

`decision(now)` คืนค่า `SendDecision`:

- `can_send`: bytes ใน-flight น้อยกว่าหน้าต่างหรือไม่
- `pacing_delay`: ต้องรอนานเท่าใดก่อนหน้าต่างเวลา pacing ถัดไปจะเปิด
- `cwnd`, `inflight`: หน้าต่างปัจจุบันและ bytes ใน-flight
- `burst_byte_max`: เพดาน burst ต่อครั้ง คำนวณจาก `min(เพดานที่กำหนดค่า, cwnd)`; `Smooth` จำกัดเพิ่มเติมที่ 8 KiB. Caller ยังคงต้อง take min กับ path MTU และที่ว่างคงเหลือในคิวส่ง

`pto()` คืนค่าประมาณค่า timeout ของการส่งซ้ำ ถ้าไม่มีตัวอย่างจะเป็นหนึ่งวินาที; `pacing_wait_for(byte, now)` คืนค่าเวลาที่ต้องรอเพื่อส่งจำนวนไบต์ที่กำหนด

`snapshot()` คืนค่า `CongestionSnapshot` ประกอบด้วย `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` และ `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` ให้การเข้าถึงแบบ shortcut

### โหมด

| โหมด        | แนวคิด                                                                                                           | การใช้งาน                                  |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | ประเมิน bandwidth และ min RTT, หมุนเวียนตาม ProbeBw และทำ ProbeRtt ลดหน้าต่าง                                    | ไฟล์ใหญ่, สำรองข้อมูล                      |
| `Smooth`    | ค่อยๆ ลดเวลาในคิวให้เข้าใกล้ค่าเป้าหมาย, รีเฟรช RTT baseline เป็นระยะ                                            | อัปเดตเบื้องหลัง, วิดีโอ, เกม              |
| `Balanced`  | slow-start, การเติบโตแบบ cubic, การถอยหลังตาม RFC 9438 เมื่อแพ็กเก็ตหายไป (beta = 0.7) และ cooldown ของการกู้คืน | ค่าเริ่มต้นทั่วไป                          |
| `Fixed`     | หน้าต่างคงที่และอัตราการ pacing คงที่                                                                            | ลิงก์ที่มีข้อจำกัด, ทดสอบแบบ deterministic |

`Highspeed` ปรับ pacing โดยพิจารณาจาก bandwidth การส่ง, เกรเดียนต์ของเวลาในคิว และ slope ของการหายไปของแพ็กเก็ต เมื่อเวลาในคิวต่ำกว่า 10 ms และไม่ได้เพิ่มขึ้น จะจัดการเหมือนการหายไปแบบสุ่ม: หน้าต่างไม่เปลี่ยน, ชดเชย pacing เป็น `bandwidth / (1 - อัตราการหายไป)`, เพดาน +25%, การหายไปจริงจะเติมด้วย selective retransmission เมื่อตรวจพบว่าการตัดจาก token bucket ของ ISP จะล็อกอัตราที่วัดได้ เมื่อจำกัดอัตราถูกยกเลิก จะ probe แบบขั้นบันได `2x → 4x → 8x`

เวลาในคิวของ `Smooth` คำนวณจาก `rtt - min_rtt - ack_delay`, ถ้าไม่เลยเพดานและอัตราการหายไปไม่แย่ลง จะข้ามการ halving; RTT baseline จะถูก refresh หลังหน้าต่าง 60 วินาที เพดาน burst ต่อครั้งคงที่ที่ 8 KiB

`Fixed` игноรมิให้ ACK และการหายไปของแพ็กเก็ตมีผลต่อหน้าต่าง อัปเดตเฉพาะสถิติ; instance ใหม่ใช้อัตราคงที่จากค่ากำหนด เมื่อสลับเข้าในขณะ runtime จะใช้อัตรา pacing ปัจจุบัน

### การกำหนดค่า

| ฟิลด์                | ค่าเริ่มต้น | ความหมาย                                |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 ไบต์ | หน้าต่างเริ่มต้น                        |
| `min_cwnd`           | 2 400 ไบต์  | เพดานล่างของหน้าต่าง                    |
| `max_cwnd`           | 64 MiB      | เพดานบนของหน้าต่าง                      |
| `pacing_gain_ppm`    | 1 000 000   | อัตราเร่งของ pacing, หน่วยเป็น 1 ในล้าน |
| `burst_byte_max`     | 64 KiB      | เพดาน burst ต่อครั้ง                    |
| `target_queue_delay` | 10 ms       | เป้าหมายเวลาในคิวของ `Smooth`           |

ในโหมด `Fixed` `pacing_gain_ppm` หมายถึงอัตรา pacing คงที่ หน่วยเป็นไบต์ต่อวินาที ไม่ใช่ gain. `sanitized()` จะ clamp หน้าต่างและเวลาเป้าหมายให้อยู่ในขอบเขตที่สมเหตุสมผล

### การเข้ารหัส/ถอดรหัสและเครื่องมือเชิงตัวเลข

`CongestionConfig`, `CongestionMode`, `CongestionState` และ `CongestionSnapshot` implement `Encode` และ `Decode` ของ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` เข้ารหัสเป็น microsecond `u64`, โหมดและสถานะเข้ารหัสเป็น `u8`; ค่า enum ที่ไม่ได้กำหนดจะคืนค่า error. `SendDecision` และ `HighspeedTuning` ใช้เฉพาะในระดับ local ไม่เข้า wire format

`num` โมดูลให้ `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` โดยใช้การคำนวณจำนวนจุดตรึง 64 บิตเพื่อหลีกเลี่ยงการหารแบบซอฟต์แวร์ 128 บิต; `time` โมดูลให้ `micro`; `MinMax` คือตัวกรองค่าสุดขั้วแบบหน้าต่างเลื่อน O(1) เมื่อต้องการประมาณค่าแบนด์วิธการส่งมอบด้วยตนเอง สามารถใช้ `DeliveryRateEstimator` ร่วมกับ `RateSample` และ `PktRateState` ได้โดยตรง

## รายละเอียดการประเมินประสิทธิภาพ

${ ./bench/detail.md }
