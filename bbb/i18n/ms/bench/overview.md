Keputusan perbandingan purata geometri berdasarkan 9 mesin fizikal berbeza jenis (mesin sama frekuensi, pengesahan `parity` deterministik lulus):

![Pencerapan obfuskasi bbb dan perbandingan prestasi mesin fizikal pelbagai host](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Unit aliran ialah `MiB/s`, unit kelewatan bolak-balik pengodean/pemecahan kod ialah `ns/op`:

| Bait beban | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Nisbah peceriaan |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64         |             1454.0 |               146.8 |            42.0 |            415.7 |            9.90x |
| 512        |             4663.7 |               199.9 |           104.7 |           2442.4 |           23.33x |
| 1400       |             5030.4 |               203.2 |           265.4 |           6569.1 |           24.75x |

Ringkasan mesin keadaan terminal dan pelipatgandaan port berkongsi (purata geometri):

| Metrik                                             | Purata pengukuran sebenar |
| ------------------------------- | -----------------------: |
| `bbb-term` Tafsiran VT (200x60)                    |               144.4 MiB/s |
| `bbb-term` Perbezaan skrin / Penulisan semula ANSI |         86.9 us / 63.1 us |
| `bbb-term` Respons ramalan tekanan kekunci         |                11.6 ns/op |
| `HioMpMux` Pendahuan port berkongsi 4 sesi         |  31.4 Kpps (31.81 us/pkt) |
| RTT tekanan kekunci gelung (P50 / P95)             |            31.2 / 67.2 us |
| Kelewatan pertukaran port UDP pengembaraan         |                  260.9 us |
