Testtidspunkt: 2026-12-01; Apple M2 Max (12 kjerner, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 byte

Forsinkelsen i tabellen er oppgitt i `ns`, mens gjennomstrømningen er oppgitt i `MiB/s`.

| Algoritme          |  Forsinkelse |   Gjennomstrømning |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 byte

Forsinkelsen i tabellen er oppgitt i `ns`, mens gjennomstrømningen er oppgitt i `MiB/s`.

| Algoritme          |  Forsinkelse |   Gjennomstrømning |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 byte

Forsinkelsen i tabellen er oppgitt i `ns`, mens gjennomstrømningen er oppgitt i `MiB/s`.

| Algoritme          |  Forsinkelse |    Gjennomstrømning |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Testmetode

I hver iterasjon utføres seal og open på samme buffer, og lengden på klarteksten blir verifisert. `ihash obfs` utfører kun forvirring og integritetskontroll; `AES-128-GCM` benytter en uavhengig `aes-gcm`-implementasjon; `obfs + AEAD-128` og `obfs + AEGIS-128L` kombinerer forvirringshodet med tilsvarende AEAD. AEGIS-gjenbrukstabellen deles mellom prøvene, og telleren økes i hver runde.

### Reprodusering

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
