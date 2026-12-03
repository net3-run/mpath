# Kontrol Kemacetan Multi-Lintasan

Menyediakan kontrol kemacetan tanpa I/O, tanpa alokasi, tanpa objek trait untuk setiap lintasan logis: input berupa sampel konfirmasi, kehilangan paket, dan timeout; output berupa jendela, pacing, dan keputusan pengiriman. Waktu disisipkan oleh pemanggil melalui `Instant`, pengendali tidak memulai timer.

Beberapa lintasan dalam satu koneksi masing-masing memegang instans independen. Empat algoritma di-dispatch secara statis menggunakan `match`, dapat diganti di tempat selama runtime dan mewarisi jendela, RTT, byte dalam perjalanan, serta status pacing.

## Perbandingan Kinerja

${ ./bench/overview.md }

## Penggunaan dan Antarmuka

```rust
//! Mendemonstrasikan pengiriman sampel konfirmasi dan kehilangan paket, konsumsi keputusan pengiriman, dan penggantian mode kontrol kemacetan di tempat.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Lapisan transmisi melaporkan satu sampel konfirmasi lintasan
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Scheduler menanyakan apakah dapat mengirim saat ini dan batas burst per batch
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Mengganti mode di tempat selama runtime, mempertahankan jendela, RTT, byte dalam perjalanan, dan status pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Peristiwa kehilangan paket menyebabkan jendela Balanced mundur
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Saat mengganti kembali, mewarisi jendela yang telah menyusut, bukan memulai ulang slow start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstruksi dan Penggantian

`Congestion::new(mode, cfg, now)` membuat pengendali mode yang ditentukan, `with_default(cfg, now)` menggunakan `Highspeed`, `new_with_tuning` secara tambahan menentukan parameter engine berkecepatan tinggi, `from_core` memulihkan dari `CoreState` yang sudah ada.

`switch_mode(mode, now)` mengganti algoritma di tempat dan mengembalikan `SwitchEvent`, yang berisi mode lama, mode baru, serta `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` yang diwarisi.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` digunakan untuk mengkueri atau memigrasikan status internal.

### Input Peristiwa

Field `AckSample` mencakup `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered`, dan `delivered_time`; `ack_delay` akan dikurangkan dari delay antrean. `on_ack` mengirim satu konfirmasi, `on_ack_with` / `on_ack_rate` dapat menyertakan sampel laju tambahan.

`persistent` pada `LossSample` menunjukkan satu putaran pemulihan belum diperbaiki. `on_loss` mengirim kehilangan paket, `on_loss_detail(sample, repeat_loss)` menandai paket transmisi ulang yang hilang lagi (LADR); kehilangan berulang selama pendinginan pemulihan tidak mengurangi jendela secara berulang.

