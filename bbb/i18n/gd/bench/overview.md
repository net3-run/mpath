Toraidhean coimeas meadhan gheoimeatrach stèidhichte air 9 chnì fìor eadar-dhealaichte (an aon mheacanaid, an aon tricead, `parity` deimhinneach air a dhearbhadh):

![Coimeas luathachadh mìs-eòla bbb is cothromachd chnì fìor iomairt-chnì](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Tha an aonad sruthaidh ann an `MiB/s`, is an aonad dàil enco-daich tairbhe-is-tille ann an `ns/op`:

| Byte cuide | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Co-mheas luathaidh |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64         |             1454.0 |               146.8 |            42.0 |            415.7 |              9.90x |
| 512        |             4663.7 |               199.9 |           104.7 |           2442.4 |             23.33x |
| 1400       |             5030.4 |               203.2 |           265.4 |           6569.1 |             24.75x |

Geàrr-chunntas stàit-inneal a' chrìochan is ioma-mhultiplexing port co-roinnte (meadhan geoimeatrach):

| Tomhas                                                 |      Meadhan tomhas fìor |
| ------------------------------- | -----------------------: |
| `bbb-term` parsadh VT (200x60)                         |              144.4 MiB/s |
| `bbb-term` eadar-dhealachadh sgrìne / taisbeanadh ANSI |        86.9 us / 63.1 us |
| `bbb-term` freagairt ro-mheas putan                    |               11.6 ns/op |
| `HioMpMux` aiseag port co-roinnte 4 seiseanan          | 31.4 Kpps (31.81 us/pkt) |
| RTT putan lùibhte (P50 / P95)                          |           31.2 / 67.2 us |
| Dàil saor-siubhail atharrachadh port UDP               |                 260.9 us |
