අසමාන භෞතික මැෂින 9 ක් (එකම මැෂින්, එකම ආසුහාර සංඛ්‍යාතය, නිර්ණායක `parity` පරීක්ෂණය සාර්ථක) පදනම් කරගත් ජ්‍යාමිතික මධ්‍යන්‍ය සසඳාම ප්‍රතිඵල:

![bbb obfuscation ත්වරණය සහ බහු-මැෂින් භෞතික කාර්යදර්ශන සසඳාම](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

throughput ඒකකය `MiB/s`, round-trip encode/decode delay ඒකකය `ns/op`:

| payload bytes | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | ත්වරණ අනුපාතය |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64            |             1454.0 |               146.8 |            42.0 |            415.7 |         9.90x |
| 512           |             4663.7 |               199.9 |           104.7 |           2442.4 |        23.33x |
| 1400          |             5030.4 |               203.2 |           265.4 |           6569.1 |        24.75x |

terminal state machine සහ shared port multiplexing සාරාංශය (ජ්‍යාමිතික මධ්‍යන්‍ය):

| සූචිය                                       |        මිනුම් මධ්‍යන්‍යය |
| ------------------------------- | -----------------------: |
| `bbb-term` VT විශ්ලේෂණය (200x60)            |              144.4 MiB/s |
| `bbb-term` තිර වෙනස / ANSI rendering        |        86.9 us / 63.1 us |
| `bbb-term` key prediction response          |               11.6 ns/op |
| `HioMpMux` 4 session shared port forwarding | 31.4 Kpps (31.81 us/pkt) |
| loopback key RTT (P50 / P95)                |           31.2 / 67.2 us |
| UDP port-switch roaming delay               |                 260.9 us |
