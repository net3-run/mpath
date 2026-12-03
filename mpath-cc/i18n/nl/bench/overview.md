Criterion-microbenchmark op één machine (Apple M2 Max (12 kernen, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Elke steekproef plaatst één ACK in de wachtrij, neemt één verzendbeslissing en registreert één verzendtijdstempel:

![Tijd per beslissing voor de congestiemodi van mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

De eenheid in de tabel is `ns/op`; hoe lager, hoe beter:

| Modus     | Gemiddelde |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |
