Ģeometriskā vidējā salīdzināšana, balstīta 9 heterogēnu fizisko mašīnu (tā pati mašīna, tā pati frekvence, deterministiskā `parity` pārbaude izpildīta) testēšanā:

![bbb obskurēšanas paātrinājums un daudzu hostu fizisko mašīnu veiktspējas salīdzinājums](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Caurplūdes vienība ir `MiB/s`, tālruktuves kodēšanas/dekodēšanas aizkavējuma vienība ir `ns/op`:

| Slodzes baiti | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Paātrinājuma koeficients |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64            |             1454.0 |               146.8 |            42.0 |            415.7 |                    9.90x |
| 512           |             4663.7 |               199.9 |           104.7 |           2442.4 |                   23.33x |
| 1400          |             5030.4 |               203.2 |           265.4 |           6569.1 |                   24.75x |

Termināļa stāvokļu mašīnas un koplietojamā porta daudzkanaliskuma kopsavilkums (ģeometriskais vidējais):

| Rādītājs                                           |      Izmērītais vidējais |
| ------------------------------- | -----------------------: |
| `bbb-term` VT izpāršana (200x60)                   |              144.4 MiB/s |
| `bbb-term` ekrāna atšķirība / ANSI renderēšana     |        86.9 us / 63.1 us |
| `bbb-term` tustiņu prognozes atbilde               |               11.6 ns/op |
| `HioMpMux` 4 sesiju koplietojamā porta pārvadīšana | 31.4 Kpps (31.81 us/pkt) |
| Cirkulārā tustiņa RTT (P50 / P95)                  |           31.2 / 67.2 us |
| UDP porta maiņas un roamsa pārejas aizkavējums     |                 260.9 us |
