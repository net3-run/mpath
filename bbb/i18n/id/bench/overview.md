Hasil perbandingan rata-rata geometris berdasarkan 9 mesin fisik heterogen (mesin dan frekuensi sama, verifikasi deterministik `parity` lolos):

![Perbandingan percepatan ofuscasi bbb dan kinerja mesin fisik multi-host](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Satuan throughput adalah `MiB/s`, satuan latensi kode-dekode round-trip adalah `ns/op`:

| Byte beban | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Rasio percepatan |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64         |             1454.0 |               146.8 |            42.0 |            415.7 |            9.90x |
| 512        |             4663.7 |               199.9 |           104.7 |           2442.4 |           23.33x |
| 1400       |             5030.4 |               203.2 |           265.4 |           6569.1 |           24.75x |

Ringkasan state machine terminal dan multiplexing port bersama (rata-rata geometris):

| Metrik                                    |        Rata-rata terukur |
| ------------------------------- | -----------------------: |
| Parsing VT `bbb-term` (200x60)            |              144.4 MiB/s |
| Diff layar / rendering ANSI `bbb-term`    |        86.9 us / 63.1 us |
| Respons prediksi tombol `bbb-term`        |               11.6 ns/op |
| Forwarding port bersama 4 sesi `HioMpMux` | 31.4 Kpps (31.81 us/pkt) |
| RTT tombol loopback (P50 / P95)           |           31.2 / 67.2 us |
| Latensi roaming ganti port UDP            |                 260.9 us |
