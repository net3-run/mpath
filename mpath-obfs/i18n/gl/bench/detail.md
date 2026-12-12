Data de avaliación: 2026-12-01; Apple M2 Max (12 núcleos, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 bytes

Na táboa, a latencia exprésase en `ns` e o rendemento en `MiB/s`.

| Algoritmo           |  Latencia |   Rendemento |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 bytes

Na táboa, a latencia exprésase en `ns` e o rendemento en `MiB/s`.

| Algoritmo           |  Latencia |   Rendemento |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 bytes

Na táboa, a latencia exprésase en `ns` e o rendemento en `MiB/s`.

| Algoritmo           |  Latencia |    Rendemento |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Método de avaliación

En cada iteración, realízase `seal` e a continuación `open` in situ sobre o mesmo búfer, verificando a lonxitude do texto plano. `ihash obfs` só fai ofuscación e verificación de integridade; `AES-128-GCM` emprega unha implementación independente de `aes-gcm`; `obfs + AEAD-128` e `obfs + AEGIS-128L` combinan o cabezal ofuscado co AEAD correspondente. A táboa de repeticións de AEGIS reutilízase entre mostras, e o contador incrémase en cada rolda.

### Reprodución

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
