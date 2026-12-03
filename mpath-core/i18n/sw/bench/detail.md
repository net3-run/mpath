Wakati wa upimaji: 2026-12-01; Apple M2 Max (vi 12, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Ushikilio wa Upande wa Data

Vipimo kwenye jedwali ni `ns`, ndogo zaidi ni bora zaidi; kuzungusha vifurushi 1k gumu kwa kila kifurushi.

| Kiwango                                                    |     Wastani |
| ------------------------ | ----------: |
| Ufunguo na uchambuzi wa kichwa cha fremu ya data           |        60.8 |
| Ufunguo na uchambuzi wa fremu ya ACK                       |       104.0 |
| Kuzungusha vifurushi 1k kutuma na kupokea (kila kifurushi) |     1,067.6 |
| Kujenga upya data 1 MiB njia nne bila mpangilio            |   139,725.3 |
| Njia 4 kupoteza vifurushi 5% kupona kwa SACK               | 1,610,945.6 |

### Mtiririko wa Upande wa Data

Vipimo kwenye jedwali ni `GiB/s`, kubwa zaidi ni bora zaidi.

| Kiwango                                          | Mtiririko |
| ------------------------ | ----: |
| Ufunguo na uchambuzi wa kichwa cha fremu ya data |     19.93 |
| Kujenga upya data 1 MiB njia nne bila mpangilio  |      6.99 |
| Njia 4 kupoteza vifurushi 5% kupona kwa SACK     |      0.75 |

Kuzungusha vifurushi 1k ni 0.94 Mpps.

### Mbinu ya Upimaji

Kila kiwango kinaondanua kwa sekunde 3 peke yake, kisha kukusanya mifano 100 kutoa wastani. Ufunguo na uchambuzi wa kichwa cha fremu na fremu ya ACK hutumia mzigo wa nyumbua 1300; kupona njia nne kinafungwa na kupoteza vifurushi 5% na jumla ya MB 1.3; kujenga upya bila mpangilio hutumia ujumbe wa MiB 1, kila kipande kinafika bila mpangilio.

### Kupiga Tena

```sh
cargo bench -p mpath-core --bench core_hotpath
```
