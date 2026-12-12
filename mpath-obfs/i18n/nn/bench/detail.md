Testtidspunkt: 2026-12-01; Apple M2 Max (12 kjernar, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 byte

Latens i tabellen er oppgjeven i `ns`, gjennomstrøyming i `MiB/s`.

| Algoritme           | Latens | Gjennomstrøyming |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 byte

Latens i tabellen er oppgjeven i `ns`, gjennomstrøyming i `MiB/s`.

| Algoritme           | Latens | Gjennomstrøyming |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 byte

Latens i tabellen er oppgjeven i `ns`, gjennomstrøyming i `MiB/s`.

| Algoritme           | Latens |  Gjennomstrøyming |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Testmetode

For kvar iterasjon utfør ein seal og deretter open inntro på same bufferområde, og kontrollerer lengda på klarteksten. `ihash obfs` utfører berre forvirring og integritetskontroll; `AES-128-GCM` nyttar ei uavhengig `aes-gcm`-implementering; `obfs + AEAD-128` og `obfs + AEGIS-128L` kombinerer forvirringstopp med høvesvis AEAD. AEGIS-gjenbrukstabellen blir brukt på tvers av prøvene, og teljaren aukast i kvar runde.

### Gjenskaping

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
