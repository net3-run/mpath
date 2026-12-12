Testtid: 2026-12-01; Apple M2 Max (12 kärnor, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 byte

Latens i tabellen anges i `ns`, genomströmning i `MiB/s`.

| Algoritm              |  Latens |   Genomströmning |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 byte

Latens i tabellen anges i `ns`, genomströmning i `MiB/s`.

| Algoritm              |  Latens |   Genomströmning |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 byte

Latens i tabellen anges i `ns`, genomströmning i `MiB/s`.

| Algoritm              |  Latens |    Genomströmning |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Testmetod

Varje iteration utför `seal` och `open` in situ på samma buffert samt verifierar klartextens längd. `ihash obfs` utför endast obfuskering och integritetskontroll; `AES-128-GCM` använder den oberoende `aes-gcm`-implementationen; `obfs + AEAD-128` och `obfs + AEGIS-128L` kombinerar obfuskeringshuvudet med motsvarande AEAD. AEGIS återuppspelningstabell återanvänds mellan prover, och räknaren inkrementeras varje runda.

### Reproduktion

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
