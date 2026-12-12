Data de la prova: 2026-12-01; Apple M2 Max (12 nuclis, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 octets

La unitat de latència a la taula és `ns`, i la d'ample de banda és `MiB/s`.

| Algoritme              |  Latència |   Ample de banda |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 octets

La unitat de latència a la taula és `ns`, i la d'ample de banda és `MiB/s`.

| Algoritme              |  Latència |   Ample de banda |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 octets

La unitat de latència a la taula és `ns`, i la d'ample de banda és `MiB/s`.

| Algoritme              |  Latència |    Ample de banda |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Mètode de prova

En cada iteració, es fa `seal` i després `open` in situ sobre el mateix búfer, i es comprova la longitud del text en clar. `ihash obfs` només aplica ofuscació i comprova la integritat; `AES-128-GCM` utilitza una implementació independent d'`aes-gcm`; `obfs + AEAD-128` i `obfs + AEGIS-128L` combinen l'encapçalament ofuscat amb l'AEAD corresponent. La taula de reproducció d'AEGIS es reutilitza entre mostres, i el comptador s'incrementa en cada ronda.

### Reproducció

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
