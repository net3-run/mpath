Éin maskin, Criterion-mikrobenchmark (Apple M2 Max (12 kjernar, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Kvar prøve fullfører éin ACK-innkøying, eitt sendingsvedtak og eitt sendingstidstempel:

![Tid per einskildt vedtak i dei ulike trøkkmoduser til mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Einheita i tabellen er `ns/op`; jo lågare, jo betre:

| Modus     | Gjennomsnitt |
| --------- | ---: |
| Highspeed |         83.1 |
| Smooth    |         54.5 |
| Balanced  |         45.2 |
