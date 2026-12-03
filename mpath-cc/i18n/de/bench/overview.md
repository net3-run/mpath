Einzelrechner-Criterion-Mikrobenchmark (Apple M2 Max (12 Kerne, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Jede Probe führt eine ACK-Enqueue, eine Sendeentscheidung und einen Sendezeitstempel aus:

![Dauer einer einzelnen Entscheidungsoperation je Staukontrollmodus in mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Einheit in der Tabelle: `ns/op`, niedriger ist besser:

| Modus     | Mittelwert |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |
