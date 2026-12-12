ผลการทดสอบ loopback ในเครื่อง (3 implementation × 2 ประเภทสถานการณ์): mpath เทียบกับ QUIC ภาพรวมประมาณ 1.5 เท่า (throughput สตรีม 1.68 เท่า, P50 RTT 1.38 เท่า), เทียบกับ TCP throughput สตรีม 0.07 เท่า, P50 RTT 1.45 เท่า

![mpath-hio เปรียบเทียบ throughput สตรีมแบบ end-to-end กับ RTT ต่อคู่แข่ง](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## การเปรียบเทียบกับคู่แข่ง

### Throughput สตรีม

หน่วยในตารางคือ `MiB/s` ยิ่งค่าสูงยิ่งดี:

| Implementation  | Throughput สตรีม | เทียบกับ mpath | เทียบกับ QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### ความหน่วงไป-กลับ

หน่วยในตารางคือ `µs` ยิ่งค่าต่ำยิ่งดี รูปแบบการเทียบ QUIC/TCP คือ `อัตราส่วน P50 / อัตราส่วน P95`:

| Implementation  | P50 | P95 | เทียบกับ QUIC (P50/P95) | เทียบกับ TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## เส้นทางทำงานภายใน (hot path)

ไมโครเบนช์มาร์ก Criterion ในเครื่องเดียว (Apple M2 Max (12 คอร์, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`) เส้นทางร้อนของ zero-copy และ page pool:

![mpath-hio เวลาที่ใช้ในเส้นทางร้อนของ zero-copy และ memory pool](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

หน่วยในตารางคือ `ns/op` ยิ่งต่ำยิ่งดี:

| เส้นทาง                    |   ค่าเฉลี่ย |
| ----------------------- | -----: |
| GRO zero-copy ร่วม 44 segments    |  187.2 |
| GRO copy 44 segments          | 1590.4 |
| page pool seal/open 1380 B   |  183.6 |
| heap copy seal/open 1380 B |  179.3 |

UDP 64×1380 batch send/recv 352.0 µs (239.3 MiB/s), TCP loopback RTT 37.2 µs; timer wheel ต่อ session 11.5 ถึง 40.6 ns

ดูรายละเอียดการแยกย่อยทั้งหมดได้ที่ "รายละเอียดการประเมินประสิทธิภาพ" ท้ายเอกสาร
