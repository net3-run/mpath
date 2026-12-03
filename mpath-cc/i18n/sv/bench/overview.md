Enkelmaskin Criterion-mikrobenchmark (Apple M2 Max (12 kärnor, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Varje prov slutför en ACK-köinmattning, ett sändningsbeslut och en sändningstidsstämplning:

![mpath-cc: tid för ett enskilt beslut per trängningsläge](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Eheten i tabellen är `ns/op`, lägre är bättre:

| Läge      | Medelvärde |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |
