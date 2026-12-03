Enostanovski Criterion mikrobenchmark (Apple M2 Max (12 jedrov, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Vsaka vzorica opravi eno vvrstitev ACK-a, eno odločitev o pošiljanju in eno časovno oznako pošiljanja:

![mpath-cc – čas ene odločitve za vsak način zamašitve](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Enote v tabeli so `ns/op`, manjše je bolje:

| Način     | Povprečje |
| --------- | ---: |
| Highspeed |      83.1 |
| Smooth    |      54.5 |
| Balanced  |      45.2 |
