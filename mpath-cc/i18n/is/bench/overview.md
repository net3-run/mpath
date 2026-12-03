Criterion-smábúningur á einni véla (Apple M2 Max (12 kjörnum, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Hvert sýni klárar eina ACK-raðun, eina sendingarúrskurð og eina sendingartímastimpil:

![mpath-cc – endingartími einrar þrengsluúrskurðar í hverjum þrengsluhátta](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Eining í töflunni er `ns/op`, lægra er betra:

| Háttur    | Meðaltal |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |
