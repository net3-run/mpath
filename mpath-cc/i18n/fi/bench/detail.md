Arviointiajankohta: 2026-12-01; Apple M2 Max (12 ydintä, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Suoritusajat tiloittain

Taulukon yksikkö on `ns/op`, ja pienempi arvo on parempi.

| Tila      | Keskiarvo |
| --------- | ---: |
| Highspeed |      83.1 |
| Smooth    |      54.5 |
| Balanced  |      45.2 |

### Arviointimenetelmä

Kussakin tilassa suoritettiin ensin esilämmitys vakaaseen tilaan 200 paketilla, 40 ms:n RTT:llä ja 1 200 tavun hyötykuormalla, minkä jälkeen ACK:n, `decision`:n ja `on_sent_at`:n suoritusaika mitattiin kukin kerran. Kaikki kolme tilaa käyttivät samaa syötejoukkoa, jotta polun tilan ja näytejärjestyksen aiheuttama harha voitiin välttää.

### Tulosten toistaminen

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
