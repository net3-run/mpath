Egyetlen gépes Criterion mikrobenchmark (Apple M2 Max (12 mag, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Mintaenként egy ACK sorbaállítás, egy küldési döntés és egy küldési időbélyeg:

![mpath-cc – egyes congestiómódonkénti egyetlen döntési idő](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Egység a táblázatban `ns/op`, minél kisebb, annál jobb:

| MÓD       | Átlag |
| --------- | ---: |
| Highspeed |  83.1 |
| Smooth    |  54.5 |
| Balanced  |  45.2 |
