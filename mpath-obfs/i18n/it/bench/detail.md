Data del test: 2026-12-01; Apple M2 Max (12 core, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 byte

Nelle tabelle, unità di latenza `ns`, unità di throughput `MiB/s`.

| Algoritmo           |  Latenza |   Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 byte

Nelle tabelle, unità di latenza `ns`, unità di throughput `MiB/s`.

| Algoritmo           |  Latenza |   Throughput |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 byte

Nelle tabelle, unità di latenza `ns`, unità di throughput `MiB/s`.

| Algoritmo           |  Latenza |    Throughput |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Metodo di test

Ad ogni iterazione, si esegue seal e open in-place sullo stesso buffer, verificando la lunghezza del testo in chiaro. `ihash obfs` si occupa solo di offuscamento e controllo di integrità; `AES-128-GCM` utilizza un'implementazione indipendente di `aes-gcm`; `obfs + AEAD-128` e `obfs + AEGIS-128L` combinano l'intestazione offuscata con il rispettivo AEAD. La tabella di replay di AEGIS viene riutilizzata tra i campioni e il contatore viene incrementato a ogni ciclo.

### Riproduzione

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
