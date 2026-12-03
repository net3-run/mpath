Enkeltmaskin-Criterion-mikrobenchmark (Apple M2 Max (12 kerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Hvert prøvenummer udfører én ACK-køindsætning, én afsendelsesbeslutning og ét afsendelses-tidsstempel:

![mpath-cc: beslutningstid pr. trængselsmodus](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Enhed i tabellen `ns/op`, jo lavere desto bedre:

| Modus     | Gennemsnit |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |
