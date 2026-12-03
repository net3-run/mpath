# Kawalan Kesesakan Pelbagai Laluan

Menyediakan kawalan kesesakan tanpa I/O, tanpa alokasi dan tanpa objek trait bagi setiap laluan logik: input ialah sampel pengesahan, hilang pakej dan tamat tempoh; output ialah tetingkap, pacing dan keputusan hantaran. Masa dilepaskan oleh pemanggil sebagai `Instant`; pengawal tidak memulakan pemasa.

Setiap laluan dalam sambungan yang sama memegang instansi bebas. Empat algoritma dipecahkan secara statik menggunakan `match`; boleh beralih secara in-situ semasa berjalan dan mewarisi tetingkap, RTT, bait dalam laluan serta keadaan pacing.

## Perbandingan Prestasi

${ ./bench/overview.md }

## Penggunaan dan Antara Muka

```rust
//! Menghantar sampel pengesahan dan hilang pakej, memproses keputusan hantaran dan beralih mod kawalan kesesakan secara in-situ.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Lapisan transmisi melaporkan satu sampel pengesahan laluan
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Penjadual menyemak sama ada boleh menghantar sekarang dan had pancuran satu-batch
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Beralih mod secara in-situ semasa berjalan, mengekalkan tetingkap, RTT, bait dalam laluan dan keadaan pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Peristiwa hilang pakej menyebabkan tetingkap Balanced surut
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Beralih semula mewarisi tetingkap yang telah dikurangkan, bukan mula semula permulaan perlahan
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Pembinaan dan Peralihan

`Congestion::new(mode, cfg, now)` mewujudkan pengawal dalam mod yang dinyatakan, `with_default(cfg, now)` menggunakan `Highspeed`, `new_with_tuning` menetapkan parameter enjin pantas tambahan, `from_core` memulihkan dari `CoreState` sedia ada.

`switch_mode(mode, now)` menggantikan algoritma secara in-situ dan mengembalikan `SwitchEvent`, yang mengandungi mod lama, mod baru serta `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` yang diwarisi.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` digunakan untuk pertanyaan atau pemindahan keadaan dalaman.

### Input Peristiwa

Medan `AckSample` termasuk `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` dan `delivered_time`; `ack_delay` akan ditolak daripada kelewatan barisan. `on_ack` menghantar satu pengesahan, `on_ack_with` / `on_ack_rate` boleh disertakan dengan sampel kadar tambahan.

`persistent` pada `LossSample` menunjukkan satu pusingan pemulihan masih belum dipulihkan. `on_loss` menghantar kehilangan pakej, `on_loss_detail(sample, repeat_loss)` menanda pakej penghantaran semula hilang sekali lagi dengan `repeat_loss` (LADR); kehilangan berulang dalam tempoh sejuk pemulihan tidak mengurangkan tetingkap berulang kali.

