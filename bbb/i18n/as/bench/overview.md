৯ টি বৈষম্যপূৰ্ণ প্ৰকৃত যন্ত্ৰৰ (একেই যন্ত্ৰ, একেই ফ্ৰিকোৱেন্সি; নিৰ্ণয়তমক `parity` পৰীক্ষা প্ৰাপ্ত) ভিত্তিত জ্যামিতিক গড়ৰ তুলনামূলক ফলাফল:

![bbb obfuscation speedup আৰু বহু-হ'ষ্ট প্ৰকৃত যন্ত্ৰৰ পৰিৱৰ্তন তুলনা](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

throughput ৰ একক `MiB/s`, round-trip codec latency ৰ একক `ns/op`:

| load bytes | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | speedup ratio |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64         |             1454.0 |               146.8 |            42.0 |            415.7 |         9.90x |
| 512        |             4663.7 |               199.9 |           104.7 |           2442.4 |        23.33x |
| 1400       |             5030.4 |               203.2 |           265.4 |           6569.1 |        24.75x |

terminal state machine আৰু shared port multiplexing ৰ summary (জ্যামিতিক গড়):

| metric                                      |            measured mean |
| ------------------------------- | -----------------------: |
| `bbb-term` VT parsing (200x60)              |              144.4 MiB/s |
| `bbb-term` screen diff / ANSI rendering     |        86.9 us / 63.1 us |
| `bbb-term` key prediction response          |               11.6 ns/op |
| `HioMpMux` 4 session shared port forwarding | 31.4 Kpps (31.81 us/pkt) |
| loopback key RTT (P50 / P95)                |           31.2 / 67.2 us |
| UDP port switching roaming latency          |                 260.9 us |
