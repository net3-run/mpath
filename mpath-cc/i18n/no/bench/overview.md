Standalone Criterion-mikrobenchmark (Apple M2 Max (12 kjerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Hver prøve utfører én ACK-kølegging, én sendebeslutning og ett sendetidsstempel:

![Enkel beslutningstid for hver kongestmodus i mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Enheter i tabellen: `ns/op`, lavere er bedre:

| Modus     | Gjennomsnitt |
| --------- | ---: |
| Highspeed |         83.1 |
| Smooth    |         54.5 |
| Balanced  |         45.2 |
