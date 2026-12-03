9 ta geterogen fizik mashina asosida (aynan mashina, aynan chastota; deterministik `parity` tekshiruvi oʻtgan) geometrik oʻrtacha taqqoslash natijalari:

![bbb noziklash tezligi va koʻp serverli fizik mashinalarda ishlash samaradorligi taqqoslashi](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Oqim tezligi birligi `MiB/s`, ikki tomonlama kodlash-dekodlash kechikishi birligi `ns/op`:

| Yuklama baytlari | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Tezlashuv koeffitsienti |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64               |             1454.0 |               146.8 |            42.0 |            415.7 |                   9.90x |
| 512              |             4663.7 |               199.9 |           104.7 |           2442.4 |                  23.33x |
| 1400             |             5030.4 |               203.2 |           265.4 |           6569.1 |                  24.75x |

Terminal holat mashinas va umumiy port koʻp oqimli muxlatchi xulosasi (geometrik oʻrtacha):

| Koʻrsatkich                                     | Oʻlchangan oʻrtacha qiymat |
| ------------------------------- | -----------------------: |
| `bbb-term` VT tahlili (200x60)                  |                144.4 MiB/s |
| `bbb-term` ekranda farq / ANSI renderlash       |          86.9 us / 63.1 us |
| `bbb-term` tugma prognoz javobi                 |                 11.6 ns/op |
| `HioMpMux` 4 sessiya umumiy port oʻtkazish      |   31.4 Kpps (31.81 us/pkt) |
| Litsa tugma RTT (P50 / P95)                     |             31.2 / 67.2 us |
| UDP port oʻzgarishida koʻchib oʻtish kechikishi |                   260.9 us |
