เวลาทดสอบ: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### การวิเคราะห์ VT

หน่วยในตาราง `MiB/s` ยิ่งมากยิ่งดี; อินพุตทั้งหมดเป็นเฟรมเดียวของหน้าจอ 200×60.

| โหลด                          | Throughput |
| --------------------------- | -----: |
| SGR ซ้ำ                       |     1039.1 |
| ASCII ล้วน                    |      700.3 |
| ผสม ANSI/UTF-8                |      673.0 |
| Scroll เต็มจอ                 |      507.5 |
| CJK ล้วน                      |      315.8 |
| CJK ผสม                       |      206.3 |
| ผสม ANSI/UTF-8 (ถือ snapshot) |      662.9 |

### Diff และ Rendering

หน่วยในตาราง `µs` ยิ่งน้อยยิ่งดี.

| การดำเนินการ                       | ค่าเฉลี่ย |
| ------------------------ | ----: |
| Diff encoding                      |     19.67 |
| Diff encoding (เขียน buffer วนซ้ำ) |     19.90 |
| Diff round-trip                    |     51.40 |
| Diff decoding                      |     30.39 |
| ANSI rendering                     |     27.46 |
| Diff encoding cell เดียว           |     0.419 |
| ANSI rendering cell เดียว          |     0.427 |
| Scroll diff encoding               |     1.383 |
| Scroll ANSI rendering              |     1.202 |

### การทำนายและ State Synchronization

หน่วยการทำนายในตาราง `ns` หน่วยที่เหลือ `µs`.

| Baseline                           | ค่าเฉลี่ย |
| ---------------------- | ----: |
| การทำนายคีย์                       |      44.2 |
| SSP Dictionary diff encoding       |     47.91 |
| SSP Reverse-shard reassembly 280 B |     88.01 |

### วิธีการทดสอบ

การวิเคราะห์ VT ให้อินพุตเฟรม 200×60 ที่สร้างไว้ล่วงหน้าซ้ำๆ ครอบคลุม ASCII ล้วน, CJK, SGR และ scroll เต็มจอ; diff และ rendering วัดแยกกันบนจอเต็มและแก้ไข cell เดียว; การทำนายวัดการเข้าคิวคีย์ครั้งเดียวและ local echo; SSP shard วัดการ compress 40 เฟรมและ reverse reassembly 280 ไบต์.

### การทำซ้ำ

```sh
cargo bench -p bbb-term --bench term_hotpath
```
