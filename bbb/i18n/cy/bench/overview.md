Canlyniadau cymhariaeth gyfartaledd geometrig seiliedig ar 9 peiriant gweithredol anghytbol (un peiriant, un amlder, gwiriad `parity` rhagosbodol wedi'i gyhyrwyddo):

![Cymhariaeth perfformiad peiriannau gweithredol aml-host a chyflymiad anhyderu bbb](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Mae unedau trwythlws yn `MiB/s`, ac unedau oedi tro-lletr amgodio a dadgodi yn `ns/op`:

| Bythrau llwyth | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Cymhareb cyflymiad |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64             |             1454.0 |               146.8 |            42.0 |            415.7 |              9.90x |
| 512            |             4663.7 |               199.9 |           104.7 |           2442.4 |             23.33x |
| 1400           |             5030.4 |               203.2 |           265.4 |           6569.1 |             24.75x |

Crynodeb peiriant cyflwr terfynol a lluosogio porthau rannu (cyfartaledd geometrig):

| Metrig                                         |     Cyfartaledd mesuriad |
| ------------------------------- | -----------------------: |
| `bbb-term` dadansoddiad VT (200x60)            |              144.4 MiB/s |
| `bbb-term` gwahaniaeth sgrin / darlleniad ANSI |        86.9 us / 63.1 us |
| `bbb-term` ymateb rhagfynegi allwys            |               11.6 ns/op |
| `HioMpMux` cyfeirio porthau rannu 4 sesiwn     | 31.4 Kpps (31.81 us/pkt) |
| RTT allwys loopback (P50 / P95)                |           31.2 / 67.2 us |
| Oedi newid porth UDP cerdded                   |                    260.9 |
