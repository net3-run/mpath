9 heterogen fiziki cihaz (eyni cihaz, eyni tezlik, deterministik `parity` yoxlamadan keçmiş) əsasında həndəsi ortaçı müqayisə nəticələri：

![bbb qarışdırma sürətləndirməsi və çoxhostlu fiziki cihaz performans müqayisəsi](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Keçirim vahidi `MiB/s`, gediş-görüş kodlaşdırma gecikməsi vahidi `ns/op`:

| Yük baytları | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Sürət nisbəti |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64           |             1454.0 |               146.8 |            42.0 |            415.7 |         9.90x |
| 512          |             4663.7 |               199.9 |           104.7 |           2442.4 |        23.33x |
| 1400         |             5030.4 |               203.2 |           265.4 |           6569.1 |        24.75x |

Terminal vəziyyət avtomatı və paylaşılan port çoxsaylama xülasəsi (həndəsi ortaçı):

| Mərtəbə                                          |      Ölçülən orta qiymət |
| ------------------------------- | -----------------------: |
| `bbb-term` VT təhlili (200x60)                   |              144.4 MiB/s |
| `bbb-term` ekran fərqi / ANSI render             |        86.9 us / 63.1 us |
| `bbb-term` düymə proqnozlaşdırma cavabı          |               11.6 ns/op |
| `HioMpMux` 4 sessiya paylaşılan port yönləndirmə | 31.4 Kpps (31.81 us/pkt) |
| Loopback düymə RTT (P50 / P95)                   |           31.2 / 67.2 us |
| UDP port dəyişdirmə roving gecikmə               |                 260.9 us |