`on_timeout(now)` mengosongkan byte dalam perjalanan, menurunkan jendela ke batas bawah, dan melakukan pengujian ulang. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` menangani penanda kemacetan ECN, `refund_spurious_loss(byte)` mengembalikan paket yang disalahartikan sebagai hilang.

### Pendaftarang dan Kueri Pengiriman

`on_sent(byte)` mendaftar jumlah byte yang diserahkan ke NIC; `on_sent_at(byte, now)` sekaligus mencatat waktu pengiriman, untuk perhitungan pacing; `on_overhead_at` mendaftar volume pengiriman termasuk overhead header.

`decision(now)` mengembalikan `SendDecision`:

- `can_send`: apakah byte dalam perjalanan lebih kecil dari jendela.
- `pacing_delay`: berapa lama harus menunggu hingga jendela waktu pacing berikutnya dibuka.
- `cwnd`, `inflight`: jendela saat ini dan byte dalam perjalanan.
- `burst_byte_max`: batas burst per kali, diambil `min(batas_konfigurasi, cwnd)`; `Smooth` lagi diperketat ke 8 KiB. Pemanggil tetap harus mengambil nilai minimum dengan MTU lintasan dan sisa antrean pengiriman.

`pto()` mengembalikan perkiraan timeout transmisi ulang, satu detik jika tidak ada sampel; `pacing_wait_for(byte, now)` mengembalikan waktu tunggu untuk mengirim jumlah byte yang ditentukan.

`snapshot()` mengembalikan `CongestionSnapshot`, berisi `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm`, dan `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` menyediakan akses cepat.

### Mode

| Mode        | Pendekatan                                                                                                        | Kegunaan                                   |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Mengestimasi bandwidth dan RTT minimum, rotasi ProbeBw dan ProbeRtt untuk menurunkan jendela                      | File besar, backup                         |
| `Smooth`    | Menghampiri delay antrean ke nilai target, memperbarui RTT baseline secara periodik                               | Pembaruan latar, video, game               |
| `Balanced`  | Slow start, pertumbuhan kubik, pengunduran RFC 9438 untuk kehilangan paket (beta = 0.7) dan pendinginan pemulihan | Default universal                          |
| `Fixed`     | Jendela tetap dan laju pacing tetap                                                                               | Lintasan terbatas, pengujian deterministik |

`Highspeed` menggabungkan bandwidth yang terkirim, gradien delay antrean, dan kemiringan kehilangan paket untuk menyesuaikan pacing. Ketika delay antrean di bawah 10 ms dan tidak meningkat, diperlakukan sebagai kehilangan acak: jendela tidak berubah, pacing dikompensasi ke `bandwidth / (1 - tingkat_kehilangan)`, batas atas +25%, kehilangan nyata dilengkapi oleh transmisi ulang selektif. Setelah terdeteksi pemangkasan token bucket ISP, laju terukur dikunci; saat pembatasan dihapus, pengujian bertingkat `2x → 4x → 8x` dilakukan.

Delay antrean `Smooth` adalah `rtt - min_rtt - ack_delay`; jika tidak melebihi batas dan kehilangan tidak memburuk, pemangkasan setengah dilewati; RTT baseline diperbarui setelah jendela 60 detik. Batas burst per kali tetap 8 KiB.

`Fixed` mengabaikan pengaruh konfirmasi dan kehilangan terhadap jendela, hanya memperbarui statistik; instans baru menggunakan laju tetap dari konfigurasi, saat masuk selama runtime melanjutkan laju pacing saat ini.

### Konfigurasi

| Field                | Nilai default | Deskripsi                            |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byte   | Jendela awal                         |
| `min_cwnd`           | 2 400 byte    | Batas bawah jendela                  |
| `max_cwnd`           | 64 MiB        | Batas atas jendela                   |
| `pacing_gain_ppm`    | 1 000 000     | Gain pacing, dalam satuan per-sejuta |
| `burst_byte_max`     | 64 KiB        | Batas burst per kali                 |
| `target_queue_delay` | 10 ms         | Target delay antrean `Smooth`        |

Pada mode `Fixed`, `pacing_gain_ppm` menyatakan laju pacing tetap, dalam satuan byte per detik, bukan gain. `sanitized()` akan membatasi jendela dan target delay ke rentang yang wajar.

### Enkoding/Dekoding dan Utilitas Numerik

`CongestionConfig`, `CongestionMode`, `CongestionState`, dan `CongestionSnapshot` mengimplementasikan `Encode` dan `Decode` dari [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` dienkoding sebagai mikrosekon `u64`, mode dan state dienkoding sebagai `u8`; nilai enumerasi yang belum didefinisikan mengembalikan error. `SendDecision` dan `HighspeedTuning` hanya digunakan secara lokal, tidak masuk ke format wire.

Modul `num` menyediakan `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, menggunakan aritmetika titik tetap 64-bit untuk menghindari pembagian 128-bit perangkat lunak; modul `time` menyediakan `micro`; `MinMax` adalah filter nilai ekstrem jendela geser O(1). Saat perlu memperkirakan bandwidth pengiriman sendiri, Anda dapat langsung menggunakan `DeliveryRateEstimator` bersama `RateSample`, `PktRateState`.

## Rincian Evaluasi Kinerja

${ ./bench/detail.md }
