Ühe masina Criterion mikrobenchimark (Apple M2 Max (12 tuuma, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Iga proov paneb veergu ühe ACK-i, teeb ühe saatmiskorralduse ja paneb ühe saatmise ajamärgi:

![mpath-cc – ühe otsuse kulu igas kongestatsioonirežiimis](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Tabelu ühikuks on `ns/op` – mida vähem, seda parem:

| Režiim    | Keskmine |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |
