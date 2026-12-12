เวลาประเมินผล：2026-12-01；Apple M2 Max（12 คอร์，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### 64 ไบต์

หน่วยหน่วงเวลาในตาราง `ns`，หน่วย throughput `MiB/s`。

| อัลกอริทึม              |  หน่วงเวลา |   Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 ไบต์

หน่วยหน่วงเวลาในตาราง `ns`，หน่วย throughput `MiB/s`。

| อัลกอริทึม              |  หน่วงเวลา |   Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 ไบต์

หน่วยหน่วงเวลาในตาราง `ns`，หน่วย throughput `MiB/s`。

| อัลกอริทึม              |  หน่วงเวลา |    Throughput |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### วิธีการประเมินผล

ทุกการวนซ้ำทำ seal แล้ว open แบบ in-place บนบัฟเฟอร์เดียวกัน ตรวจสอบความยาว plaintext。`ihash obfs` ทำเฉพาะการอำพรางและตรวจสอบความสมบูรณ์；`AES-128-GCM` ใช้ implementation แยกอิสระจาก `aes-gcm`；`obfs + AEAD-128` และ `obfs + AEGIS-128L` รวมหัว obfuscation กับ AEAD ที่คู่กัน。ตาราง replay ของ AEGIS ใช้งานซ้ำระหว่างตัวอย่าง ตัวนับ (counter) เพิ่มขึ้นทุก round。

### การทำซ้ำ

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
