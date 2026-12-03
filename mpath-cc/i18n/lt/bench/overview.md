Vieno kompiuterio Criterion mikrobenchmarkas (Apple M2 Max (12 branduolių, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Kiekvienas pavyzdys atlieka vieną ACK įeilinimą, vieną siuntimo sprendimą ir vieną siuntimo laiko ženkliuką:

![mpath-cc: kiekvieno kamščio režimo vienkartinio sprendimo trukmė](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Lentelėje matavimo vienetas – `ns/op`, kuo mažesnis, tuo geriau:

| Režimas   | Vidurkis |
| --------- | ---: |
| Highspeed |     83.1 |
| Smooth    |     54.5 |
| Balanced  |     45.2 |