`on_timeout(now)` mengosongkan bait dalam laluan, menurunkan tetingkap ke had bawah dan meneroka semula. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` memproses penanda kesesakan ECN, `refund_spurious_loss(byte)` mengembalikkan kehilangan pakej palsu.

### Pendaftaran Hantaran dan Pertanyaan

`on_sent(byte)` mendaftar bilangan bait diserahkan ke kad rangkaian; `on_sent_at(byte, now)` sekaligus merekodkan masa penghantaran untuk pengiraan pacing; `on_overhead_at` mendaftar jumlah hantaran termasuk kos kepala.

`decision(now)` mengembalikan `SendDecision`:

- `can_send`: sama ada bait dalam laluan kurang daripada tetingkap.
- `pacing_delay`: berapa lama lagi perlu menunggu sebelum tetingkap masa pacing seterusnya dibuka.
- `cwnd`, `inflight`: tetingkap semasa dan bait dalam laluan.
- `burst_byte_max`: had pancuran per kali, diambil sebagai `min(had konfigurasi, cwnd)`; `Smooth` mengetatkannya lagi kepada 8 KiB. Pemanggil masih perlu mengambil nilai minimum dengan MTU laluan dan baki barisan penghantaran.

`pto()` menganggarkan tamat tempoh penghantaran semula; satu saat jika tiada sampel; `pacing_wait_for(byte, now)` mengembalikan tempoh tunggu untuk menghantar bilangan bait tertentu.

`snapshot()` mengembalikan `CongestionSnapshot`, mengandungi `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` dan `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` menyediakan akses pantas.

### Mod

| Mod         | Pendekatan                                                                                                             | Kegunaan                           |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Anggarkan lebar jalur dan RTT minimum, berputar mengikut ProbeBw dan menjalankan penemuan ProbeRtt penurunan tetingkap | Fail besar, sandaran               |
| `Smooth`    | Mendekati nilai sasaran kelewatan barisan, membarisi RTT garis dasar secara berkala                                    | Kemas kini latar, video, permainan |
| `Balanced`  | Permulaan perlahan, pertumbuhan pangkat tiga, surut kehilangan pakej RFC 9438 (beta = 0.7) dan sejuk pemulihan         | Lalui am                           |
| `Fixed`     | Tetingkap tetap dan kadar pacing tetap                                                                                 | Pautan terhad, ujian deterministik |

`Highspeed` menggabungkan lebar jalur penghantaran, kecerunan kelewatan barisan dan kecerunan kehilangan pakej untuk melaraskan pacing. Apabila kelewatan barisan di bawah 10 ms dan tidak meningkat, ia dianggap kehilangan rawak: tetingkap tidak berubah, pacing dipampasan kepada `lebar jalur / (1 - kadar kehilangan)`, had maksimum +25%, kehilangan sebenar ditambah melalui penghantaran semula selektif. Setelah mengenali pemotongan tong token ISP, kadar terukur dikunci; apabila had kelajuan dilepaskan, penemuan dilakukan secara berundak `2x → 4x → 8x`.

Kelewatan barisan `Smooth` ialah `rtt - min_rtt - ack_delay`; pengurangan separuh dilangkau jika tidak melebihi had dan kehilangan pakej tidak memburuk; RTT garis dasar diperbaharui selepas tetingkap 60 saat. Had pancuran per kali ditetapkan 8 KiB.

`Fixed` mengabaikan kesan pengesahan dan kehilangan pakej ke atas tetingkap, hanya mengemas kini statistik; instansi baharu menggunakan kadar tetap dalam konfigurasi, beralih semasa berjalan mengekalkan kadar pacing semasa.

### Konfigurasi

| Medan                | Nilai lalai | Maksud                             |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bait | Tetingkap awal                     |
| `min_cwnd`           | 2 400 bait  | Had bawah tetingkap                |
| `max_cwnd`           | 64 MiB      | Had atas tetingkap                 |
| `pacing_gain_ppm`    | 1 000 000   | Gain pacing, dalam unit per-juta   |
| `burst_byte_max`     | 64 KiB      | Had pancuran per kali              |
| `target_queue_delay` | 10 ms       | Sasaran kelewatan barisan `Smooth` |

Dalam mod `Fixed`, `pacing_gain_ppm` mewakili kadar pacing tetap, unit bait sesaat, bukan gain. `sanitized()` akan mengekang tetingkap dan kelewatan sasaran kepada julat munasabah.

### Pengekodan dan Penyakodan serta Alat Nilai

`CongestionConfig`, `CongestionMode`, `CongestionState` dan `CongestionSnapshot` melaksanakan `Encode` dan `Decode` daripada [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` dikodekan sebagai mikrosaat `u64`, mod dan keadaan dikodekan sebagai `u8`; nilai enum yang tidak ditakrifkan mengembalikan ralat. `SendDecision` dan `HighspeedTuning` hanya digunakan secara setempat, tidak masuk ke format talian.

Modul `num` menyediakan `mul_div`, `mul_div_ppm`, `mul_div_ns`, dan `byte_per_sec`, menggunakan aritmetik titik tetap 64 bit untuk mengelakkan pembahagian 128 bit secara perisian; modul `time` menyediakan `micro`; `MinMax` ialah penapis nilai ekstrem tetingkap meluncur O(1). Apabila perlu menganggar lebar jalur penghantaran sendiri, anda boleh terus menggunakan `DeliveryRateEstimator` bersama `RateSample` dan `PktRateState`.

## Butiran Penilaian Prestasi

${ ./bench/detail.md }
