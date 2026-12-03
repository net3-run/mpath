Mikrobenchmark Criterion na pojedynczej maszynie (Apple M2 Max (12 rdzeni, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Każda próbka wykonuje jedno wstawienie ACK do kolejki, jedną decyzję o wysyłce i jeden zapis znacznika czasu wysyłki:

![mpath-cc: czas pojedynczej decyzji w poszczególnych trybach kontrolowania zatłoczenia](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Jednostka w tabeli: `ns/op`, im mniejsza, tym lepiej:

| Tryb      | Średnia |
| --------- | ---: |
| Highspeed |    83.1 |
| Smooth    |    54.5 |
| Balanced  |    45.2 |
