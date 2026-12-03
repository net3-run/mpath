Li ser 9 amûrên heterojen yên rastîn (heman amûr, heman frekans, kontrola `parity` ya diyarkerî derbas bû), encamên berawirdkirina navînîya geomitîk:

![Berawirdkirina lezgandina tevlihevkirina bbb û performansa amûrên rastîn yên gelek-host](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Yekîneya herikê `MiB/s`, yekîneya derengiya kodkirin-dekodkirina rû-û-rû `ns/op`:

| Bytebarên barkirinê | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Rêjeya lezgandinê |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64                  |             1454.0 |               146.8 |            42.0 |            415.7 |             9.90x |
| 512                 |             4663.7 |               199.9 |           104.7 |           2442.4 |            23.33x |
| 1400                |             5030.4 |               203.2 |           265.4 |           6569.1 |            24.75x |

Kûpa makîneya rewşa termtînalê û multiplexinga portên hevpar (navînîya geomitîk):

| Nîşanker                                         | Navînîya pîvandina rastîn |
| ------------------------------- | -----------------------: |
| `bbb-term` şîroveya VT (200x60)                  |               144.4 MiB/s |
| `bbb-term` cudahiya ekranê / renderkirina ANSI   |         86.9 us / 63.1 us |
| `bbb-term` bersiva pêşbîniya stûrkê              |                11.6 ns/op |
| `HioMpMux` ferhêniya portê ya hevpar a 4 seansan |  31.4 Kpps (31.81 us/pkt) |
| RTT ya stûrka loopback (P50 / P95)               |            31.2 / 67.2 us |
| Derengiya guherîna portê ya rovingê UDP          |                  260.9 us |
