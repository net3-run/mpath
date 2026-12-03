9 heterojen fiziksel makineye (aynı makine, aynı frekans, deterministik `parity` doğrulaması geçti) dayanan geometrik ortalama karşılaştırma sonuçları:

![bbb bulanıklaştırma hız artışı ve çok makine fiziksel performans karşılaştırması](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Debilite birimi `MiB/s`, gidiş-dönüş kodlama/çözme gecikmesi birimi `ns/op`:

| Yük baytı | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Hızlanma oranı |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64        |             1454.0 |               146.8 |            42.0 |            415.7 |          9.90x |
| 512       |             4663.7 |               199.9 |           104.7 |           2442.4 |         23.33x |
| 1400      |             5030.4 |               203.2 |           265.4 |           6569.1 |         24.75x |

Terminal durum makinesi ve ortak port çoklama özet (geometrik ortalama):

| Metrik                                     |         Ölçülen ortalama |
| ------------------------------- | -----------------------: |
| `bbb-term` VT ayrıştırma (200x60)          |              144.4 MiB/s |
| `bbb-term` ekran farkı / ANSI çizimi       |        86.9 us / 63.1 us |
| `bbb-term` tuş tahmini yanıtı              |               11.6 ns/op |
| `HioMpMux` 4 oturum ortak port yönlendirme | 31.4 Kpps (31.81 us/pkt) |
| Döngü tuşu RTT (P50 / P95)                 |           31.2 / 67.2 us |
| UDP port gezgin geçiş gecikmesi            |                 260.9 us |
