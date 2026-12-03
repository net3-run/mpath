Geometric-mean comparison results across 9 heterogeneous physical machines (same machine, same frequency, deterministic `parity` check passed):

![bbb obfuscation speedup and multi-host real-hardware performance comparison](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Throughput is in `MiB/s`; round-trip encode/decode latency is in `ns/op`:

| Payload Bytes | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Speedup |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64            |             1454.0 |               146.8 |            42.0 |            415.7 |   9.90x |
| 512           |             4663.7 |               199.9 |           104.7 |           2442.4 |  23.33x |
| 1400          |             5030.4 |               203.2 |           265.4 |           6569.1 |  24.75x |

Terminal state machine and shared-port multiplexing summary (geometric mean):

| Metric                                      |            Measured Mean |
| ------------------------------- | -----------------------: |
| `bbb-term` VT parsing (200x60)              |              144.4 MiB/s |
| `bbb-term` screen diff / ANSI rendering     |        86.9 us / 63.1 us |
| `bbb-term` key prediction response          |               11.6 ns/op |
| `HioMpMux` 4-session shared-port forwarding | 31.4 Kpps (31.81 us/pkt) |
| Loopback key RTT (P50 / P95)                |           31.2 / 67.2 us |
| UDP port-change roaming switch latency      |                 260.9 us |
